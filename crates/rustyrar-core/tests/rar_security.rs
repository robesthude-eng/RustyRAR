//! RAR path safety (Zip-Slip) on extraction and creation, plus RAR4 writer coverage.
//!
//! Hostile archives are written with `rar-rs` directly, because `create_archive` itself
//! refuses to produce such names. The tests then read them back through the crate's own
//! extraction code and check that nothing lands outside the destination folder.

use rar_rs::{ArchiveVersion, ArchiveWriter, EntryWriteOptions, WriterOptions};
use rustyrar_core::{
    CancelToken, ExtractOptions, ExtractTarget, ProgressTracker, RustyRarError, extract_archive,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Writes one RAR with a single member whose stored name is `member_name`, exactly as given.
fn write_rar_with_name(archive: &Path, source: &Path, member_name: &str) {
    let options = WriterOptions::new().compression(ArchiveVersion::V50);
    let mut writer = ArchiveWriter::create_with(archive, options).expect("create writer");
    writer
        .add_path_as_with(source, member_name, EntryWriteOptions::new())
        .expect("add hostile member");
    writer.finish().expect("finish archive");
}

fn extract_to(archive: &Path, dest: &Path) -> Result<(), RustyRarError> {
    let opts = ExtractOptions {
        archive_path: archive.to_path_buf(),
        target: ExtractTarget::Custom(dest.to_path_buf()),
        password: None,
        selected_entries: Vec::new(),
        overwrite: true,
    };
    extract_archive(
        &opts,
        0,
        &ProgressTracker::noop("extract"),
        &CancelToken::new(),
    )
    .map(|_| ())
}

fn payload(dir: &Path) -> PathBuf {
    let path = dir.join("payload.txt");
    fs::write(&path, "PAYLOAD-MUST-NOT-ESCAPE").unwrap();
    path
}

#[test]
fn extract_rejects_parent_traversal_entry() {
    let tmp = TempDir::new().unwrap();
    let src = payload(tmp.path());
    let archive = tmp.path().join("evil.rar");
    write_rar_with_name(&archive, &src, "../escaped.txt");

    let dest = tmp.path().join("restored");
    let err = extract_to(&archive, &dest).expect_err("'..' entry must be refused");
    assert!(
        matches!(err, RustyRarError::UnsafePath { .. }),
        "expected UnsafePath, got {err:?}"
    );
    // The file would have landed in `tmp`, one level above the destination.
    assert!(
        !tmp.path().join("escaped.txt").exists(),
        "entry escaped the destination"
    );
}

#[test]
fn absolute_member_name_never_lands_outside_the_destination() {
    // rar-rs strips the leading '/' when it writes, so the stored name is relative. The
    // extractor must then keep the file inside the destination (or refuse it).
    let tmp = TempDir::new().unwrap();
    let src = payload(tmp.path());
    let target = tmp.path().join("absolute-escape.txt");
    let archive = tmp.path().join("abs.rar");
    write_rar_with_name(&archive, &src, &target.to_string_lossy());

    let dest = tmp.path().join("restored");
    match extract_to(&archive, &dest) {
        Err(err) => assert!(
            matches!(err, RustyRarError::UnsafePath { .. }),
            "got {err:?}"
        ),
        Ok(()) => {
            let inside = fs::read_dir(&dest).unwrap().count() > 0;
            assert!(
                inside,
                "extraction succeeded but wrote nothing into the destination"
            );
        }
    }
    assert!(
        !target.exists(),
        "absolute entry was written outside the destination"
    );
}

#[test]
fn raw_absolute_and_drive_names_are_refused() {
    // Names as stored in a hostile archive, before any writer could strip them.
    let root = TempDir::new().unwrap();
    for raw in [
        "/etc/passwd",
        "/abs/evil.txt",
        "C:\\Windows\\evil.txt",
        "C:evil.txt",
        "\\\\server\\share\\evil.txt",
        "a/../../evil.txt",
        "..\\evil.txt",
    ] {
        let res = rustyrar_core::sanitize_extract_path(root.path(), raw);
        assert!(
            matches!(res, Err(RustyRarError::UnsafePath { .. })),
            "raw name {raw:?} was not refused: {res:?}"
        );
    }
    // A plain nested name is still accepted and stays under the root.
    let ok = rustyrar_core::sanitize_extract_path(root.path(), "docs/readme.txt").unwrap();
    assert!(ok.starts_with(root.path()));
}

#[test]
fn extract_rejects_dotdot_hidden_in_nested_name() {
    let tmp = TempDir::new().unwrap();
    let src = payload(tmp.path());
    let archive = tmp.path().join("nested.rar");
    write_rar_with_name(&archive, &src, "docs/../../escaped2.txt");

    let dest = tmp.path().join("restored");
    let err = extract_to(&archive, &dest).expect_err("nested '..' must be refused");
    assert!(
        matches!(err, RustyRarError::UnsafePath { .. }),
        "got {err:?}"
    );
    assert!(!tmp.path().join("escaped2.txt").exists());
}

/// Symlink creation needs extra rights on Windows, so this test is compiled on Unix only.
#[cfg(unix)]
#[test]
fn creation_does_not_follow_symlink_out_of_the_input_folder() {
    use rustyrar_core::{
        ArchiveFormat, CompressionLevel, CreateOptions, RarOptions, create_archive, list_archive,
    };
    let tmp = TempDir::new().unwrap();
    let secret = tmp.path().join("secret.txt");
    fs::write(&secret, "TOP-SECRET-OUTSIDE-ROOT").unwrap();

    let project = tmp.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("ok.txt"), "inside").unwrap();
    std::os::unix::fs::symlink(&secret, project.join("link.txt")).unwrap();

    let archive = tmp.path().join("out.rar");
    let opts = CreateOptions {
        inputs: vec![project],
        output_path: archive.clone(),
        format: ArchiveFormat::Rar,
        level: CompressionLevel::Normal,
        password: None,
        threads: 0,
        rar: RarOptions::default(),
    };
    create_archive(&opts, &ProgressTracker::noop("create"), &CancelToken::new())
        .expect("create should skip the symlink, not fail");

    // Whatever the archive holds, the outside file's bytes must not be inside it.
    let dest = tmp.path().join("restored");
    extract_to(&archive, &dest).unwrap();
    let listing = list_archive(&archive, None).unwrap();
    assert!(
        listing.entries.iter().all(|e| !e.path.contains("link.txt")),
        "symlink was archived: {:?}",
        listing.entries.iter().map(|e| &e.path).collect::<Vec<_>>()
    );
    for entry in fs::read_dir(&dest).unwrap().flatten() {
        let bytes = fs::read(entry.path()).unwrap_or_default();
        assert!(
            !bytes.windows(10).any(|w| w == b"TOP-SECRET"),
            "outside-root content leaked into the archive"
        );
    }
}

#[test]
fn rar4_writer_output_is_readable_through_the_unrar_reader() {
    let tmp = TempDir::new().unwrap();
    let src = payload(tmp.path());
    let archive = tmp.path().join("legacy.rar");
    let options = WriterOptions::new().compression(ArchiveVersion::V29);
    let mut writer = ArchiveWriter::create_with(&archive, options).expect("RAR4 writer");
    writer
        .add_path_as_with(&src, "legacy/payload.txt", EntryWriteOptions::new())
        .expect("add member");
    writer.finish().expect("finish RAR4");

    let dest = tmp.path().join("restored");
    extract_to(&archive, &dest).expect("RAR4 extraction");
    assert_eq!(
        fs::read_to_string(dest.join("legacy/payload.txt")).unwrap(),
        "PAYLOAD-MUST-NOT-ESCAPE"
    );
}
