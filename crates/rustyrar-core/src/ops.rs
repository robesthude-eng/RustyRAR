use std::path::{Path, PathBuf};

use crate::detect::{archive_folder_stem, detect_format};
use crate::formats::{rar_fmt, sevenz_fmt, tar_fmt, zip_fmt, zstd_fmt};
use crate::model::{
    ArchiveFormat, ArchiveListing, CreateOptions, ExtractOptions, ExtractTarget, OperationSummary,
    PreviewContent, RepairSummary, TestSummary, UpdateOptions,
};
use crate::progress::{CancelToken, ProgressTracker};
use crate::formats::matches_selection;
use crate::safety::{parent_of, same_file, ConflictPolicy, TEMP_PREFIX};
use crate::security::sanitize_extract_path;
use crate::RustyRarError;

/// Inspect an archive's contents without extracting it to disk.
pub fn list_archive(
    archive_path: &Path,
    password: Option<&str>,
) -> Result<ArchiveListing, RustyRarError> {
    let format = detect_format(archive_path)?;
    match format {
        ArchiveFormat::Zip => zip_fmt::list_zip(archive_path, password),
        ArchiveFormat::SevenZ => sevenz_fmt::list_7z(archive_path, password),
        ArchiveFormat::Rar => rar_fmt::list_rar(archive_path, password),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::list_tar(archive_path, format)
        }
        ArchiveFormat::Zst => zstd_fmt::list_zst(archive_path),
    }
}

/// Resolve the effective output directory for `ExtractTarget`.
pub fn resolve_extract_destination(archive_path: &Path, target: &ExtractTarget) -> PathBuf {
    let parent = archive_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match target {
        ExtractTarget::Here => parent.to_path_buf(),
        ExtractTarget::ToFolder => parent.join(archive_folder_stem(archive_path)),
        ExtractTarget::Custom(path) => path.clone(),
    }
}

/// Each format wraps the reader and writer errors in its own way, so a cancelled operation is
/// reported as `Cancelled` here, for all of them.
fn cancelled_or<T>(
    result: Result<T, RustyRarError>,
    cancel: &CancelToken,
) -> Result<T, RustyRarError> {
    match result {
        Err(_) if cancel.is_cancelled() => Err(RustyRarError::Cancelled),
        other => other,
    }
}

/// Extract an archive (full or selected entries) with Zip-Slip protection, progress tracking,
/// and cooperative cancellation.
pub fn extract_archive(
    opts: &ExtractOptions,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    let policy = if opts.overwrite {
        ConflictPolicy::Overwrite
    } else {
        ConflictPolicy::Fail
    };
    extract_archive_with(opts, policy, threads, tracker, cancel)
}

/// Paths of files that extracting `opts` would replace. Ask the user before extracting
/// if this is not empty.
pub fn find_conflicts(opts: &ExtractOptions) -> Result<Vec<PathBuf>, RustyRarError> {
    let dest = resolve_extract_destination(&opts.archive_path, &opts.target);
    let listing = list_archive(
        &opts.archive_path,
        opts.password.as_deref().filter(|s| !s.is_empty()),
    )?;
    Ok(listing
        .entries
        .iter()
        .filter(|e| !e.is_dir && matches_selection(&e.path, &opts.selected_entries))
        .filter_map(|e| sanitize_extract_path(&dest, &e.path).ok())
        .filter(|path| path.is_file())
        .collect())
}

/// Like [`extract_archive`], with an explicit rule for existing files.
/// `opts.overwrite` is ignored.
pub fn extract_archive_with(
    opts: &ExtractOptions,
    policy: ConflictPolicy,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    let format = detect_format(&opts.archive_path)?;
    let dest_dir = resolve_extract_destination(&opts.archive_path, &opts.target);
    let pw = opts.password.as_deref().filter(|s| !s.is_empty());

    let result = match format {
        ArchiveFormat::Zip => zip_fmt::extract_zip(
            &opts.archive_path,
            &dest_dir,
            pw,
            &opts.selected_entries,
            policy,
            threads,
            tracker,
            cancel,
        ),
        ArchiveFormat::SevenZ => sevenz_fmt::extract_7z(
            &opts.archive_path,
            &dest_dir,
            pw,
            &opts.selected_entries,
            policy,
            tracker,
            cancel,
        ),
        ArchiveFormat::Rar => rar_fmt::extract_rar(
            &opts.archive_path,
            &dest_dir,
            pw,
            &opts.selected_entries,
            policy,
            tracker,
            cancel,
        ),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::extract_tar(
                &opts.archive_path,
                &dest_dir,
                format,
                &opts.selected_entries,
                policy,
                tracker,
                cancel,
            )
        }
        ArchiveFormat::Zst => zstd_fmt::extract_zst(
            &opts.archive_path,
            &dest_dir,
            policy,
            tracker,
            cancel,
        ),
    };
    cancelled_or(result, cancel)
}

/// Runs `write` against a file in a temporary folder next to `output`, and moves the result
/// into place only after it succeeded. A failed or cancelled operation leaves an existing
/// file as it was. `write` returns the path of the main file it made (the first volume of a
/// split archive); the returned path is its final place.
fn write_staged<T>(
    output: &Path,
    write: impl FnOnce(&Path) -> Result<(T, PathBuf), RustyRarError>,
) -> Result<(T, PathBuf), RustyRarError> {
    let name = output
        .file_name()
        .ok_or_else(|| RustyRarError::InvalidInput("output has no file name".to_owned()))?;
    let parent = parent_of(output);
    std::fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempdir_in(parent)?;
    let (value, primary) = write(&stage.path().join(name))?;
    let primary_name = primary.file_name().unwrap_or(name).to_owned();
    for entry in std::fs::read_dir(stage.path())? {
        let entry = entry?;
        std::fs::rename(entry.path(), parent.join(entry.file_name()))?;
    }
    let final_path = if primary_name == name {
        output.to_path_buf()
    } else {
        parent.join(primary_name)
    };
    Ok((value, final_path))
}

fn reject_output_as_input(output: &Path, inputs: &[PathBuf]) -> Result<(), RustyRarError> {
    if inputs.iter().any(|input| same_file(input, output)) {
        return Err(RustyRarError::InvalidInput(format!(
            "the output file is also an input: {}",
            output.display()
        )));
    }
    Ok(())
}

/// Repair a damaged `.rar` archive from its recovery record, writing the result to `output_path`.
pub fn repair_rar(
    archive_path: &Path,
    output_path: &Path,
    password: Option<&str>,
) -> Result<RepairSummary, RustyRarError> {
    reject_output_as_input(output_path, &[archive_path.to_path_buf()])?;
    let (mut summary, path) = write_staged(output_path, |staged| {
        let summary = rar_fmt::repair_rar(archive_path, staged, password)?;
        Ok((summary, staged.to_path_buf()))
    })?;
    summary.output_path = path;
    Ok(summary)
}

/// Create an archive (`.zip`, `.7z`, `.rar`, `.tar`, `.tar.gz`, `.tar.zst`, `.gz`, `.zst`) with optional
/// compression levels, multi-threading, and encryption (AES-256 for `.zip` / `.7z`, `.rar` with password).
pub fn create_archive(
    opts: &CreateOptions,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    if !opts.format.supports_create() {
        return Err(RustyRarError::UnsupportedFormat(format!(
            "creating {} archives is not supported",
            opts.format.label()
        )));
    }
    let pw = opts.password.as_deref().filter(|s| !s.is_empty());
    if pw.is_some() && !opts.format.supports_encryption() {
        return Err(RustyRarError::InvalidInput(format!(
            "{} format does not support AES-256 encryption; choose ZIP or 7Z",
            opts.format.label()
        )));
    }

    reject_output_as_input(&opts.output_path, &opts.inputs)?;

    let write = |output_path: &Path| match opts.format {
        ArchiveFormat::Zip => zip_fmt::create_zip(
            &opts.inputs,
            output_path,
            opts.level,
            pw,
            opts.threads,
            tracker,
            cancel,
        ),
        ArchiveFormat::SevenZ => sevenz_fmt::create_7z(
            &opts.inputs,
            output_path,
            opts.level,
            pw,
            opts.threads,
            tracker,
            cancel,
        ),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::Gz => tar_fmt::create_tar_or_gz(
            &opts.inputs,
            output_path,
            opts.format,
            opts.level,
            tracker,
            cancel,
        ),
        ArchiveFormat::Zst | ArchiveFormat::TarZst => zstd_fmt::create_zst(
            &opts.inputs,
            output_path,
            opts.format,
            opts.level,
            opts.threads,
            tracker,
            cancel,
        ),
        ArchiveFormat::Rar => rar_fmt::create_rar(
            &opts.inputs,
            output_path,
            &opts.rar,
            opts.level,
            pw,
            opts.threads,
            tracker,
            cancel,
        ),
    };

    let result = write_staged(&opts.output_path, |staged| {
        let summary = write(staged)?;
        cancel.check()?;
        let primary = summary.output_path.clone();
        Ok((summary, primary))
    })
    .map(|(mut summary, path)| {
        summary.output_path = path;
        summary
    });
    cancelled_or(result, cancel)
}

/// Verify archive readability, path safety, and decompression checksums without writing files.
pub fn test_archive(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    let format = detect_format(archive_path)?;
    let pw = password.filter(|s| !s.is_empty());
    let result = match format {
        ArchiveFormat::Zip => zip_fmt::test_zip(archive_path, pw, tracker, cancel),
        ArchiveFormat::SevenZ => sevenz_fmt::test_7z(archive_path, pw, tracker, cancel),
        ArchiveFormat::Rar => rar_fmt::test_rar(archive_path, pw, tracker, cancel),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::test_tar(archive_path, format, tracker, cancel)
        }
        ArchiveFormat::Zst => zstd_fmt::test_zst(archive_path, tracker, cancel),
    };
    cancelled_or(result, cancel)
}

/// Read an archive entry into memory (bounded to preview caps) for in-app text/code/image preview.
pub fn preview_entry(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
) -> Result<PreviewContent, RustyRarError> {
    let format = detect_format(archive_path)?;
    let pw = password.filter(|s| !s.is_empty());
    match format {
        ArchiveFormat::Zip => zip_fmt::preview_zip(archive_path, entry_path, pw),
        ArchiveFormat::SevenZ => sevenz_fmt::preview_7z(archive_path, entry_path, pw),
        ArchiveFormat::Rar => rar_fmt::preview_rar(archive_path, entry_path, pw),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::preview_tar_or_gz(archive_path, format, entry_path)
        }
        ArchiveFormat::Zst => zstd_fmt::preview_zst(archive_path, entry_path),
    }
}

/// Add files to, or delete entries from, an existing ZIP archive. The archive is rebuilt in a
/// temporary file and replaced only when that succeeded.
pub fn update_archive(
    opts: &UpdateOptions,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    let format = detect_format(&opts.archive_path)?;
    if format != ArchiveFormat::Zip {
        return Err(RustyRarError::UnsupportedFormat(format!(
            "adding and deleting entries works with ZIP archives, not {}",
            format.label()
        )));
    }
    if opts.add.is_empty() && opts.delete.is_empty() {
        return Err(RustyRarError::InvalidInput("nothing to add or delete".to_owned()));
    }
    reject_output_as_input(&opts.archive_path, &opts.add)?;
    let result = write_staged(&opts.archive_path, |staged| {
        let summary = zip_fmt::rewrite_zip(
            &opts.archive_path,
            staged,
            &opts.add,
            &opts.delete,
            opts.level,
            opts.password.as_deref().filter(|s| !s.is_empty()),
            opts.threads,
            tracker,
            cancel,
        )?;
        cancel.check()?;
        Ok((summary, staged.to_path_buf()))
    })
    .map(|(mut summary, path)| {
        summary.output_path = path;
        summary
    });
    cancelled_or(result, cancel)
}
