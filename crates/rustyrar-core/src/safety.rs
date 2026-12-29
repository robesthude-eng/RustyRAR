//! Data-safety primitives: atomic file replacement, unpack limits, Mark-of-the-Web and a
//! gzip reader that always verifies the trailer.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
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
    modified: Option<SystemTime>,
    mode: Option<u32>,
}

impl Staged {
    /// Modification time and Unix mode recorded in the archive, applied on `commit`.
    pub(crate) fn set_metadata(&mut self, modified: Option<SystemTime>, mode: Option<u32>) {
        self.modified = modified;
        self.mode = mode;
    }
}

/// Settings shared by all files of one extraction.
pub(crate) struct Extraction {
    source: PathBuf,
    mark: Option<Vec<u8>>,
    overwrite: bool,
    pub(crate) budget: Budget,
}

impl Extraction {
    pub(crate) fn new(archive: &Path, overwrite: bool) -> Self {
        let size = fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
        Self {
            source: archive.to_path_buf(),
            mark: read_zone_mark(archive),
            overwrite,
            budget: Budget::new(
                size.saturating_mul(MAX_RATIO).max(MIN_UNPACK_BUDGET),
                MAX_ENTRIES,
            ),
        }
    }

    pub(crate) fn overwrites(&self) -> bool {
        self.overwrite
    }

    /// Opens a temporary file for `target`. The destination is not touched.
    pub(crate) fn stage(&self, target: &Path) -> Result<(Staged, File), RustyRarError> {
        self.budget.add_entry()?;
        if same_file(target, &self.source) {
            return Err(RustyRarError::InvalidInput(format!(
                "refusing to overwrite the archive being extracted: {}",
                target.display()
            )));
        }
        if !self.overwrite && target.exists() {
            return Err(RustyRarError::AlreadyExists(target.display().to_string()));
        }
        let (file, temp) = tempfile::Builder::new()
            .prefix(TEMP_PREFIX)
            .make_in(parent_of(target), |p| {
                OpenOptions::new().write(true).create_new(true).open(p)
            })?
            .into_parts();
        Ok((
            Staged {
                temp,
                target: target.to_path_buf(),
                modified: None,
                mode: None,
            },
            file,
        ))
    }

    /// Moves a fully written and verified file into place. Close its handle first.
    pub(crate) fn commit(&self, staged: Staged) -> Result<(), RustyRarError> {
        let Staged {
            temp,
            target,
            modified,
            mode,
        } = staged;
        if let Some(mark) = &self.mark {
            write_zone_mark(&temp, mark);
        }
        // Only the executable bits are taken from the archive, never setuid or world-write.
        #[cfg(unix)]
        if let Some(mode) = mode
            && mode & 0o111 != 0
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&temp)?.permissions();
            let current = perms.mode();
            perms.set_mode(current | ((current & 0o444) >> 2));
            fs::set_permissions(&temp, perms)?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        // After the zone mark, because writing it changes the time. A file system that
        // cannot store the time does not fail the extraction.
        if let Some(time) = modified
            && let Ok(file) = OpenOptions::new().write(true).open(&temp)
        {
            let _ = file.set_modified(time);
        }
        if self.overwrite {
            // Keep the permissions of the file that is replaced.
            #[cfg(unix)]
            if let Ok(meta) = fs::metadata(&target)
                && meta.is_file()
            {
                fs::set_permissions(&temp, meta.permissions())?;
            }
            temp.persist(&target).map_err(|e| e.error)?;
        } else {
            temp.persist_noclobber(&target).map_err(|e| {
                if e.error.kind() == io::ErrorKind::AlreadyExists {
                    RustyRarError::AlreadyExists(target.display().to_string())
                } else {
                    RustyRarError::Io(e.error)
                }
            })?;
        }
        Ok(())
    }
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
