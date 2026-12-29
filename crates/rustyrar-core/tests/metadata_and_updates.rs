//! File times and permissions, conflict rules, ZIP updates and parallel writers.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, ConflictPolicy, CreateOptions, ExtractOptions,
    ExtractTarget, ProgressTracker, RarOptions, RustyRarError, UpdateOptions, create_archive,
    extract_archive_with, find_conflicts, list_archive, test_archive, update_archive,
};

/// 2020-03-04 05:06:08 UTC. Even seconds, because ZIP and DOS times have a two-second step.
const OLD: u64 = 1_583_298_368;

fn tracker() -> ProgressTracker {
    ProgressTracker::new("test", 0, 0, |_| {})
}

fn set_time(path: &Path, secs: u64) {
    let time = UNIX_EPOCH + Duration::from_secs(secs);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(time))
        .unwrap();
}

fn seconds(path: &Path) -> u64 {
    fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A folder with many small files, an empty file, an empty folder and one "program".
fn source(root: &Path) -> PathBuf {
    let src = root.join("src");
    fs::create_dir_all(src.join("sub/empty")).unwrap();
    for i in 0..40 {
        fs::write(src.join(format!("sub/{i}.txt")), format!("file {i}\n").repeat(200)).unwrap();
    }
    fs::write(src.join("nothing"), b"").unwrap();
    fs::write(src.join("run.sh"), b"#!/bin/sh\necho hi\n").unwrap();
    set_time(&src.join("run.sh"), OLD);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(src.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    src
}

fn create(src: &Path, output: &Path, format: ArchiveFormat, password: Option<&str>) {
    let opts = CreateOptions {
        inputs: vec![src.to_path_buf()],
        output_path: output.to_path_buf(),
        format,
        level: CompressionLevel::Normal,
        password: password.map(str::to_owned),
        threads: 4,
        rar: RarOptions::default(),
    };
    create_archive(&opts, &tracker(), &CancelToken::new()).unwrap();
}

fn extract_options(archive: &Path, dest: &Path, password: Option<&str>) -> ExtractOptions {
    ExtractOptions {
        archive_path: archive.to_path_buf(),
        target: ExtractTarget::Custom(dest.to_path_buf()),
        password: password.map(str::to_owned),
        selected_entries: Vec::new(),
        overwrite: false,
    }
}

fn extract(opts: &ExtractOptions, policy: ConflictPolicy) -> Result<(), RustyRarError> {
    extract_archive_with(opts, policy, 4, &tracker(), &CancelToken::new()).map(|_| ())
}

fn assert_same_tree(src: &Path, out: &Path) {
    for i in 0..40 {
        let name = format!("sub/{i}.txt");
        assert_eq!(fs::read(src.join(&name)).unwrap(), fs::read(out.join(&name)).unwrap());
    }
    assert_eq!(fs::read(out.join("nothing")).unwrap(), b"");
    assert!(out.join("sub/empty").is_dir());
}

#[test]
fn every_container_format_restores_time_and_permissions() {
    let cases = [
        ("a.zip", ArchiveFormat::Zip),
        ("a.7z", ArchiveFormat::SevenZ),
        ("a.rar", ArchiveFormat::Rar),
        ("a.tar", ArchiveFormat::Tar),
        ("a.tar.gz", ArchiveFormat::TarGz),
        ("a.tar.zst", ArchiveFormat::TarZst),
    ];
    let root = tempfile::tempdir().unwrap();
    let src = source(root.path());
    for (name, format) in cases {
        let archive = root.path().join(name);
        create(&src, &archive, format, None);
        let dest = root.path().join(format!("out-{name}"));
        extract(&extract_options(&archive, &dest, None), ConflictPolicy::Fail).unwrap();
        let out = dest.join("src");
        assert_same_tree(&src, &out);
        assert_eq!(seconds(&out.join("run.sh")), OLD, "time lost in {name}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(out.join("run.sh")).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "execute bit lost in {name}");
        }
    }
}

#[test]
fn encrypted_zip_and_7z_keep_every_file() {
    let root = tempfile::tempdir().unwrap();
    let src = source(root.path());
    for (name, format) in [("e.zip", ArchiveFormat::Zip), ("e.7z", ArchiveFormat::SevenZ)] {
        let archive = root.path().join(name);
        create(&src, &archive, format, Some("s3cret"));
        test_archive(&archive, Some("s3cret"), &tracker(), &CancelToken::new()).unwrap();
        assert!(test_archive(&archive, Some("wrong"), &tracker(), &CancelToken::new()).is_err());
        let dest = root.path().join(format!("out-{name}"));
        extract(&extract_options(&archive, &dest, Some("s3cret")), ConflictPolicy::Fail).unwrap();
        assert_same_tree(&src, &dest.join("src"));
    }
}

#[test]
fn one_file_can_be_taken_out_of_a_solid_7z() {
    let root = tempfile::tempdir().unwrap();
    let src = source(root.path());
    let archive = root.path().join("s.7z");
    create(&src, &archive, ArchiveFormat::SevenZ, None);
    let dest = root.path().join("out");
    let mut opts = extract_options(&archive, &dest, None);
    opts.selected_entries = vec!["src/sub/31.txt".to_owned()];
    extract(&opts, ConflictPolicy::Fail).unwrap();
    assert_eq!(
        fs::read(dest.join("src/sub/31.txt")).unwrap(),
        fs::read(src.join("sub/31.txt")).unwrap()
    );
    assert!(!dest.join("src/sub/30.txt").exists());
}

#[test]
fn conflict_rules_protect_existing_files() {
    let root = tempfile::tempdir().unwrap();
    let src = source(root.path());
    for (name, format) in [
        ("c.zip", ArchiveFormat::Zip),
        ("c.7z", ArchiveFormat::SevenZ),
        ("c.rar", ArchiveFormat::Rar),
        ("c.tar.gz", ArchiveFormat::TarGz),
    ] {
        let archive = root.path().join(name);
        create(&src, &archive, format, None);
        let dest = root.path().join(format!("out-{name}"));
        let mine = dest.join("src/run.sh");
        fs::create_dir_all(mine.parent().unwrap()).unwrap();
        fs::write(&mine, b"mine").unwrap();
        let opts = extract_options(&archive, &dest, None);

        assert_eq!(find_conflicts(&opts).unwrap(), vec![mine.clone()], "{name}");
        assert!(matches!(
            extract(&opts, ConflictPolicy::Fail),
            Err(RustyRarError::AlreadyExists(_) | RustyRarError::SevenZ(_))
        ));
        assert_eq!(fs::read(&mine).unwrap(), b"mine", "{name}");

        extract(&opts, ConflictPolicy::Skip).unwrap();
        assert_eq!(fs::read(&mine).unwrap(), b"mine", "{name}");
        assert_same_tree(&src, &dest.join("src"));

        extract(&opts, ConflictPolicy::Rename).unwrap();
        assert_eq!(fs::read(&mine).unwrap(), b"mine", "{name}");
        assert_eq!(
            fs::read(dest.join("src/run (2).sh")).unwrap(),
            fs::read(src.join("run.sh")).unwrap(),
            "{name}"
        );

        extract(&opts, ConflictPolicy::Overwrite).unwrap();
        assert_eq!(fs::read(&mine).unwrap(), fs::read(src.join("run.sh")).unwrap());
    }
}

#[test]
fn zip_entries_can_be_added_and_deleted() {
    let root = tempfile::tempdir().unwrap();
    let src = source(root.path());
    let archive = root.path().join("u.zip");
    create(&src, &archive, ArchiveFormat::Zip, Some("pw"));

    let extra = root.path().join("extra.txt");
    fs::write(&extra, b"new content").unwrap();
    let mut update = UpdateOptions {
        archive_path: archive.clone(),
        add: vec![extra.clone()],
        delete: Vec::new(),
        level: CompressionLevel::Normal,
        password: Some("pw".to_owned()),
        threads: 2,
    };
    update_archive(&update, &tracker(), &CancelToken::new()).unwrap();
    // Adding the same name again replaces the entry instead of duplicating it.
    fs::write(&extra, b"newer content").unwrap();
    update_archive(&update, &tracker(), &CancelToken::new()).unwrap();

    update.add.clear();
    update.delete = vec!["src/sub".to_owned()];
    update_archive(&update, &tracker(), &CancelToken::new()).unwrap();

    let listing = list_archive(&archive, Some("pw")).unwrap();
    let mut files: Vec<&str> = listing
        .entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.path.as_str())
        .collect();
    files.sort_unstable();
    assert_eq!(files, ["extra.txt", "src/nothing", "src/run.sh"]);
    let dest = root.path().join("out");
    extract(&extract_options(&archive, &dest, Some("pw")), ConflictPolicy::Fail).unwrap();
    assert_eq!(fs::read(dest.join("extra.txt")).unwrap(), b"newer content");

    // A request that matches nothing leaves the archive untouched.
    let before = fs::read(&archive).unwrap();
    update.delete = vec!["no-such-entry".to_owned()];
    assert!(update_archive(&update, &tracker(), &CancelToken::new()).is_err());
    assert_eq!(fs::read(&archive).unwrap(), before);
}

#[test]
fn cancelled_update_keeps_the_archive() {
    let root = tempfile::tempdir().unwrap();
    let src = source(root.path());
    let archive = root.path().join("k.zip");
    create(&src, &archive, ArchiveFormat::Zip, None);
    let before = fs::read(&archive).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let update = UpdateOptions {
        archive_path: archive.clone(),
        add: vec![src.join("run.sh")],
        delete: Vec::new(),
        level: CompressionLevel::Normal,
        password: None,
        threads: 0,
    };
    assert!(matches!(
        update_archive(&update, &tracker(), &cancel),
        Err(RustyRarError::Cancelled)
    ));
    assert_eq!(fs::read(&archive).unwrap(), before);
}
