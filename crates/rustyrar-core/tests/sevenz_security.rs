//! 7z archives from untrusted sources: hostile names and wrong passwords.

use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, CreateOptions, ExtractOptions, ExtractTarget,
    ProgressTracker, RustyRarError, create_archive, extract_archive,
};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
use std::fs;
use std::io::Cursor;
use std::path::Path;

fn extract(archive: &Path, dest: &Path, password: Option<&str>) -> Result<(), RustyRarError> {
    let opts = ExtractOptions {
        archive_path: archive.to_path_buf(),
        target: ExtractTarget::Custom(dest.to_path_buf()),
        password: password.map(str::to_owned),
        selected_entries: vec![],
        overwrite: false,
    };
    extract_archive(&opts, 1, &ProgressTracker::noop("extract"), &CancelToken::new()).map(|_| ())
}

#[test]
fn traversal_names_never_escape_the_destination() {
    for name in ["../evil.txt", "a/../../evil.txt", "..\\evil.txt"] {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("bad.7z");
        let mut writer = ArchiveWriter::create(&archive).unwrap();
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(Cursor::new(b"evil")))
            .unwrap();
        writer.finish().unwrap();

        let out = dir.path().join("out");
        assert!(extract(&archive, &out, None).is_err(), "{name} was accepted");
        assert!(!dir.path().join("evil.txt").exists(), "{name} escaped");
    }
}

#[test]
fn wrong_or_missing_password_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("secret.txt");
    fs::write(&input, "top secret ".repeat(1000)).unwrap();
    let archive = dir.path().join("p.7z");
    let opts = CreateOptions {
        inputs: vec![input],
        output_path: archive.clone(),
        format: ArchiveFormat::SevenZ,
        level: CompressionLevel::Normal,
        password: Some("right".to_owned()),
        threads: 1,
        rar: Default::default(),
    };
    create_archive(&opts, &ProgressTracker::noop("create"), &CancelToken::new()).unwrap();

    for password in [None, Some("wrong")] {
        let out = dir.path().join(format!("out-{password:?}").replace(['"', '(', ')'], ""));
        assert!(extract(&archive, &out, password).is_err());
        assert!(!out.join("secret.txt").exists());
    }
}
