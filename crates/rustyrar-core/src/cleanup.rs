//! "Compress and delete": remove the sources only when the archive provably holds them.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::formats::collect_input_items;
use crate::model::ArchiveFormat;
use crate::progress::{CancelToken, ProgressTracker};
use crate::safety::{parent_of, same_file};
use crate::{RustyRarError, detect_format, list_archive, test_archive};

fn refuse(reason: String) -> RustyRarError {
    RustyRarError::InvalidInput(reason)
}

/// Call before creating an archive whose sources will be deleted afterwards. It refuses an
/// archive inside a source folder, and sources with links (links are never archived).
pub fn check_delete_is_safe(inputs: &[PathBuf], archive: &Path) -> Result<(), RustyRarError> {
    let archive_dir = fs::canonicalize(parent_of(archive)).ok();
    for input in inputs {
        if same_file(input, archive) {
            return Err(refuse("the archive is one of the files to delete".to_owned()));
        }
        if input.is_dir() {
            let root = fs::canonicalize(input)?;
            if archive_dir.as_ref().is_some_and(|d| d.starts_with(&root)) {
                return Err(refuse(format!(
                    "the archive is inside the folder to delete: {}",
                    input.display()
                )));
            }
        }
        for entry in WalkDir::new(input).follow_links(false) {
            let entry = entry.map_err(|e| RustyRarError::Io(e.into()))?;
            let kind = entry.file_type();
            if entry.path_is_symlink() || !(kind.is_file() || kind.is_dir()) {
                return Err(refuse(format!(
                    "links and special files are not stored in the archive: {}",
                    entry.path().display()
                )));
            }
        }
    }
    Ok(())
}

/// Verifies the finished archive, then deletes exactly the files that it holds. Folders are
/// removed only when empty, so a file that appeared in the meantime survives.
pub fn delete_sources(
    inputs: &[PathBuf],
    archive: &Path,
    password: Option<&str>,
    cancel: &CancelToken,
) -> Result<(), RustyRarError> {
    check_delete_is_safe(inputs, archive)?;
    let (items, _) = collect_input_items(inputs)?;
    let format = detect_format(archive)?;
    let tested = test_archive(archive, password, &ProgressTracker::noop("verify"), cancel)?;

    if matches!(format, ArchiveFormat::Gz | ArchiveFormat::Zst) {
        let [item] = items.as_slice() else {
            return Err(refuse("a single-stream archive holds only one file".to_owned()));
        };
        if item.is_dir || tested.bytes_verified != fs::metadata(&item.disk_path)?.len() {
            return Err(refuse("the archive does not match the source file".to_owned()));
        }
    } else {
        let stored: HashMap<String, u64> = list_archive(archive, password)?
            .entries
            .into_iter()
            .filter(|e| !e.is_dir)
            .map(|e| (e.path, e.size))
            .collect();
        for item in items.iter().filter(|i| !i.is_dir) {
            let size = fs::metadata(&item.disk_path)?.len();
            if stored.get(&item.archive_path) != Some(&size) {
                return Err(refuse(format!(
                    "not stored completely in the archive: {}",
                    item.disk_path.display()
                )));
            }
        }
    }

    cancel.check()?;
    for item in items.iter().filter(|i| !i.is_dir) {
        fs::remove_file(&item.disk_path)?;
    }
    let mut dirs: Vec<&PathBuf> = items.iter().filter(|i| i.is_dir).map(|i| &i.disk_path).collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for dir in dirs {
        fs::remove_dir(dir)?;
    }
    Ok(())
}
