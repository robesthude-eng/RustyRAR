use std::ffi::{CStr, CString};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};
use std::path::PathBuf;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::os::raw::{c_char, c_int};
use std::path::Path;
use rar_rs::{ArchiveVersion, ArchiveWriter, CompressionLevel as RarLevel, EntryWriteOptions, RecoveryOptions, SolidMode, WriterOptions};
use unrar_sys as sys;

use crate::formats::{build_listing, collect_input_items, make_entry, matches_selection};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, PreviewContent, RarOptions,
    RepairSummary, TestSummary,
};
use crate::preview::build_preview;
use crate::progress::{CancelToken, ProgressTracker};
use crate::safety::{from_local_time, ConflictPolicy, EntryMeta, Budget, Extraction};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::RustyRarError;

pub fn list_rar(path: &Path, password: Option<&str>) -> Result<ArchiveListing, RustyRarError> {
    let mut entries = Vec::new();
    walk_rar_archive(path, password, |handle, meta| {
        if let Ok(norm) = normalize_archive_entry_path(&meta.raw_name)
            && !norm.is_empty() {
                entries.push(make_entry(
                    &norm,
                    meta.is_dir,
                    meta.unpacked_size,
                    None,
                    format_dos_time(meta.file_time),
                    meta.encrypted,
                    Some("RAR".to_owned()),
                    Some(meta.file_crc),
                )?);
            }
        skip_entry(handle)
    })?;
    build_listing(path, ArchiveFormat::Rar, entries)
}

/// Header fields of one RAR entry, copied out of the C header struct.
struct RarEntryMeta {
    raw_name: String,
    is_dir: bool,
    encrypted: bool,
    unpacked_size: u64,
    file_time: u32,
    file_crc: u32,
    /// Modification time and permissions to restore.
    restore: EntryMeta,
}

const MAX_COLLECT_BYTES: usize = 32 * 1024 * 1024;

/// State that the UnRAR data callback fills while one entry is unpacked.
struct StreamSink<'a> {
    tracker: &'a ProgressTracker,
    cancel: &'a CancelToken,
    writer: Option<BufWriter<File>>,
    /// Keeps the data in memory instead of writing it (used by preview).
    collect: Option<Vec<u8>>,
    /// Folder the volumes of a multi-part archive live in.
    volume_dir: &'a Path,
    written: u64,
    failed: Option<String>,
    /// Unpack limits, set while extracting.
    budget: Option<&'a Budget>,
}

/// Called by UnRAR for every block of unpacked data. Returning -1 stops the operation.
extern "C" fn stream_callback(
    msg: sys::UINT,
    user: sys::LPARAM,
    p1: sys::LPARAM,
    p2: sys::LPARAM,
) -> c_int {
    // SAFETY: `user` is the live `StreamSink` passed to `process_entry`, and UnRAR calls this
    // callback on the same thread while that borrow is active.
    let sink = unsafe { &mut *(user as *mut StreamSink<'_>) };
    if is_volume_message(msg) {
        return volume_decision(sink.volume_dir, msg, p1);
    }
    if msg != sys::UCM_PROCESSDATA {
        return 0;
    }
    if sink.cancel.is_cancelled() {
        return -1;
    }
    let data = unsafe { std::slice::from_raw_parts(p1 as *const u8, p2 as usize) };
    if let Some(budget) = sink.budget
        && let Err(err) = budget.add_bytes(data.len() as u64)
    {
        sink.failed = Some(err.to_string());
        return -1;
    }
    if let Some(out) = sink.writer.as_mut()
        && let Err(err) = out.write_all(data) {
            sink.failed = Some(err.to_string());
            return -1;
        }
    if let Some(buf) = sink.collect.as_mut() {
        // Keep only what a preview can show, so a huge entry cannot fill the memory.
        let room = MAX_COLLECT_BYTES.saturating_sub(buf.len());
        buf.extend_from_slice(&data[..data.len().min(room)]);
    }
    sink.written += data.len() as u64;
    sink.tracker.inc_bytes(data.len() as u64);
    0
}

/// Unpacks the entry that the last header call selected, and streams the data to the sink.
/// Test mode verifies the CRC and hands every block to the callback, so no buffer is built.
fn process_entry(handle: *const sys::Handle, sink: &mut StreamSink<'_>) -> Result<(), RustyRarError> {
    let user = sink as *mut StreamSink<'_> as sys::LPARAM;
    let code = unsafe {
        sys::RARSetCallback(handle, Some(stream_callback), user);
        #[cfg(windows)]
        {
            sys::RARProcessFileW(handle, sys::RAR_TEST, std::ptr::null(), std::ptr::null())
        }
        #[cfg(not(windows))]
        {
            sys::RARProcessFile(handle, sys::RAR_TEST, std::ptr::null(), std::ptr::null())
        }
    };
    if let Some(err) = sink.failed.take() {
        return Err(RustyRarError::Io(std::io::Error::other(err)));
    }
    if sink.cancel.is_cancelled() {
        return Err(RustyRarError::Cancelled);
    }
    if code != sys::ERAR_SUCCESS {
        return Err(map_code(code));
    }
    Ok(())
}

/// Steps over the current entry without unpacking it.
fn skip_entry(handle: *const sys::Handle) -> Result<(), RustyRarError> {
    let code = unsafe {
        #[cfg(windows)]
        {
            sys::RARProcessFileW(handle, sys::RAR_SKIP, std::ptr::null(), std::ptr::null())
        }
        #[cfg(not(windows))]
        {
            sys::RARProcessFile(handle, sys::RAR_SKIP, std::ptr::null(), std::ptr::null())
        }
    };
    if code != sys::ERAR_SUCCESS {
        return Err(map_code(code));
    }
    Ok(())
}

/// Closes the archive handle when it goes out of scope, also on an early return.
struct RarHandle(*const sys::Handle);

impl Drop for RarHandle {
    fn drop(&mut self) {
        unsafe {
            sys::RARCloseArchive(self.0);
        }
    }
}

/// Folder that holds the volumes of `archive_path` (the current folder for a bare name).
fn volume_dir_of(archive_path: &Path) -> PathBuf {
    archive_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn is_volume_message(msg: sys::UINT) -> bool {
    msg == sys::UCM_CHANGEVOLUME || msg == sys::UCM_CHANGEVOLUMEW
}

/// Answers UnRAR's "next volume" question: 0 = the file exists, continue; -1 = stop.
///
/// UnRAR gives the name in the callback. The `unrar` crate's own callback misread this
/// buffer on Linux (wchar_t is 32 bits there) and crashed on RAR5 volume sets, so the
/// project no longer uses that crate for reading.
fn volume_decision(dir: &Path, msg: sys::UINT, p1: sys::LPARAM) -> c_int {
    let name = if msg == sys::UCM_CHANGEVOLUMEW {
        read_wide_name(p1)
    } else {
        read_narrow_name(p1)
    };
    match name {
        Some(name) if dir.join(&name).is_file() => 0,
        _ => -1,
    }
}

/// Reads a NUL-terminated wide name. wchar_t is 16 bits on Windows, 32 bits elsewhere.
#[cfg(windows)]
fn read_wide_name(p: sys::LPARAM) -> Option<String> {
    let ptr = p as *const u16;
    if ptr.is_null() {
        return None;
    }
    let mut units = Vec::new();
    for i in 0..4096 {
        // SAFETY: UnRAR passes a NUL-terminated wide string; the bound stops a runaway read.
        let unit = unsafe { ptr.add(i).read_unaligned() };
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    Some(String::from_utf16_lossy(&units))
}

#[cfg(not(windows))]
fn read_wide_name(p: sys::LPARAM) -> Option<String> {
    let ptr = p as *const u32;
    if ptr.is_null() {
        return None;
    }
    let mut text = String::new();
    for i in 0..4096 {
        // SAFETY: as above, for 32-bit wchar_t.
        let unit = unsafe { ptr.add(i).read_unaligned() };
        if unit == 0 {
            break;
        }
        text.push(char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    Some(text)
}

fn read_narrow_name(p: sys::LPARAM) -> Option<String> {
    let ptr = p as *const c_char;
    if ptr.is_null() {
        return None;
    }
    // SAFETY: UnRAR passes a NUL-terminated narrow string.
    Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
}

/// Callback installed while walking headers, so multi-volume sets open correctly.
extern "C" fn volume_callback(
    msg: sys::UINT,
    user: sys::LPARAM,
    p1: sys::LPARAM,
    _p2: sys::LPARAM,
) -> c_int {
    if !is_volume_message(msg) {
        return 0;
    }
    // SAFETY: `user` is the `PathBuf` owned by `walk_rar_archive`, alive while the handle is.
    let dir = unsafe { &*(user as *const PathBuf) };
    volume_decision(dir, msg, p1)
}

/// Opens the archive and calls `on_entry` for each header, in archive order.
fn walk_rar_archive(
    archive_path: &Path,
    password: Option<&str>,
    mut on_entry: impl FnMut(*const sys::Handle, &RarEntryMeta) -> Result<(), RustyRarError>,
) -> Result<(), RustyRarError> {
    // Declared before the handle, so it outlives the handle that points at it.
    let volume_dir = volume_dir_of(archive_path);
    #[cfg(windows)]
    let wide: Vec<u16> = archive_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    #[cfg(not(windows))]
    let c_path = CString::new(archive_path.to_string_lossy().as_bytes())
        .map_err(|_| RustyRarError::InvalidInput("archive path has a null byte".to_owned()))?;

    let mut open: sys::OpenArchiveDataEx = unsafe { std::mem::zeroed() };
    open.open_mode = sys::RAR_OM_EXTRACT;
    #[cfg(windows)]
    {
        open.archive_name_w = wide.as_ptr();
        open.archive_name = std::ptr::null();
    }
    #[cfg(not(windows))]
    {
        open.archive_name = c_path.as_ptr();
        open.archive_name_w = std::ptr::null();
    }

    let raw = unsafe { sys::RAROpenArchiveEx(&open) };
    if open.open_result != sys::ERAR_SUCCESS as u32 {
        return Err(map_code(open.open_result as c_int));
    }
    if raw.is_null() {
        return Err(RustyRarError::Rar("could not open the archive".to_owned()));
    }
    let handle = RarHandle(raw);

    let password = password.map(|pw| CString::new(pw).unwrap_or_default());
    if let Some(pw) = password.as_ref() {
        unsafe {
            sys::RARSetPassword(handle.0, pw.as_ptr());
        }
    }
    unsafe {
        sys::RARSetCallback(
            handle.0,
            Some(volume_callback),
            &volume_dir as *const PathBuf as sys::LPARAM,
        );
    }

    loop {
        let header: sys::HeaderDataEx = unsafe { std::mem::zeroed() };
        let code = unsafe { sys::RARReadHeaderEx(handle.0, &header) };
        if code == sys::ERAR_END_ARCHIVE {
            break;
        }
        if code != sys::ERAR_SUCCESS {
            return Err(map_code(code));
        }
        let meta = RarEntryMeta {
            raw_name: header_name(&header),
            is_dir: header.flags & sys::RHDF_DIRECTORY != 0,
            encrypted: header.flags & sys::RHDF_ENCRYPTED != 0,
            unpacked_size: header.unp_size as u64 | ((header.unp_size_high as u64) << 32),
            file_time: header.file_time,
            file_crc: header.file_crc,
            restore: header_restore(&header),
        };
        on_entry(handle.0, &meta)?;
    }
    Ok(())
}

/// RAR5 stores an exact UTC time (a Windows FILETIME); older archives only the DOS time.
fn header_restore(header: &sys::HeaderDataEx) -> EntryMeta {
    /// 100 ns ticks between 1601-01-01 and 1970-01-01.
    const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    const HOST_UNIX: u32 = 3;
    let ticks = (header.mtime_high as u64) << 32 | header.mtime_low as u64;
    let modified = if ticks > UNIX_EPOCH_TICKS {
        let since = ticks - UNIX_EPOCH_TICKS;
        Some(
            UNIX_EPOCH
                + Duration::new(since / 10_000_000, (since % 10_000_000) as u32 * 100),
        )
    } else {
        dos_time(header.file_time).and_then(from_local_time)
    };
    EntryMeta {
        modified,
        mode: (header.host_os == HOST_UNIX).then_some(header.file_attr),
    }
}

/// Entry name from the header. Windows keeps the wide field, other systems the narrow one.
fn header_name(header: &sys::HeaderDataEx) -> String {
    #[cfg(windows)]
    {
        let raw: Vec<u16> = header
            .filename_w
            .iter()
            .take_while(|c| **c != 0)
            .copied()
            .collect();
        String::from_utf16_lossy(&raw)
    }
    #[cfg(not(windows))]
    {
        let bytes: Vec<u8> = header
            .filename
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| *c as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

pub fn extract_rar(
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

    // Header-only pass for the totals. It reads no file data, so it is cheap.
    if let Ok(listing) = list_rar(archive_path, password) {
        tracker.set_totals(listing.entry_count as u64, listing.total_uncompressed);
    }

    let volume_dir = volume_dir_of(archive_path);
    let extraction = Extraction::new(archive_path, policy);
    walk_rar_archive(archive_path, password, |handle, meta| {
        cancel.check()?;
        let norm = normalize_archive_entry_path(&meta.raw_name)?;
        if norm.is_empty() || !matches_selection(&norm, selected) {
            return skip_entry(handle);
        }

        let target = sanitize_extract_path(dest_dir, &meta.raw_name)?;
        tracker.set_current_file(&norm);
        if meta.is_dir {
            extraction.directory(&target, meta.restore)?;
            return skip_entry(handle);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let Some((staged, file)) = extraction.stage(&target)? else {
            tracker.inc_bytes(meta.unpacked_size);
            tracker.inc_files(1);
            return skip_entry(handle);
        };
        let mut sink = StreamSink {
            budget: Some(&extraction.budget),
            volume_dir: &volume_dir,
            collect: None,
            tracker,
            cancel,
            // A small entry needs only a small buffer, so an archive with many files
            // does not allocate a 1 MB buffer for every one of them.
            writer: Some(BufWriter::with_capacity(
                meta.unpacked_size.clamp(64 * 1024, 1024 * 1024) as usize,
                file,
            )),
            written: 0,
            failed: None,
        };
        let result = process_entry(handle, &mut sink);
        if let Some(out) = sink.writer.as_mut() {
            out.flush()?;
        }
        result?;
        let written = sink.written;
        drop(sink);
        extraction.commit(staged, meta.restore)?;
        if written < meta.unpacked_size {
            tracker.inc_bytes(meta.unpacked_size - written);
        }
        tracker.inc_files(1);
        Ok(())
    })?;

    extraction.finish();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::Rar,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test_rar(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    cancel.check()?;

    // Header-only pass, so the bar has a total to work with.
    if let Ok(listing) = list_rar(archive_path, password) {
        tracker.set_totals(listing.entry_count as u64, listing.total_uncompressed);
    }

    let mut tested = 0u64;
    let mut bytes = 0u64;
    let volume_dir = volume_dir_of(archive_path);

    walk_rar_archive(archive_path, password, |handle, meta| {
        cancel.check()?;
        let norm = normalize_archive_entry_path(&meta.raw_name)?;
        tracker.set_current_file(&norm);
        if meta.is_dir {
            return skip_entry(handle);
        }
        let mut sink = StreamSink {
            budget: None,
            volume_dir: &volume_dir,
            collect: None,
            tracker,
            cancel,
            writer: None,
            written: 0,
            failed: None,
        };
        process_entry(handle, &mut sink)?;
        bytes = bytes.saturating_add(sink.written);
        tested += 1;
        tracker.inc_files(1);
        Ok(())
    })?;

    tracker.finish();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format: ArchiveFormat::Rar,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_rar(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
) -> Result<PreviewContent, RustyRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let volume_dir = volume_dir_of(archive_path);
    let mut found: Option<PreviewContent> = None;

    walk_rar_archive(archive_path, password, |handle, meta| {
        if found.is_some() {
            return skip_entry(handle);
        }
        let norm = match normalize_archive_entry_path(&meta.raw_name) {
            Ok(norm) => norm,
            Err(_) => return skip_entry(handle),
        };
        if norm != target_norm || meta.is_dir {
            return skip_entry(handle);
        }
        if meta.encrypted && password.is_none() {
            return Err(RustyRarError::PasswordRequired);
        }
        let tracker = ProgressTracker::noop("preview");
        let cancel = CancelToken::new();
        let mut sink = StreamSink {
            budget: None,
            volume_dir: &volume_dir,
            collect: Some(Vec::with_capacity(meta.unpacked_size.min(4 * 1024 * 1024) as usize)),
            tracker: &tracker,
            cancel: &cancel,
            writer: None,
            written: 0,
            failed: None,
        };
        process_entry(handle, &mut sink)?;
        let data = sink.collect.take().unwrap_or_default();
        found = Some(build_preview(&norm, &data, meta.unpacked_size));
        Ok(())
    })?;

    found.ok_or_else(|| RustyRarError::EntryNotFound(entry_path.to_owned()))
}

/// Creates a `.rar` archive with the pure-Rust `rar-rs` writer (RAR5 container).
///
/// This does not call WinRAR or UnRAR, and it does not use their code. The archive
/// structure comes from the public RAR5 format description. Test with the UnRAR-based
/// reader in this crate, and with WinRAR itself where you can.
#[allow(clippy::too_many_arguments)] // same shape as the other writers
pub fn create_rar(
    inputs: &[PathBuf],
    output_path: &Path,
    rar: &RarOptions,
    level: CompressionLevel,
    password: Option<&str>,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    // 0 = all cores. rar-rs packs noticeably tighter on one thread but is many times slower
    // there, so only "maximum" without an explicit thread count pays that price.
    rar_rs::set_compression_threads(match (threads, level) {
        (0, CompressionLevel::Maximum) => 1,
        _ => threads,
    });
    validate_rar_options(rar, password)?;

    let level_value = rar.level.unwrap_or(match level {
        CompressionLevel::Store => 0,
        CompressionLevel::Fast => 1,
        CompressionLevel::Normal => 3,
        CompressionLevel::Maximum => 5,
    });
    let rar_level = RarLevel::try_from(level_value).map_err(|_| {
        RustyRarError::InvalidInput(format!("RAR compression level must be 0..=5, got {level_value}"))
    })?;

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }

    // The same sanitized names as the other writers, so no path can escape the archive.
    let (items, total_bytes) = collect_input_items(inputs)?;
    let file_count = items.iter().filter(|i| !i.is_dir).count() as u64;
    tracker.set_totals(file_count, total_bytes);

    // The library reports cumulative bytes from its worker threads. A scoped poller turns
    // them into deltas for the tracker, so the callback itself stays cheap and 'static.
    let done_bytes = Arc::new(AtomicU64::new(0));
    let mut options = WriterOptions::new()
        .compression(ArchiveVersion::V50)
        .solid_mode(if rar.solid {
            SolidMode::Continuous
        } else {
            SolidMode::Disabled
        })
        .recovery_percent(rar.recovery_percent)
        .with_cancel(cancel.cancel_flag());
    if let Some(pw) = password {
        options = options.password(pw).encrypt_headers(rar.encrypt_headers);
    }
    if let Some(size) = rar.volume_size {
        options = options.volume_size(size);
    }
    // rar-rs reports progress per member: `done` restarts at 0 for every file. Each file's
    // reports are turned into deltas here, so the poller always sees a growing total.
    let item_reported = Arc::new(AtomicU64::new(0));
    let member_last: Arc<Mutex<HashMap<usize, u64>>> = Arc::new(Mutex::new(HashMap::new()));
    {
        let cb_done = Arc::clone(&done_bytes);
        let cb_item = Arc::clone(&item_reported);
        let cb_last = Arc::clone(&member_last);
        options = options.with_member_progress(move |index, done, _total| {
            let mut last = cb_last.lock().unwrap_or_else(|e| e.into_inner());
            let prev = last.insert(index, done).unwrap_or(0);
            let delta = done.saturating_sub(prev);
            drop(last);
            cb_done.fetch_add(delta, Ordering::Relaxed);
            cb_item.fetch_add(delta, Ordering::Relaxed);
        });
    }

    let entry_options = EntryWriteOptions::new().compression_level(rar_level);
    let stop = AtomicBool::new(false);

    let report = std::thread::scope(|scope| {
        let poller = scope.spawn(|| {
            let mut last = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let now = done_bytes.load(Ordering::Relaxed);
                if now > last {
                    tracker.inc_bytes(now - last);
                    last = now;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let now = done_bytes.load(Ordering::Relaxed);
            if now > last {
                tracker.inc_bytes(now - last);
            }
        });

        let result = (|| -> Result<rar_rs::WriteReport, RustyRarError> {
            let mut writer = ArchiveWriter::create_with(output_path, options).map_err(map_writer_error)?;
            for item in &items {
                cancel.check()?;
                tracker.set_current_file(&item.archive_path);
                if item.is_dir {
                    writer
                        .add_directory_as(&item.disk_path, &item.archive_path)
                        .map_err(map_writer_error)?;
                } else {
                    member_last.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    item_reported.store(0, Ordering::Relaxed);
                    writer
                        .add_path_as_with(&item.disk_path, &item.archive_path, entry_options)
                        .map_err(map_writer_error)?;
                    // Count any bytes the callback did not report, so the total is exact.
                    let size = fs::metadata(&item.disk_path).map(|m| m.len()).unwrap_or(0);
                    let reported = item_reported.swap(0, Ordering::Relaxed);
                    done_bytes.fetch_add(size.saturating_sub(reported), Ordering::Relaxed);
                    tracker.inc_files(1);
                }
            }
            writer.finish().map_err(map_writer_error)
        })();

        stop.store(true, Ordering::Relaxed);
        let _ = poller.join();
        result
    })?;

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: report.primary_path().to_path_buf(),
        format: ArchiveFormat::Rar,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

/// Checks RAR options before any file is written, with messages the user can act on.
fn validate_rar_options(rar: &RarOptions, password: Option<&str>) -> Result<(), RustyRarError> {
    if let Some(level) = rar.level
        && level > 5 {
            return Err(RustyRarError::InvalidInput(format!(
                "RAR compression level must be 0..=5, got {level}"
            )));
        }
    if rar.recovery_percent > 100 {
        return Err(RustyRarError::InvalidInput(format!(
            "recovery record must be 0..=100 percent, got {}",
            rar.recovery_percent
        )));
    }
    if rar.encrypt_headers && password.is_none() {
        return Err(RustyRarError::InvalidInput(
            "encrypting headers needs a password".to_owned(),
        ));
    }
    if let Some(0) = rar.volume_size {
        return Err(RustyRarError::InvalidInput(
            "volume size must be greater than zero".to_owned(),
        ));
    }
    Ok(())
}

/// Maps `rar-rs` errors to ours. A cancel stays a cancel, so the UI shows it as one.
fn map_writer_error(err: rar_rs::RarError) -> RustyRarError {
    use rar_rs::ErrorCode;
    match err.code() {
        ErrorCode::Cancelled => RustyRarError::Cancelled,
        ErrorCode::WrongPassword => RustyRarError::InvalidPassword,
        ErrorCode::Io => RustyRarError::Io(std::io::Error::other(err.to_string())),
        _ => RustyRarError::Rar(err.to_string()),
    }
}

/// Repairs a damaged RAR archive from its recovery record (RAR5 inline recovery).
pub fn repair_rar(
    archive_path: &Path,
    output_path: &Path,
    password: Option<&str>,
) -> Result<RepairSummary, RustyRarError> {
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = RecoveryOptions::new();
    if let Some(pw) = password {
        options = options.password(pw);
    }
    let report = rar_rs::repair_archive_with(archive_path, output_path, options)
        .map_err(map_writer_error)?;
    // The library writes nothing for an intact archive. Copy it, so the caller always gets a file.
    if report.is_intact() {
        fs::copy(archive_path, output_path)?;
    }
    Ok(RepairSummary {
        output_path: output_path.to_path_buf(),
        repaired: report.is_repaired(),
        intact: report.is_intact(),
    })
}

/// UnRAR reports the time in MS-DOS format (local time), not as Unix seconds.
fn format_dos_time(dos: u32) -> Option<String> {
    Some(dos_time(dos)?.format("%Y-%m-%d %H:%M:%S").to_string())
}

fn dos_time(dos: u32) -> Option<chrono::NaiveDateTime> {
    let date = chrono::NaiveDate::from_ymd_opt(
        1980 + (dos >> 25) as i32,
        (dos >> 21) & 0x0F,
        (dos >> 16) & 0x1F,
    )?;
    date.and_hms_opt((dos >> 11) & 0x1F, (dos >> 5) & 0x3F, (dos & 0x1F) * 2)
}

/// Turns an UnRAR result code into our error type.
fn map_code(code: c_int) -> RustyRarError {
    match code {
        sys::ERAR_MISSING_PASSWORD => RustyRarError::PasswordRequired,
        sys::ERAR_BAD_PASSWORD => RustyRarError::InvalidPassword,
        sys::ERAR_BAD_DATA => {
            RustyRarError::Rar("RAR data is damaged, or the password is wrong".to_owned())
        }
        sys::ERAR_BAD_ARCHIVE => RustyRarError::Rar("not a valid RAR archive".to_owned()),
        sys::ERAR_EOPEN => RustyRarError::Rar("cannot open the archive file".to_owned()),
        sys::ERAR_ECREATE => RustyRarError::Rar("cannot create the output file".to_owned()),
        sys::ERAR_EWRITE => RustyRarError::Rar("cannot write the output file".to_owned()),
        other => RustyRarError::Rar(format!("UnRAR error code {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::format_dos_time;

    #[test]
    fn dos_time_is_decoded() {
        let dos = (46 << 25) | (12 << 21) | (23 << 16) | (14 << 11) | (45 << 5) | 15;
        assert_eq!(format_dos_time(dos).as_deref(), Some("2026-12-23 14:45:30"));
        assert_eq!(format_dos_time(0), None);
    }
}
