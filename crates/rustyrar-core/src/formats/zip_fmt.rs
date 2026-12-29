use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Cursor, Read, Write};
use std::path::Path;
use zip::write::{FileOptions, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::formats::{
    InputItem, build_listing, collect_input_items, make_entry, matches_selection,
};
use crate::meta::{zip_name, zip_time, zip_time_of};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, PreviewContent, TestSummary,
};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::safety::{Extraction, Limited};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::RustyRarError;

pub fn list_zip(path: &Path, password: Option<&str>) -> Result<ArchiveListing, RustyRarError> {
    let file = BufReader::new(File::open(path)?);
    let mut archive = ZipArchive::new(file)?;
    let mut entries = Vec::with_capacity(archive.len());

    for i in 0..archive.len() {
        let mut need_decrypt = false;
        let mut meta = match archive.by_index(i) {
            Ok(entry) => Some((
                entry_name(entry.name_raw(), entry.name()?),
                entry.is_dir(),
                entry.size(),
                Some(entry.compressed_size()),
                format_zip_time(entry.last_modified()),
                entry.encrypted(),
                Some(format!("{:?}", entry.compression())),
                Some(entry.crc32()),
            )),
            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                need_decrypt = true;
                None
            }
            Err(e) => return Err(e.into()),
        };

        if need_decrypt {
            if let Some(pw) = password {
                let entry = archive
                    .by_index_decrypt(i, pw.as_bytes())
                    .map_err(map_zip_decrypt_error)?;
                meta = Some((
                    entry_name(entry.name_raw(), entry.name()?),
                    entry.is_dir(),
                    entry.size(),
                    Some(entry.compressed_size()),
                    format_zip_time(entry.last_modified()),
                    true,
                    Some(format!("{:?}", entry.compression())),
                    Some(entry.crc32()),
                ));
            } else {
                let name = raw_entry_name(&mut archive, i)?;
                if let Ok(norm) = normalize_archive_entry_path(&name)
                    && !norm.is_empty() {
                        entries.push(make_entry(
                            &norm,
                            name.ends_with('/'),
                            0,
                            None,
                            None,
                            true,
                            Some("Encrypted".to_owned()),
                            None,
                        )?);
                    }
                continue;
            }
        }

        let Some((raw_name, is_dir, size, compressed_size, modified, encrypted, method, crc32)) =
            meta
        else {
            continue;
        };

        if let Ok(norm) = normalize_archive_entry_path(&raw_name) {
            if norm.is_empty() {
                continue;
            }
            entries.push(make_entry(
                &norm,
                is_dir,
                size,
                compressed_size,
                modified,
                encrypted,
                method,
                crc32,
            )?);
        }
    }

    build_listing(path, ArchiveFormat::Zip, entries)
}

/// Create a `.zip` archive with optional AES-256 encryption. Files are streamed one by one,
/// so memory use does not grow with the size of the input.
pub fn create_zip(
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

    let out_file = BufWriter::with_capacity(1024 * 1024, File::create(output_path)?);
    let mut writer = ZipWriter::new(out_file);

    let base_options = if level == CompressionLevel::Store {
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
    } else {
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(level.zip_level()))
    };

    let file_options = if let Some(pw) = password {
        base_options.with_aes_encryption(AesMode::Aes256, pw)
    } else {
        base_options
    };

    // Small and medium files are compressed in parallel, a batch at a time, so memory use
    // stays bounded. Large files are streamed straight into the archive.
    let pool = build_rayon_pool(threads)?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut next = 0;
    while next < items.len() {
        cancel.check()?;
        let mut batch_bytes = 0u64;
        let batch_len = items[next..]
            .iter()
            .take(MAX_BATCH_FILES)
            .take_while(|item| {
                batch_bytes = batch_bytes.saturating_add(item.size);
                !item.is_dir && item.size <= PARALLEL_FILE_LIMIT && batch_bytes <= BATCH_BYTES
            })
            .count();

        if batch_len > 1 {
            let parts = pool.install(|| {
                items[next..next + batch_len]
                    .par_iter()
                    .map(|item| {
                        let mut single = ZipWriter::new(Cursor::new(Vec::new()));
                        let mut buf = vec![0u8; 256 * 1024];
                        write_zip_file(&mut single, item, file_options, &mut buf, tracker, cancel)?;
                        Ok(single.finish()?.into_inner())
                    })
                    .collect::<Result<Vec<_>, RustyRarError>>()
            })?;
            for part in parts {
                let mut single = ZipArchive::new(Cursor::new(part))?;
                writer.raw_copy_file(single.by_index_raw(0)?)?;
            }
            next += batch_len;
            continue;
        }

        let item = &items[next];
        next += 1;
        if item.is_dir {
            tracker.set_current_file(&item.archive_path);
            let mut options = SimpleFileOptions::default();
            if let Some(time) = zip_time_of(&item.disk_path) {
                options = options.last_modified_time(time);
            }
            writer.add_directory(&item.archive_path, options)?;
        } else {
            write_zip_file(&mut writer, item, file_options, &mut buf, tracker, cancel)?;
        }
    }

    writer.finish()?;
    tracker.finish();
    let snap = tracker.snapshot();

    Ok(OperationSummary {
        output_path: output_path.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

/// Largest file that is compressed in memory on a worker thread.
const PARALLEL_FILE_LIMIT: u64 = 32 * 1024 * 1024;
/// Input bytes and files handled by one parallel batch.
const BATCH_BYTES: u64 = 128 * 1024 * 1024;
const MAX_BATCH_FILES: usize = 512;

/// Adds one file from disk, with its modification time and Unix permissions.
fn write_zip_file<W: Write + io::Seek>(
    writer: &mut ZipWriter<W>,
    item: &InputItem,
    mut options: FileOptions<'_, '_, ()>,
    buf: &mut [u8],
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<(), RustyRarError> {
    cancel.check()?;
    tracker.set_current_file(&item.archive_path);
    if let Some(time) = zip_time_of(&item.disk_path) {
        options = options.last_modified_time(time);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        options = options.unix_permissions(fs::metadata(&item.disk_path)?.permissions().mode());
    }
    // The margin covers data that grows when it cannot be compressed.
    let large = item.size >= u64::from(u32::MAX) - 64 * 1024 * 1024;
    writer.start_file(&item.archive_path, options.large_file(large))?;
    let mut file = File::open(&item.disk_path)?;
    let mut tracked = TrackedWriter::new(writer, tracker, cancel);
    loop {
        let n = file.read(buf)?;
        if n == 0 {
            break;
        }
        tracked.write_all(&buf[..n])?;
    }
    tracker.inc_files(1);
    Ok(())
}

/// Extract a `.zip` archive in parallel using Rayon worker-local `ZipArchive` handles,
/// enforcing Zip-Slip protection on every entry.
#[allow(clippy::too_many_arguments)] // public signature used by ops and tests; kept stable
pub fn extract_zip(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
    selected: &[String],
    overwrite: bool,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    fs::create_dir_all(dest_dir)?;

    let mut index_archive = ZipArchive::new(BufReader::new(File::open(archive_path)?))?;
    let mut file_indices: Vec<usize> = Vec::new();
    let mut total_bytes = 0u64;

    for i in 0..index_archive.len() {
        cancel.check()?;
        let mut need_decrypt = false;
        let basic = match index_archive.by_index(i) {
            Ok(e) => Some((entry_name(e.name_raw(), e.name()?), e.is_dir(), e.size())),
            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                need_decrypt = true;
                None
            }
            Err(e) => return Err(e.into()),
        };

        let (raw_name, is_dir, size) = if need_decrypt {
            let pw = password.ok_or(RustyRarError::PasswordRequired)?;
            let e = index_archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?;
            (entry_name(e.name_raw(), e.name()?), e.is_dir(), e.size())
        } else {
            basic.ok_or_else(|| RustyRarError::InvalidInput("missing zip entry metadata".to_owned()))?
        };

        let norm = normalize_archive_entry_path(&raw_name)?;
        if norm.is_empty() || !matches_selection(&norm, selected) {
            continue;
        }
        let target = sanitize_extract_path(dest_dir, &raw_name)?;
        if is_dir {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if target.exists() && !overwrite {
                return Err(RustyRarError::AlreadyExists(target.display().to_string()));
            }
            total_bytes = total_bytes.saturating_add(size);
            file_indices.push(i);
        }
    }

    tracker.set_totals(file_indices.len() as u64, total_bytes);
    let extraction = Extraction::new(archive_path, overwrite);

    let pool = build_rayon_pool(threads)?;
    let pw_owned = password.map(str::to_owned);

    pool.install(|| {
        // One archive handle and one copy buffer per worker thread, made on first use. Opening an
        // archive re-reads its index, so we must not open one for every few files.
        file_indices
            .par_iter()
            .map_init(
                || None::<(ZipArchive<BufReader<File>>, Vec<u8>)>,
                |worker, &idx| -> Result<(), RustyRarError> {
                    if worker.is_none() {
                        let archive = ZipArchive::new(BufReader::with_capacity(
                            1024 * 1024,
                            File::open(archive_path)?,
                        ))?;
                        *worker = Some((archive, vec![0u8; 1024 * 1024]));
                    }
                    let (local_archive, copy_buf) = worker.as_mut().expect("worker state");
                    cancel.check()?;
                    let mut entry = if let Some(pw) = pw_owned.as_deref() {
                        local_archive
                            .by_index_decrypt(idx, pw.as_bytes())
                            .map_err(map_zip_decrypt_error)?
                    } else {
                        match local_archive.by_index(idx) {
                            Ok(e) => e,
                            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                                return Err(RustyRarError::PasswordRequired);
                            }
                            Err(e) => return Err(e.into()),
                        }
                    };

                    let raw_name = entry_name(entry.name_raw(), entry.name()?);
                    let target = sanitize_extract_path(dest_dir, &raw_name)?;
                    tracker.set_current_file(&raw_name);
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let (mut staged, file) = extraction.stage(&target)?;
                    staged.set_metadata(
                        entry.last_modified().and_then(zip_time),
                        entry.unix_mode(),
                    );
                    let mut writer = TrackedWriter::new(
                        Limited {
                            inner: BufWriter::with_capacity(1024 * 1024, file),
                            budget: &extraction.budget,
                        },
                        tracker,
                        cancel,
                    );
                    // Reading to the end makes the zip library check the CRC or the AES MAC.
                    loop {
                        let n = entry.read(&mut copy_buf[..])?;
                        if n == 0 {
                            break;
                        }
                        writer.write_all(&copy_buf[..n])?;
                    }
                    writer.flush()?;
                    drop(writer);
                    extraction.commit(staged)?;
                    tracker.inc_files(1);
                    Ok(())
                },
            )
            .try_for_each(|result| result)
    })?;

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test_zip(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    cancel.check()?;
    let mut archive = ZipArchive::new(BufReader::new(File::open(archive_path)?))?;
    let total_files = archive.len() as u64;
    tracker.set_totals(total_files, 0);
    let mut tested = 0u64;
    let mut bytes = 0u64;

    for i in 0..archive.len() {
        cancel.check()?;
        let mut entry = if let Some(pw) = password {
            archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?
        } else {
            match archive.by_index(i) {
                Ok(e) => e,
                Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                    return Err(RustyRarError::PasswordRequired);
                }
                Err(e) => return Err(e.into()),
            }
        };
        let raw_name = entry_name(entry.name_raw(), entry.name()?);
        let _ = normalize_archive_entry_path(&raw_name)?;
        tracker.set_current_file(&raw_name);
        if !entry.is_dir() {
            let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
            bytes = bytes.saturating_add(io::copy(&mut entry, &mut sink)?);
            tested += 1;
            tracker.inc_files(1);
        }
    }

    tracker.finish();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_zip(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
) -> Result<PreviewContent, RustyRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let max_bytes = max_preview_bytes_for_entry(&target_norm);
    let mut archive = ZipArchive::new(BufReader::new(File::open(archive_path)?))?;

    for i in 0..archive.len() {
        let name = raw_entry_name(&mut archive, i)?;
        let name_matches =
            normalize_archive_entry_path(&name).is_ok_and(|norm| norm == target_norm);
        if !name_matches {
            continue;
        }
        let entry = if let Some(pw) = password {
            archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?
        } else {
            match archive.by_index(i) {
                Ok(e) => e,
                Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                    return Err(RustyRarError::PasswordRequired);
                }
                Err(e) => return Err(e.into()),
            }
        };

        if entry.is_dir() {
            return Err(RustyRarError::InvalidInput(
                "cannot preview a directory entry".to_owned(),
            ));
        }

        let total = entry.size();
        let mut buf = Vec::new();
        entry.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
        return Ok(build_preview(&target_norm, &buf, total));
    }

    Err(RustyRarError::EntryNotFound(entry_path.to_owned()))
}

/// Reads one name from the headers, which works for encrypted entries without a password.
fn raw_entry_name<R: Read + io::Seek>(
    archive: &mut ZipArchive<R>,
    index: usize,
) -> Result<String, RustyRarError> {
    let entry = archive.by_index_raw(index)?;
    Ok(entry_name(entry.name_raw(), entry.name()?))
}

fn entry_name(raw: &[u8], decoded: std::borrow::Cow<'_, str>) -> String {
    zip_name(raw, decoded).into_owned()
}

fn map_zip_decrypt_error(err: zip::result::ZipError) -> RustyRarError {
    match err {
        zip::result::ZipError::InvalidPassword => RustyRarError::InvalidPassword,
        zip::result::ZipError::UnsupportedArchive(msg)
            if msg.to_ascii_lowercase().contains("password") =>
        {
            RustyRarError::PasswordRequired
        }
        other => other.into(),
    }
}

fn format_zip_time(dt: Option<zip::DateTime>) -> Option<String> {
    let dt = dt?;
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    ))
}

pub fn build_rayon_pool(threads: usize) -> Result<rayon::ThreadPool, RustyRarError> {
    let mut builder = rayon::ThreadPoolBuilder::new();
    if threads > 0 {
        builder = builder.num_threads(threads);
    }
    builder
        .build()
        .map_err(|e| RustyRarError::Other(format!("failed to initialize worker pool: {e}")))
}
