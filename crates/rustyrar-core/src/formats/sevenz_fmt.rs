use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EncoderMethod, Password,
    SourceReader,
};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use crate::formats::{InputItem, build_listing, collect_input_items, make_entry, matches_selection};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, PreviewContent, TestSummary,
};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::safety::{ConflictPolicy, EntryMeta, Extraction, Limited};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::RustyRarError;

const UNIX_EXTENSION: u32 = 0x8000;

pub fn list_7z(path: &Path, password: Option<&str>) -> Result<ArchiveListing, RustyRarError> {
    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let reader = ArchiveReader::open(path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;
    let archive_encrypted = reader.archive().blocks.iter().any(|fold| {
        fold.coders
            .iter()
            .any(|c| c.encoder_method_id() == [0x06, 0xf1, 0x07, 0x01])
    });
    let mut entries = Vec::with_capacity(reader.archive().files.len());

    for f in &reader.archive().files {
        if f.name().is_empty() {
            continue;
        }
        if let Ok(norm) = normalize_archive_entry_path(f.name()) {
            if norm.is_empty() {
                continue;
            }
            let modified = f.has_last_modified_date.then(|| {
                chrono::DateTime::<chrono::Local>::from(SystemTime::from(f.last_modified_date))
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            });
            entries.push(make_entry(
                &norm,
                f.is_directory(),
                f.size,
                None,
                modified,
                archive_encrypted && !f.is_directory(),
                Some("7z/LZMA2".to_owned()),
                if f.has_crc { Some(f.crc as u32) } else { None },
            )?);
        }
    }

    build_listing(path, ArchiveFormat::SevenZ, entries)
}

/// Small files are compressed together (solid), which packs far better. A block is limited
/// so that extracting one file does not mean unpacking the whole archive.
const SOLID_BLOCK_BYTES: u64 = 64 * 1024 * 1024;
const SOLID_BLOCK_FILES: usize = 1024;
/// More workers than this need too much memory.
const MAX_LZMA_THREADS: usize = 8;

/// Opens its file on the first read and closes it at the end, so that a solid block of many
/// files does not hold them all open.
struct LazyFile<'a> {
    path: &'a Path,
    name: &'a str,
    file: Option<File>,
    done: bool,
    tracker: &'a ProgressTracker,
    cancel: &'a CancelToken,
}

impl Read for LazyFile<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("operation cancelled"));
        }
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.file.is_none() {
            self.tracker.set_current_file(self.name);
            self.file = Some(File::open(self.path)?);
        }
        let n = match self.file.as_mut() {
            Some(file) => file.read(buf)?,
            None => 0,
        };
        if n == 0 {
            self.done = true;
            self.file = None;
            self.tracker.inc_files(1);
        }
        self.tracker.inc_bytes(n as u64);
        Ok(n)
    }
}

fn archive_entry(item: &InputItem) -> ArchiveEntry {
    #[allow(unused_mut)]
    let mut entry = ArchiveEntry::from_path(&item.disk_path, item.archive_path.clone());
    // The p7zip convention: Unix mode in the high half of the Windows attributes.
    #[cfg(unix)]
    if let Ok(meta) = fs::metadata(&item.disk_path) {
        use std::os::unix::fs::PermissionsExt;
        let dos = if item.is_dir { 0x10 } else { 0x20 };
        entry.windows_attributes = (meta.permissions().mode() << 16) | UNIX_EXTENSION | dos;
        entry.has_windows_attributes = true;
    }
    entry
}

#[allow(clippy::too_many_arguments)]
pub fn create_7z(
    inputs: &[std::path::PathBuf],
    output_path: &Path,
    level: CompressionLevel,
    password: Option<&str>,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let (items, total_bytes) = collect_input_items(inputs)?;
    let file_count = items.iter().filter(|i| !i.is_dir).count() as u64;
    tracker.set_totals(file_count, total_bytes);

    let threads = if threads == 0 {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    } else {
        threads
    }
    .min(MAX_LZMA_THREADS) as u32;
    let compression: EncoderConfiguration = if level == CompressionLevel::Store {
        EncoderConfiguration::new(EncoderMethod::COPY)
    } else {
        let preset = level.sevenz_level();
        // Each worker compresses its own chunk; 0 asks for one dictionary size per chunk.
        Lzma2Options::from_level_mt(preset, threads, 0).into()
    };

    let mut writer = ArchiveWriter::create(output_path).map_err(|e| map_7z_error(e, false))?;
    match password {
        Some(pw) => writer.set_content_methods(vec![
            AesEncoderOptions::new(Password::from(pw)).into(),
            compression,
        ]),
        None => writer.set_content_methods(vec![compression]),
    };

    // Folders and empty files have no data stream.
    let (with_data, without): (Vec<&InputItem>, Vec<&InputItem>) =
        items.iter().partition(|i| !i.is_dir && i.size > 0);
    for item in without {
        cancel.check()?;
        writer
            .push_archive_entry::<File>(archive_entry(item), None)
            .map_err(|e| map_7z_error(e, false))?;
        if !item.is_dir {
            tracker.inc_files(1);
        }
    }

    let mut start = 0;
    while start < with_data.len() {
        cancel.check()?;
        let mut end = start + 1;
        let mut bytes = with_data[start].size;
        while end < with_data.len()
            && end - start < SOLID_BLOCK_FILES
            && bytes + with_data[end].size <= SOLID_BLOCK_BYTES
        {
            bytes += with_data[end].size;
            end += 1;
        }
        let block = &with_data[start..end];
        let readers: Vec<SourceReader<LazyFile<'_>>> = block
            .iter()
            .map(|item| {
                SourceReader::new(LazyFile {
                    path: &item.disk_path,
                    name: &item.archive_path,
                    file: None,
                    done: false,
                    tracker,
                    cancel,
                })
            })
            .collect();
        writer
            .push_archive_entries(block.iter().map(|i| archive_entry(i)).collect(), readers)
            .map_err(|e| map_7z_error(e, false))?;
        start = end;
    }

    writer.finish()?;
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: output_path.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

fn entry_meta(entry: &ArchiveEntry) -> EntryMeta {
    EntryMeta {
        modified: entry
            .has_last_modified_date
            .then(|| SystemTime::from(entry.last_modified_date)),
        mode: (entry.has_windows_attributes && entry.windows_attributes & UNIX_EXTENSION != 0)
            .then_some(entry.windows_attributes >> 16),
    }
}

pub fn extract_7z(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
    selected: &[String],
    policy: ConflictPolicy,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    fs::create_dir_all(dest_dir)?;

    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let mut reader =
        ArchiveReader::open(archive_path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;

    let total_files = reader
        .archive()
        .files
        .iter()
        .filter(|f| !f.is_directory())
        .count() as u64;
    let total_bytes: u64 = reader.archive().files.iter().map(|f| f.size).sum();
    tracker.set_totals(total_files, total_bytes);

    let dest_owned = dest_dir.to_path_buf();
    let selected_owned = selected.to_vec();
    let extraction = Extraction::new(archive_path, policy);

    reader
        .for_each_entries(|entry, r| {
            if cancel.is_cancelled() {
                return Err(stream_error("operation cancelled"));
            }
            let raw_name = entry.name().to_owned();
            let norm = normalize_archive_entry_path(&raw_name)
                .map_err(|e| stream_error(e.to_string()))?;
            if norm.is_empty() || !matches_selection(&norm, &selected_owned) {
                if !entry.is_directory() {
                    io::copy(r, &mut io::sink())?;
                }
                return Ok(true);
            }

            let target = sanitize_extract_path(&dest_owned, &raw_name)
                .map_err(|e| stream_error(e.to_string()))?;
            tracker.set_current_file(&norm);

            if entry.is_directory() {
                extraction
                    .directory(&target, entry_meta(entry))
                    .map_err(|e| stream_error(e.to_string()))?;
                return Ok(true);
            }

            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let staged = extraction
                .stage(&target)
                .map_err(|e| stream_error(e.to_string()))?;
            let Some((staged, file)) = staged else {
                io::copy(r, &mut io::sink())?;
                tracker.inc_bytes(entry.size);
                tracker.inc_files(1);
                return Ok(true);
            };
            let mut writer = TrackedWriter::new(
                Limited {
                    inner: BufWriter::new(file),
                    budget: &extraction.budget,
                },
                tracker,
                cancel,
            );
            let written = io::copy(r, &mut writer)?;
            writer.flush()?;
            drop(writer);
            // A damaged stream can end early without an error from the decoder.
            if written != entry.size {
                return Err(stream_error(format!(
                    "damaged data: '{norm}' is incomplete"
                )));
            }
            extraction
                .commit(staged, entry_meta(entry))
                .map_err(|e| stream_error(e.to_string()))?;
            tracker.inc_files(1);
            Ok(true)
        })
        .map_err(|e| {
            if cancel.is_cancelled() {
                RustyRarError::Cancelled
            } else {
                map_7z_error(e, password.is_some())
            }
        })?;

    extraction.finish();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test_7z(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    cancel.check()?;
    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let mut reader =
        ArchiveReader::open(archive_path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;
    let mut tested = 0u64;
    let mut bytes = 0u64;

    reader
        .for_each_entries(|entry, r| {
            if cancel.is_cancelled() {
                return Err(stream_error("operation cancelled"));
            }
            let _ = normalize_archive_entry_path(entry.name())
                .map_err(|e| stream_error(e.to_string()))?;
            tracker.set_current_file(entry.name());
            if !entry.is_directory() {
                let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
                let read = io::copy(r, &mut sink)?;
                if read != entry.size {
                    return Err(stream_error(format!(
                        "damaged data: '{}' is incomplete",
                        entry.name()
                    )));
                }
                bytes = bytes.saturating_add(read);
                tested += 1;
                tracker.inc_files(1);
            }
            Ok(true)
        })
        .map_err(|e| {
            if cancel.is_cancelled() {
                RustyRarError::Cancelled
            } else {
                map_7z_error(e, password.is_some())
            }
        })?;

    tracker.finish();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_7z(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
) -> Result<PreviewContent, RustyRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let max_bytes = max_preview_bytes_for_entry(&target_norm);
    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let mut reader =
        ArchiveReader::open(archive_path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;
    let mut found: Option<PreviewContent> = None;

    reader
        .for_each_entries(|entry, r| {
            if let Ok(norm) = normalize_archive_entry_path(entry.name())
                && norm == target_norm && !entry.is_directory() {
                    let mut buf = Vec::new();
                    r.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
                    found = Some(build_preview(&norm, &buf, entry.size));
                    return Ok(false);
                }
            if !entry.is_directory() {
                io::copy(r, &mut io::sink())?;
            }
            Ok(true)
        })
        .map_err(|e| map_7z_error(e, password.is_some()))?;

    found.ok_or_else(|| RustyRarError::EntryNotFound(entry_path.to_owned()))
}

/// Carries our own message through the 7z reader's callback.
fn stream_error(message: impl Into<String>) -> sevenz_rust2::Error {
    sevenz_rust2::Error::Other(message.into().into())
}

fn map_7z_error(err: sevenz_rust2::Error, has_password: bool) -> RustyRarError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("maybe bad password") {
        if has_password {
            RustyRarError::InvalidPassword
        } else {
            RustyRarError::PasswordRequired
        }
    } else if lower.contains("unsafe") || lower.contains("traversal") {
        RustyRarError::UnsafePath {
            entry: String::new(),
            reason: msg,
        }
    } else {
        RustyRarError::SevenZ(msg)
    }
}
