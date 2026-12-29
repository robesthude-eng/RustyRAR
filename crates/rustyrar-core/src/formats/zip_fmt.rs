use rayon::prelude::*;
use std::fs::{self, File};
use std::collections::HashSet;
use std::io::{self, BufReader, BufWriter, Cursor, Read, Seek, Write};
use std::time::SystemTime;
use std::path::Path;
use chrono::{Datelike, Timelike};
use zip::write::{FileOptions, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::formats::{InputItem, build_listing, collect_input_items, make_entry, matches_selection};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, PreviewContent, TestSummary,
};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::safety::{ConflictPolicy, EntryMeta, Extraction, Limited, from_local_time};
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
                entry.name()?.into_owned(),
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
                    entry.name()?.into_owned(),
                    entry.is_dir(),
                    entry.size(),
                    Some(entry.compressed_size()),
                    format_zip_time(entry.last_modified()),
                    true,
                    Some(format!("{:?}", entry.compression())),
                    Some(entry.crc32()),
                ));
            } else {
                let name = match archive.name_for_index(i) {
                    Some(Ok(n)) => n.into_owned(),
                    _ => String::new(),
                };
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

/// Files up to this size are compressed in parallel, in memory.
const PARALLEL_FILE_LIMIT: u64 = 32 * 1024 * 1024;
/// Most input bytes held in memory by one parallel batch.
const BATCH_BYTES: u64 = 128 * 1024 * 1024;
const BATCH_FILES: usize = 512;

/// Options for one entry: compression, encryption, and the file's time and permissions.
fn entry_options<'k>(
    item: &InputItem,
    level: CompressionLevel,
    password: Option<&'k str>,
) -> FileOptions<'k, 'static, ()> {
    let mut options = if level == CompressionLevel::Store {
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
    } else {
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(level.zip_level()))
    };
    if let Ok(meta) = fs::metadata(&item.disk_path) {
        if let Some(time) = meta.modified().ok().and_then(to_zip_time) {
            options = options.last_modified_time(time);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            options = options.unix_permissions(meta.permissions().mode() & 0o777);
        }
    }
    // The margin covers data that grows when it cannot be compressed.
    options = options.large_file(item.size >= u64::from(u32::MAX) - 64 * 1024 * 1024);
    match password {
        Some(pw) if !item.is_dir => options.with_aes_encryption(AesMode::Aes256, pw),
        _ => options,
    }
}

fn write_zip_item<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    item: &InputItem,
    level: CompressionLevel,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<(), RustyRarError> {
    cancel.check()?;
    tracker.set_current_file(&item.archive_path);
    if item.is_dir {
        writer.add_directory(&item.archive_path, entry_options(item, level, None))?;
        return Ok(());
    }
    writer.start_file(&item.archive_path, entry_options(item, level, password))?;
    let mut file = File::open(&item.disk_path)?;
    let mut tw = TrackedWriter::new(writer, tracker, cancel);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        tw.write_all(&buf[..n])?;
    }
    tracker.inc_files(1);
    Ok(())
}

/// Writes all items in order. Runs of small files are compressed on all worker threads into
/// one-entry archives, whose compressed data is then copied as is. Large files are streamed.
fn write_zip_items<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    items: &[InputItem],
    level: CompressionLevel,
    password: Option<&str>,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<(), RustyRarError> {
    let pool = build_rayon_pool(threads)?;
    let parallel = |item: &InputItem| !item.is_dir && item.size <= PARALLEL_FILE_LIMIT;
    let mut start = 0;
    while start < items.len() {
        let mut end = start;
        let mut bytes = 0;
        while end < items.len()
            && end - start < BATCH_FILES
            && parallel(&items[end])
            && bytes + items[end].size <= BATCH_BYTES
        {
            bytes += items[end].size;
            end += 1;
        }
        if end - start < 2 {
            write_zip_item(writer, &items[start], level, password, tracker, cancel)?;
            start += 1;
            continue;
        }
        let packed: Vec<Vec<u8>> = pool.install(|| {
            items[start..end]
                .par_iter()
                .map(|item| -> Result<Vec<u8>, RustyRarError> {
                    let mut single = ZipWriter::new(Cursor::new(Vec::new()));
                    write_zip_item(&mut single, item, level, password, tracker, cancel)?;
                    Ok(single.finish()?.into_inner())
                })
                .collect::<Result<_, _>>()
        })?;
        for data in packed {
            cancel.check()?;
            let mut single = ZipArchive::new(Cursor::new(data))?;
            writer.raw_copy_file(single.by_index_raw(0)?)?;
        }
        start = end;
    }
    Ok(())
}

/// Create a `.zip` archive with optional AES-256 encryption. Small files are compressed in
/// parallel in bounded batches, so memory use does not grow with the size of the input.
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
    write_zip_items(&mut writer, &items, level, password, threads, tracker, cancel)?;
    writer.finish()?.flush()?;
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

/// Writes a copy of the ZIP at `source` to `output`, without the entries matched by `delete`
/// and with `add` appended. Added files replace entries with the same name. Kept entries are
/// copied as compressed data, so nothing is recompressed and no password is needed for them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rewrite_zip(
    source: &Path,
    output: &Path,
    add: &[std::path::PathBuf],
    delete: &[String],
    level: CompressionLevel,
    password: Option<&str>,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    let (items, total_bytes) = if add.is_empty() {
        (Vec::new(), 0)
    } else {
        collect_input_items(add)?
    };
    let added: HashSet<&str> = items.iter().map(|i| i.archive_path.as_str()).collect();
    tracker.set_totals(items.iter().filter(|i| !i.is_dir).count() as u64, total_bytes);

    let mut archive = ZipArchive::new(BufReader::new(File::open(source)?))?;
    let mut writer = ZipWriter::new(BufWriter::new(File::create(output)?));
    let mut deleted = 0usize;
    for i in 0..archive.len() {
        cancel.check()?;
        let entry = archive.by_index_raw(i)?;
        let name = entry.name()?.into_owned();
        let name = name.trim_end_matches('/');
        if !delete.is_empty() && matches_selection(name, delete) {
            deleted += 1;
        } else if !added.contains(name) {
            writer.raw_copy_file(entry)?;
        }
    }
    if !delete.is_empty() && deleted == 0 {
        return Err(RustyRarError::EntryNotFound(delete.join(", ")));
    }
    write_zip_items(&mut writer, &items, level, password, threads, tracker, cancel)?;
    writer.finish()?.flush()?;
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: output.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

/// Extract a `.zip` archive in parallel using Rayon worker-local `ZipArchive` handles,
/// enforcing Zip-Slip protection on every entry.
#[allow(clippy::too_many_arguments)] // public signature used by ops and tests; kept stable
pub fn extract_zip(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
    selected: &[String],
    policy: ConflictPolicy,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    fs::create_dir_all(dest_dir)?;

    let mut index_archive = ZipArchive::new(BufReader::new(File::open(archive_path)?))?;
    let mut file_indices: Vec<usize> = Vec::new();
    let mut total_bytes = 0u64;
    let extraction = Extraction::new(archive_path, policy);

    for i in 0..index_archive.len() {
        cancel.check()?;
        let mut need_decrypt = false;
        let basic = match index_archive.by_index(i) {
            Ok(e) => Some((e.name()?.into_owned(), e.is_dir(), e.size())),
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
            (e.name()?.into_owned(), e.is_dir(), e.size())
        } else {
            basic.ok_or_else(|| RustyRarError::InvalidInput("missing zip entry metadata".to_owned()))?
        };

        let norm = normalize_archive_entry_path(&raw_name)?;
        if norm.is_empty() || !matches_selection(&norm, selected) {
            continue;
        }
        let target = sanitize_extract_path(dest_dir, &raw_name)?;
        if is_dir {
            let modified = index_archive
                .by_index_raw(i)
                .ok()
                .and_then(|e| zip_system_time(e.last_modified()));
            extraction.directory(&target, EntryMeta { modified, mode: None })?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            // Fail before anything is written.
            if policy == ConflictPolicy::Fail && target.exists() {
                return Err(RustyRarError::AlreadyExists(target.display().to_string()));
            }
            total_bytes = total_bytes.saturating_add(size);
            file_indices.push(i);
        }
    }

    tracker.set_totals(file_indices.len() as u64, total_bytes);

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

                    let raw_name = entry.name()?.into_owned();
                    let target = sanitize_extract_path(dest_dir, &raw_name)?;
                    tracker.set_current_file(&raw_name);
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let meta = EntryMeta {
                        modified: zip_system_time(entry.last_modified()),
                        mode: entry.unix_mode(),
                    };
                    let Some((staged, file)) = extraction.stage(&target)? else {
                        tracker.inc_bytes(entry.size());
                        tracker.inc_files(1);
                        return Ok(());
                    };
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
                    extraction.commit(staged, meta)?;
                    tracker.inc_files(1);
                    Ok(())
                },
            )
            .try_for_each(|result| result)
    })?;

    extraction.finish();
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
        let raw_name = entry.name()?.into_owned();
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
        let name_matches = matches!(
            archive.name_for_index(i),
            Some(Ok(n)) if normalize_archive_entry_path(n.as_ref()).is_ok_and(|norm| norm == target_norm)
        );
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

fn zip_system_time(time: Option<zip::DateTime>) -> Option<SystemTime> {
    let t = time?;
    let naive = chrono::NaiveDate::from_ymd_opt(t.year().into(), t.month().into(), t.day().into())?
        .and_hms_opt(t.hour().into(), t.minute().into(), t.second().into())?;
    from_local_time(naive)
}

/// ZIP stores local time with a two-second step. Times before 1980 cannot be stored.
fn to_zip_time(time: SystemTime) -> Option<zip::DateTime> {
    let t = chrono::DateTime::<chrono::Local>::from(time).naive_local();
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).ok()?,
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
    )
    .ok()
}
