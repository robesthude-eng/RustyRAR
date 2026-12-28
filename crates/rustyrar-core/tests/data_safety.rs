//! A damaged archive, a failed creation or a cancel must never cost the user a file.

use std::fs;
use std::path::{Path, PathBuf};

use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, CreateOptions, ExtractOptions, ExtractTarget,
    ProgressTracker, RustyRarError, check_delete_is_safe, create_archive, delete_sources,
    extract_archive, test_archive,
};
use tempfile::TempDir;

const OLD: &[u8] = b"the user's own file";

/// Data that does not compress to almost nothing, so damage hits the payload.
fn payload() -> Vec<u8> {
    let mut x = 0x2545_f491_u32;
    (0..1_200_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            b'a' + (x % 16) as u8
        })
        .collect()
}

fn options(inputs: Vec<PathBuf>, output: &Path, format: ArchiveFormat) -> CreateOptions {
    CreateOptions {
        inputs,
        output_path: output.to_path_buf(),
        format,
        level: CompressionLevel::Normal,
        password: None,
        threads: 0,
        rar: Default::default(),
    }
}

fn create(opts: &CreateOptions, cancel: &CancelToken) -> Result<(), RustyRarError> {
    create_archive(opts, &ProgressTracker::noop("create"), cancel).map(|_| ())
}

fn extract(archive: &Path, dest: &Path) -> Result<(), RustyRarError> {
    extract_archive(
        &ExtractOptions {
            archive_path: archive.to_path_buf(),
            target: ExtractTarget::Custom(dest.to_path_buf()),
            password: None,
            selected_entries: vec![],
            overwrite: true,
        },
        0,
        &ProgressTracker::noop("extract"),
        &CancelToken::new(),
    )
    .map(|_| ())
}

fn verify(archive: &Path) -> Result<(), RustyRarError> {
    test_archive(
        archive,
        None,
        &ProgressTracker::noop("test"),
        &CancelToken::new(),
    )
    .map(|_| ())
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Builds an archive of `data.bin`, damages it, and checks that extraction over an existing
/// file fails and leaves that file (and no temporary file) behind.
fn damaged_archive_keeps_the_old_file(format: ArchiveFormat, file_name: &str, truncate: bool) {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("data.bin");
    fs::write(&source, payload()).unwrap();
    let archive = tmp.path().join(file_name);
    create(&options(vec![source], &archive, format), &CancelToken::new()).unwrap();

    let mut bytes = fs::read(&archive).unwrap();
    let middle = bytes.len() / 2;
    if truncate {
        bytes.truncate(middle);
    } else {
        for b in &mut bytes[middle..middle + 16] {
            *b ^= 0x55;
        }
    }
    fs::write(&archive, bytes).unwrap();

    let dest = tmp.path().join("out");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("data.bin"), OLD).unwrap();

    assert!(extract(&archive, &dest).is_err(), "{file_name}: extraction");
    assert!(verify(&archive).is_err(), "{file_name}: test");
    assert_eq!(fs::read(dest.join("data.bin")).unwrap(), OLD, "{file_name}");
    assert_eq!(names(&dest), ["data.bin"], "{file_name}");
}

#[test]
fn damaged_archives_do_not_destroy_existing_files() {
    for (format, name) in [
        (ArchiveFormat::Zip, "a.zip"),
        (ArchiveFormat::SevenZ, "a.7z"),
        (ArchiveFormat::Rar, "a.rar"),
        (ArchiveFormat::TarGz, "a.tar.gz"),
        (ArchiveFormat::TarZst, "a.tar.zst"),
        (ArchiveFormat::Gz, "data.bin.gz"),
        (ArchiveFormat::Zst, "data.bin.zst"),
    ] {
        damaged_archive_keeps_the_old_file(format, name, false);
    }
    for (format, name) in [
        (ArchiveFormat::Tar, "a.tar"),
        (ArchiveFormat::TarGz, "a.tar.gz"),
        (ArchiveFormat::SevenZ, "a.7z"),
    ] {
        damaged_archive_keeps_the_old_file(format, name, true);
    }
}

#[test]
fn gzip_trailer_is_checked() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("data.bin");
    fs::write(&source, payload()).unwrap();
    let archive = tmp.path().join("a.tar.gz");
    create(
        &options(vec![source], &archive, ArchiveFormat::TarGz),
        &CancelToken::new(),
    )
    .unwrap();
    // Only the stored CRC is wrong; every tar block reads fine.
    let mut bytes = fs::read(&archive).unwrap();
    let crc_at = bytes.len() - 8;
    bytes[crc_at] ^= 0xff;
    fs::write(&archive, bytes).unwrap();

    let dest = tmp.path().join("out");
    assert!(verify(&archive).is_err());
    assert!(extract(&archive, &dest).is_err());
    assert!(names(&dest).is_empty());
}

#[test]
fn cancel_keeps_the_old_archive() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("data.bin");
    fs::write(&source, payload()).unwrap();
    for (format, name) in [
        (ArchiveFormat::Zip, "old.zip"),
        (ArchiveFormat::SevenZ, "old.7z"),
        (ArchiveFormat::Rar, "old.rar"),
        (ArchiveFormat::TarGz, "old.tar.gz"),
        (ArchiveFormat::Zst, "old.zst"),
    ] {
        let dir = tmp.path().join(format!("{name}-dir"));
        fs::create_dir(&dir).unwrap();
        let output = dir.join(name);
        fs::write(&output, OLD).unwrap();

        let cancel = CancelToken::new();
        let trigger = cancel.clone();
        // Cancel once the writer has started to report progress.
        let tracker = ProgressTracker::new("create", 0, 0, move |_| trigger.cancel());
        let result = create_archive(
            &options(vec![source.clone()], &output, format),
            &tracker,
            &cancel,
        );
        assert!(result.is_err(), "{name}");
        assert_eq!(fs::read(&output).unwrap(), OLD, "{name}");
        assert_eq!(names(&dir), [name]);
    }
}

#[test]
fn output_equal_to_input_is_refused() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("file.txt");
    fs::write(&file, OLD).unwrap();
    for format in [ArchiveFormat::Zip, ArchiveFormat::Gz] {
        let result = create(
            &options(vec![file.clone()], &file, format),
            &CancelToken::new(),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&file).unwrap(), OLD);
    }
}

#[test]
fn equal_names_from_different_folders_are_not_dropped() {
    let tmp = TempDir::new().unwrap();
    let inputs: Vec<PathBuf> = ["a", "b"]
        .iter()
        .map(|dir| {
            fs::create_dir(tmp.path().join(dir)).unwrap();
            let file = tmp.path().join(dir).join("same.txt");
            fs::write(&file, dir).unwrap();
            file
        })
        .collect();
    let output = tmp.path().join("x.zip");
    assert!(
        create(
            &options(inputs, &output, ArchiveFormat::Zip),
            &CancelToken::new()
        )
        .is_err()
    );
    assert!(!output.exists());
}

#[test]
fn compress_and_delete_removes_only_what_is_stored() {
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("folder");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("sub/a.txt"), OLD).unwrap();
    let inputs = vec![folder.clone()];
    let cancel = CancelToken::new();

    // An archive inside the folder would be deleted with it.
    assert!(check_delete_is_safe(&inputs, &folder.join("inside.zip")).is_err());

    let archive = tmp.path().join("folder.zip");
    create(&options(inputs.clone(), &archive, ArchiveFormat::Zip), &cancel).unwrap();

    // A file that is not in the archive stops the deletion.
    fs::write(folder.join("late.txt"), OLD).unwrap();
    assert!(delete_sources(&inputs, &archive, None, &cancel).is_err());
    assert!(folder.join("sub/a.txt").exists());
    fs::remove_file(folder.join("late.txt")).unwrap();

    delete_sources(&inputs, &archive, None, &cancel).unwrap();
    assert!(!folder.exists());
    assert!(archive.exists());
}

#[cfg(unix)]
#[test]
fn compress_and_delete_keeps_links() {
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("folder");
    fs::create_dir(&folder).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", folder.join("link")).unwrap();
    assert!(check_delete_is_safe(&[folder], &tmp.path().join("a.zip")).is_err());
}

#[cfg(windows)]
#[test]
fn extracted_files_keep_the_mark_of_the_web() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("data.bin");
    fs::write(&source, OLD).unwrap();
    let mark: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    for (format, name) in [
        (ArchiveFormat::Zip, "a.zip"),
        (ArchiveFormat::SevenZ, "a.7z"),
        (ArchiveFormat::Rar, "a.rar"),
        (ArchiveFormat::TarGz, "a.tar.gz"),
    ] {
        let archive = tmp.path().join(name);
        create(
            &options(vec![source.clone()], &archive, format),
            &CancelToken::new(),
        )
        .unwrap();
        fs::write(format!("{}:Zone.Identifier", archive.display()), mark).unwrap();
        let dest = tmp.path().join(format!("{name}-out"));
        extract(&archive, &dest).unwrap();
        let stream = format!("{}:Zone.Identifier", dest.join("data.bin").display());
        assert_eq!(fs::read(stream).unwrap(), mark, "{name}");
    }
}
