use std::fs;
use std::path::Path;

use rustyrar_core::{
    CancelToken, ExtractOptions, ExtractTarget, ProgressTracker, extract_archive, list_archive,
    test_archive,
};

/// Lists, tests and extracts untrusted bytes, then checks that extraction did
/// not write anything outside the destination folder.
pub fn exercise(data: &[u8], extension: &str) {
    let root = tempfile::tempdir().expect("temp dir");
    let archive = root.path().join(format!("input.{extension}"));
    fs::write(&archive, data).expect("write input");

    let tracker = ProgressTracker::noop("fuzz");
    let cancel = CancelToken::new();
    let _ = list_archive(&archive, None);
    let _ = test_archive(&archive, None, &tracker, &cancel);

    let out = root.path().join("a/b/out");
    let options = ExtractOptions {
        archive_path: archive.clone(),
        target: ExtractTarget::Custom(out.clone()),
        password: None,
        selected_entries: Vec::new(),
        overwrite: true,
    };
    let _ = extract_archive(&options, 1, &tracker, &cancel);
    assert_contained(root.path(), &archive, &out);
}

fn assert_contained(root: &Path, archive: &Path, out: &Path) {
    for entry in walkdir::WalkDir::new(root).into_iter().flatten() {
        let path = entry.path();
        assert!(
            path == archive || path.starts_with(out) || out.starts_with(path),
            "extraction escaped the destination: {}",
            path.display()
        );
        if entry.path_is_symlink() {
            if let (Ok(target), Ok(out)) = (fs::canonicalize(path), fs::canonicalize(out)) {
                assert!(
                    target.starts_with(out),
                    "symlink points outside the destination: {}",
                    target.display()
                );
            }
        }
    }
}
