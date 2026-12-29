//! What a user expects back from an archive: the same bytes, dates and names.

use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustyrar_core::*;

fn create(inputs: &[std::path::PathBuf], output: &std::path::Path, format: ArchiveFormat, password: Option<&str>) {
    let opts = CreateOptions {
        inputs: inputs.to_vec(),
        output_path: output.to_path_buf(),
        format,
        level: CompressionLevel::Normal,
        password: password.map(str::to_owned),
        threads: 2,
        rar: RarOptions::default(),
    };
    create_archive(&opts, &ProgressTracker::noop("create"), &CancelToken::new()).unwrap();
}

fn extract(archive: &std::path::Path, dest: &std::path::Path, password: Option<&str>) {
    let opts = ExtractOptions {
        archive_path: archive.to_path_buf(),
        target: ExtractTarget::Custom(dest.to_path_buf()),
        password: password.map(str::to_owned),
        selected_entries: vec![],
        overwrite: false,
    };
    extract_archive(&opts, 2, &ProgressTracker::noop("extract"), &CancelToken::new()).unwrap();
}

/// Text that made rar-rs write a damaged archive with its default dictionary.
fn words(len: usize) -> Vec<u8> {
    let list = ["alpha", "beta", "gamma", "delta", "archive", "compress", "rust", "data"];
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        out.extend_from_slice(list[(seed % 8) as usize].as_bytes());
        out.push(b' ');
    }
    out
}

#[test]
fn content_and_dates_survive_every_format() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in");
    fs::create_dir(&input).unwrap();
    // 2017-07-14, an even second, because DOS time has a 2 second step.
    let stamp = UNIX_EPOCH + Duration::from_secs(1_500_000_000);
    let files = [("Отчёт.txt", b"hello".to_vec()), ("b.txt", b"world".repeat(1000))];
    for (name, data) in &files {
        fs::write(input.join(name), data).unwrap();
        fs::File::options()
            .write(true)
            .open(input.join(name))
            .unwrap()
            .set_modified(stamp)
            .unwrap();
    }

    for (name, format, password) in [
        ("a.zip", ArchiveFormat::Zip, None),
        ("p.zip", ArchiveFormat::Zip, Some("secret")),
        ("a.7z", ArchiveFormat::SevenZ, None),
        ("a.rar", ArchiveFormat::Rar, None),
        ("a.tar", ArchiveFormat::Tar, None),
        ("a.tar.gz", ArchiveFormat::TarGz, None),
        ("a.tar.zst", ArchiveFormat::TarZst, None),
    ] {
        let archive = dir.path().join(name);
        create(std::slice::from_ref(&input), &archive, format, password);
        let out = dir.path().join(format!("out-{name}"));
        extract(&archive, &out, password);
        for (file, data) in &files {
            let path = out.join("in").join(file);
            assert_eq!(&fs::read(&path).unwrap(), data, "{name}: {file}");
            let got: SystemTime = fs::metadata(&path).unwrap().modified().unwrap();
            let diff = got
                .duration_since(stamp)
                .unwrap_or_else(|e| e.duration());
            assert!(diff <= Duration::from_secs(2), "{name}: {file} date is off by {diff:?}");
        }
    }
}

#[test]
fn large_rar_archive_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("big.txt");
    let data = words(6_000_000);
    fs::write(&input, &data).unwrap();
    let archive = dir.path().join("big.rar");
    create(std::slice::from_ref(&input), &archive, ArchiveFormat::Rar, None);
    let out = dir.path().join("out");
    extract(&archive, &out, None);
    assert!(fs::read(out.join("big.txt")).unwrap() == data);
}

#[cfg(unix)]
#[test]
fn executable_bit_survives() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("run.sh");
    fs::write(&script, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    for (name, format) in [("a.zip", ArchiveFormat::Zip), ("a.tar", ArchiveFormat::Tar)] {
        let archive = dir.path().join(name);
        create(std::slice::from_ref(&script), &archive, format, None);
        let out = dir.path().join(format!("out-{name}"));
        extract(&archive, &out, None);
        let mode = fs::metadata(out.join("run.sh")).unwrap().permissions().mode();
        assert!(mode & 0o100 != 0, "{name}: {mode:o}");
    }
}

#[test]
fn conflicts_are_reported_before_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.txt");
    fs::write(&input, "new").unwrap();
    let archive = dir.path().join("a.zip");
    create(std::slice::from_ref(&input), &archive, ArchiveFormat::Zip, None);
    let opts = |dest: &str| ExtractOptions {
        archive_path: archive.clone(),
        target: ExtractTarget::Custom(dir.path().join(dest)),
        password: None,
        selected_entries: vec![],
        overwrite: false,
    };
    assert!(existing_targets(&opts("empty")).unwrap().is_empty());
    // Extracting next to the source would replace it.
    assert_eq!(existing_targets(&opts("")).unwrap(), vec![dir.path().join("a.txt")]);
}
