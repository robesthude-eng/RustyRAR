//! Data-safety primitives: atomic file replacement, unpack limits, Mark-of-the-Web and a
//! gzip reader that always verifies the trailer.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::RustyRarError;

/// Prefix of temporary files and folders. Input scanning skips names that start with it.
pub(crate) const TEMP_PREFIX: &str = ".rustyrar-tmp-";

/// Most entries one extraction may contain.
const MAX_ENTRIES: u64 = 1_000_000;
/// Unpacked data that is always allowed, however small the archive is.
const MIN_UNPACK_BUDGET: u64 = 10 * 1024 * 1024 * 1024;
/// Above the minimum, the unpacked data may be this many times larger than the archive.
const MAX_RATIO: u64 = 1000;

pub(crate) fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Whether two paths point at the same existing file or folder.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (fs::metadata(a), fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
    }
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Limits against archive bombs, shared by all workers of one extraction.
#[derive(Debug)]
pub(crate) struct Budget {
    bytes: AtomicU64,
    max_bytes: u64,
    entries: AtomicU64,
    max_entries: u64,
}

impl Budget {
    pub(crate) fn new(max_bytes: u64, max_entries: u64) -> Self {
        Self {
            bytes: AtomicU64::new(0),
            max_bytes,
            entries: AtomicU64::new(0),
            max_entries,
        }
    }

    pub(crate) fn add_entry(&self) -> Result<(), RustyRarError> {
        if self.entries.fetch_add(1, Ordering::Relaxed) >= self.max_entries {
            return Err(RustyRarError::Other(format!(
                "archive has more than {} entries; extraction stopped (possible archive bomb)",
                self.max_entries
            )));
        }
        Ok(())
    }

    pub(crate) fn add_bytes(&self, n: u64) -> io::Result<()> {
        let before = self.bytes.fetch_add(n, Ordering::Relaxed);
        if before.saturating_add(n) > self.max_bytes {
            return Err(io::Error::other(format!(
                "unpacked data is larger than {} bytes; extraction stopped (possible archive bomb)",
                self.max_bytes
            )));
        }
        Ok(())
    }
}

/// Writer that counts every byte against the budget.
pub(crate) struct Limited<'a, W> {
    pub(crate) inner: W,
    pub(crate) budget: &'a Budget,
}

impl<W: Write> Write for Limited<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.budget.add_bytes(buf.len() as u64)?;
        self.inner.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// A file that is written next to its destination and renamed over it only on `commit`.
/// Dropping it without a commit removes the temporary file and leaves the destination alone.
pub(crate) struct Staged {
    temp: tempfile::TempPath,
    target: PathBuf,
}

/// What to do when an extracted file already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    /// Stop with [`RustyRarError::AlreadyExists`].
    #[default]
    Fail,
    /// Replace the existing file.
    Overwrite,
    /// Keep the existing file and do not write the new one.
    Skip,
    /// Keep both: the new file gets a numbered name such as `report (2).txt`.
    Rename,
}

/// File attributes stored in an archive, restored after extraction.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EntryMeta {
    pub(crate) modified: Option<SystemTime>,
    /// Unix permission bits. Ignored on other systems.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) mode: Option<u32>,
}

/// Settings shared by all files of one extraction.
pub(crate) struct Extraction {
    source: PathBuf,
    mark: Option<Vec<u8>>,
    policy: ConflictPolicy,
    /// Folder times are applied last, because writing a file changes its folder's time.
    dirs: Mutex<Vec<(PathBuf, SystemTime)>>,
    pub(crate) budget: Budget,
}

impl Extraction {
    pub(crate) fn new(archive: &Path, policy: ConflictPolicy) -> Self {
        let size = fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
        Self {
            source: archive.to_path_buf(),
            mark: read_zone_mark(archive),
            policy,
            dirs: Mutex::new(Vec::new()),
            budget: Budget::new(
                size.saturating_mul(MAX_RATIO).max(MIN_UNPACK_BUDGET),
                MAX_ENTRIES,
            ),
        }
    }

    pub(crate) fn policy(&self) -> ConflictPolicy {
        self.policy
    }

    /// Creates a folder entry and remembers its time for [`Extraction::finish`].
    pub(crate) fn directory(&self, target: &Path, meta: EntryMeta) -> Result<(), RustyRarError> {
        fs::create_dir_all(target)?;
        if let Some(modified) = meta.modified {
            self.dirs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((target.to_path_buf(), modified));
        }
        Ok(())
    }

    /// Applies folder times. Call after the last file was written.
    pub(crate) fn finish(&self) {
        let mut dirs = std::mem::take(&mut *self.dirs.lock().unwrap_or_else(|e| e.into_inner()));
        // Deepest first.
        dirs.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        for (path, modified) in dirs {
            set_modified(&path, modified);
        }
    }

    /// Opens a temporary file for `target`. The destination is not touched.
    /// `None` means the file exists and the policy says to keep it.
    pub(crate) fn stage(&self, target: &Path) -> Result<Option<(Staged, File)>, RustyRarError> {
        self.budget.add_entry()?;
        if same_file(target, &self.source) {
            return Err(RustyRarError::InvalidInput(format!(
                "refusing to overwrite the archive being extracted: {}",
                target.display()
            )));
        }
        if target.exists() {
            match self.policy {
                ConflictPolicy::Fail => {
                    return Err(RustyRarError::AlreadyExists(target.display().to_string()));
                }
                ConflictPolicy::Skip => return Ok(None),
                ConflictPolicy::Overwrite | ConflictPolicy::Rename => {}
            }
        }
        let (file, temp) = tempfile::Builder::new()
            .prefix(TEMP_PREFIX)
            .make_in(parent_of(target), |p| {
                OpenOptions::new().write(true).create_new(true).open(p)
            })?
            .into_parts();
        Ok(Some((
            Staged {
                temp,
                target: target.to_path_buf(),
            },
            file,
        )))
    }

    /// Moves a fully written and verified file into place. Close its handle first.
    pub(crate) fn commit(&self, staged: Staged, meta: EntryMeta) -> Result<(), RustyRarError> {
        let Staged { temp, target } = staged;
        if let Some(mark) = &self.mark {
            write_zone_mark(&temp, mark);
        }
        if let Some(modified) = meta.modified {
            set_modified(&temp, modified);
        }
        // Keep the permissions of a file that is replaced; a new file gets the stored ones.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let replaced = (self.policy == ConflictPolicy::Overwrite)
                .then(|| fs::metadata(&target).ok())
                .flatten()
                .filter(|m| m.is_file());
            if let Some(old) = replaced {
                fs::set_permissions(&temp, old.permissions())?;
            } else if let Some(mode) = meta.mode.filter(|m| m & 0o777 != 0) {
                // Never restore setuid/setgid, and never make a file writable by others.
                fs::set_permissions(&temp, fs::Permissions::from_mode((mode & 0o755) | 0o400))?;
            } else {
                fs::set_permissions(&temp, fs::Permissions::from_mode(0o644))?;
            }
        }
        match self.policy {
            ConflictPolicy::Overwrite => {
                temp.persist(&target).map_err(|e| e.error)?;
            }
            ConflictPolicy::Rename => persist_numbered(temp, &target)?,
            ConflictPolicy::Fail | ConflictPolicy::Skip => {
                if let Err(e) = temp.persist_noclobber(&target) {
                    if e.error.kind() != io::ErrorKind::AlreadyExists {
                        return Err(RustyRarError::Io(e.error));
                    }
                    if self.policy == ConflictPolicy::Fail {
                        return Err(RustyRarError::AlreadyExists(target.display().to_string()));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Moves `temp` to `target`, or to the first free `name (N).ext` beside it.
fn persist_numbered(mut temp: tempfile::TempPath, target: &Path) -> Result<(), RustyRarError> {
    let stem = target.file_stem().unwrap_or_default().to_owned();
    for n in 1..10_000u32 {
        let candidate = if n == 1 {
            target.to_path_buf()
        } else {
            let mut name = stem.clone();
            name.push(format!(" ({n})"));
            if let Some(ext) = target.extension() {
                name.push(".");
                name.push(ext);
            }
            target.with_file_name(name)
        };
        match temp.persist_noclobber(&candidate) {
            Ok(()) => return Ok(()),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => temp = e.path,
            Err(e) => return Err(RustyRarError::Io(e.error)),
        }
    }
    Err(RustyRarError::AlreadyExists(target.display().to_string()))
}

/// A file system that cannot store the time does not fail the extraction.
fn set_modified(path: &Path, modified: SystemTime) {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.read(true);
    // Windows: write only the attributes, and allow folders (FILE_FLAG_BACKUP_SEMANTICS).
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.access_mode(0x0100).custom_flags(0x0200_0000);
    }
    if let Ok(file) = options.open(path) {
        let _ = file.set_times(fs::FileTimes::new().set_modified(modified));
    }
}

/// MS-DOS date/time values (ZIP, RAR) are in local time.
pub(crate) fn from_local_time(time: chrono::NaiveDateTime) -> Option<SystemTime> {
    time.and_local_timezone(chrono::Local)
        .earliest()
        .map(SystemTime::from)
}

/// The `Zone.Identifier` stream Windows puts on downloaded files (Mark-of-the-Web).
#[cfg(windows)]
fn zone_stream(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    PathBuf::from(name)
}

#[cfg(windows)]
fn read_zone_mark(path: &Path) -> Option<Vec<u8>> {
    fs::read(zone_stream(path)).ok()
}

#[cfg(not(windows))]
fn read_zone_mark(_path: &Path) -> Option<Vec<u8>> {
    None
}

/// File systems without alternate streams (FAT, some shares) cannot hold the mark, so a
/// failure here does not fail the extraction.
#[cfg(windows)]
fn write_zone_mark(path: &Path, mark: &[u8]) {
    let _ = fs::write(zone_stream(path), mark);
}

#[cfg(not(windows))]
fn write_zone_mark(_path: &Path, _mark: &[u8]) {}

/// Gzip reader for all members of a stream. Every member's CRC and length are checked when
/// the reader reaches its end. Zero padding after the last member is accepted.
pub(crate) struct GzipStream<R: BufRead> {
    decoder: Option<flate2::bufread::GzDecoder<R>>,
}

impl<R: BufRead> GzipStream<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self {
            decoder: Some(flate2::bufread::GzDecoder::new(reader)),
        }
    }
}

impl<R: BufRead> Read for GzipStream<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let Some(decoder) = self.decoder.as_mut() else {
                return Ok(0);
            };
            let n = decoder.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            let Some(decoder) = self.decoder.take() else {
                return Ok(0);
            };
            let mut rest = decoder.into_inner();
            match rest.fill_buf()?.first() {
                None => return Ok(0),
                Some(0x1f) => self.decoder = Some(flate2::bufread::GzDecoder::new(rest)),
                Some(_) => loop {
                    let chunk = rest.fill_buf()?;
                    if chunk.is_empty() {
                        return Ok(0);
                    }
                    if chunk.iter().any(|b| *b != 0) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "unexpected data after the gzip stream",
                        ));
                    }
                    let len = chunk.len();
                    rest.consume(len);
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_stops_bombs() {
        let budget = Budget::new(10, 2);
        let mut out = Limited {
            inner: Vec::new(),
            budget: &budget,
        };
        out.write_all(b"12345").unwrap();
        assert!(out.write_all(b"678901").is_err());
        budget.add_entry().unwrap();
        budget.add_entry().unwrap();
        assert!(budget.add_entry().is_err());
    }

    #[test]
    fn gzip_reads_all_members_and_zero_padding() {
        let member = |data: &[u8]| {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), Default::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        };
        let mut joined = [member(b"one "), member(b"two")].concat();
        joined.extend_from_slice(&[0; 512]);
        let mut out = String::new();
        GzipStream::new(joined.as_slice())
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, "one two");
    }
}
