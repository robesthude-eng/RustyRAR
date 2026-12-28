//! RAR creation: `rar-rs` writer, read back through the UnRAR-based reader in this crate.
//! Covers options (level, solid, password, header encryption, volumes, recovery), cancel,
//! invalid input, and repair. ZIP/7Z regressions live in `archive_roundtrip.rs`.

use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, CreateOptions, ExtractOptions, ExtractTarget,
    ProgressTracker, RarOptions, RustyRarError, create_archive, extract_archive, list_archive,
    repair_rar, test_archive,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Deterministic pseudo-random bytes, so the payload does not compress away.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x & 0xff) as u8
        })
        .collect()
}

/// Builds a small tree: nested text, a binary blob, and an empty folder.
fn seed_tree(root: &Path) -> PathBuf {
    let project = root.join("project");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::create_dir_all(project.join("empty")).unwrap();
    fs::write(
        project.join("src/main.rs"),
        "fn main() { println!(\"hi\"); }\n",
    )
    .unwrap();
    fs::write(
        project.join("notes.txt"),
        "RustyRAR RAR creation test\n".repeat(400),
    )
    .unwrap();
    fs::write(project.join("blob.bin"), noise(300_000, 42)).unwrap();
    project
}

fn rar_options(rar: RarOptions) -> CreateOptions {
    CreateOptions {
        inputs: Vec::new(),
        output_path: PathBuf::new(),
        format: ArchiveFormat::Rar,
        level: CompressionLevel::Normal,
        password: None,
        threads: 0,
        rar,
    }
}

fn create(
    inputs: Vec<PathBuf>,
    output: &Path,
    rar: RarOptions,
    password: Option<&str>,
) -> Result<rustyrar_core::OperationSummary, RustyRarError> {
    let mut opts = rar_options(rar);
    opts.inputs = inputs;
    opts.output_path = output.to_path_buf();
    opts.password = password.map(str::to_owned);
    let tracker = ProgressTracker::noop("create");
    create_archive(&opts, &tracker, &CancelToken::new())
}

fn extract_to(archive: &Path, dest: &Path, password: Option<&str>) -> Result<(), RustyRarError> {
    let opts = ExtractOptions {
        archive_path: archive.to_path_buf(),
        target: ExtractTarget::Custom(dest.to_path_buf()),
        password: password.map(str::to_owned),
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

/// Asserts that everything under `expected_root/project` exists in `actual_root/project`
/// with the same bytes.
fn assert_same_tree(expected_root: &Path, actual_root: &Path) {
    let expected = expected_root.join("project");
    let actual = actual_root.join("project");
    for name in ["src/main.rs", "notes.txt", "blob.bin"] {
        let a = fs::read(actual.join(name)).unwrap_or_else(|e| panic!("missing {name}: {e}"));
        let e = fs::read(expected.join(name)).unwrap();
        assert_eq!(a, e, "content differs: {name}");
    }
    assert!(
        actual.join("empty").is_dir(),
        "empty folder was not restored"
    );
}

#[test]
fn rar_roundtrip_through_unrar_reader() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let archive = tmp.path().join("out/bundle.rar");

    let summary = create(vec![project], &archive, RarOptions::default(), None).unwrap();
    assert_eq!(summary.format, ArchiveFormat::Rar);
    assert!(archive.exists());

    let listing = list_archive(&archive, None).unwrap();
    assert!(
        listing
            .entries
            .iter()
            .any(|e| e.path == "project/src/main.rs")
    );

    let dest = tmp.path().join("restored");
    extract_to(&archive, &dest, None).unwrap();
    assert_same_tree(tmp.path(), &dest);

    let test = test_archive(
        &archive,
        None,
        &ProgressTracker::noop("test"),
        &CancelToken::new(),
    );
    assert!(test.is_ok());
}

#[test]
fn every_compression_level_and_solid_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());

    for level in 0..=5u8 {
        for solid in [false, true] {
            let archive = tmp.path().join(format!("l{level}-s{solid}.rar"));
            let rar = RarOptions {
                level: Some(level),
                solid,
                ..RarOptions::default()
            };
            create(vec![project.clone()], &archive, rar, None)
                .unwrap_or_else(|e| panic!("level {level} solid {solid}: {e}"));
            let dest = tmp.path().join(format!("r{level}-s{solid}"));
            extract_to(&archive, &dest, None)
                .unwrap_or_else(|e| panic!("extract level {level} solid {solid}: {e}"));
            assert_same_tree(tmp.path(), &dest);
        }
    }
}

#[test]
fn level_six_is_rejected_before_writing() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let archive = tmp.path().join("bad.rar");
    let rar = RarOptions {
        level: Some(6),
        ..RarOptions::default()
    };
    let res = create(vec![project], &archive, rar, None);
    assert!(
        matches!(res, Err(RustyRarError::InvalidInput(_))),
        "{res:?}"
    );
    assert!(
        !archive.exists(),
        "no file must be written for invalid options"
    );
}

#[test]
fn password_protects_content() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let archive = tmp.path().join("secret.rar");
    create(
        vec![project],
        &archive,
        RarOptions::default(),
        Some("correct horse"),
    )
    .unwrap();

    // Content is encrypted, but names are visible without a password (headers not encrypted).
    let no_pw = extract_to(&archive, &tmp.path().join("no-pw"), None);
    assert!(
        matches!(no_pw, Err(RustyRarError::PasswordRequired)),
        "{no_pw:?}"
    );

    let wrong = extract_to(&archive, &tmp.path().join("wrong"), Some("nope"));
    assert!(
        matches!(
            wrong,
            Err(RustyRarError::InvalidPassword | RustyRarError::Rar(_))
        ),
        "{wrong:?}"
    );

    let dest = tmp.path().join("ok");
    extract_to(&archive, &dest, Some("correct horse")).unwrap();
    assert_same_tree(tmp.path(), &dest);
}

#[test]
fn header_encryption_hides_names_without_password() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let archive = tmp.path().join("hidden.rar");
    let rar = RarOptions {
        encrypt_headers: true,
        ..RarOptions::default()
    };
    create(vec![project], &archive, rar, Some("pw-123")).unwrap();

    let listing = list_archive(&archive, None);
    assert!(
        matches!(
            listing,
            Err(RustyRarError::PasswordRequired | RustyRarError::Rar(_))
        ),
        "listing without password must fail: {listing:?}"
    );

    let listed = list_archive(&archive, Some("pw-123")).unwrap();
    assert!(listed.entries.iter().any(|e| e.path == "project/notes.txt"));
}

#[test]
fn header_encryption_without_password_is_rejected() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let archive = tmp.path().join("nope.rar");
    let rar = RarOptions {
        encrypt_headers: true,
        ..RarOptions::default()
    };
    let res = create(vec![project], &archive, rar, None);
    assert!(
        matches!(res, Err(RustyRarError::InvalidInput(_))),
        "{res:?}"
    );
}

#[test]
fn multi_volume_archive_extracts_from_first_volume() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let archive = tmp.path().join("vol.rar");
    let rar = RarOptions {
        volume_size: Some(128 * 1024),
        level: Some(0),
        ..RarOptions::default()
    };
    let summary = create(vec![project], &archive, rar, None).unwrap();

    let volumes: Vec<PathBuf> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("vol") && n.ends_with(".rar"))
        })
        .collect();
    assert!(
        volumes.len() >= 3,
        "expected several volumes, got {volumes:?}"
    );
    assert!(summary.output_path.exists());

    let dest = tmp.path().join("from-volumes");
    extract_to(&summary.output_path, &dest, None).unwrap();
    assert_same_tree(tmp.path(), &dest);
}

#[test]
fn recovery_record_repairs_a_damaged_archive() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let archive = tmp.path().join("protected.rar");
    let rar = RarOptions {
        level: Some(0),
        recovery_percent: 10,
        ..RarOptions::default()
    };
    create(vec![project], &archive, rar, None).unwrap();

    // Damage one byte in the middle of the stored data.
    let mut bytes = fs::read(&archive).unwrap();
    let at = bytes.len() / 2;
    bytes[at] ^= 0xFF;
    let damaged = tmp.path().join("damaged.rar");
    fs::write(&damaged, &bytes).unwrap();

    let repaired = tmp.path().join("repaired.rar");
    let summary = repair_rar(&damaged, &repaired, None).unwrap();
    assert!(summary.repaired, "{summary:?}");
    assert!(!summary.intact);

    let dest = tmp.path().join("after-repair");
    extract_to(&repaired, &dest, None).unwrap();
    assert_same_tree(tmp.path(), &dest);
}

#[test]
fn recovery_percent_above_100_is_rejected() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let rar = RarOptions {
        recovery_percent: 101,
        ..RarOptions::default()
    };
    let res = create(vec![project], &tmp.path().join("x.rar"), rar, None);
    assert!(
        matches!(res, Err(RustyRarError::InvalidInput(_))),
        "{res:?}"
    );
}

#[test]
fn cancelled_before_start_is_reported_as_cancelled() {
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    let mut opts = rar_options(RarOptions::default());
    opts.inputs = vec![project];
    opts.output_path = tmp.path().join("cancelled.rar");
    let cancel = CancelToken::new();
    cancel.cancel();
    let res = create_archive(&opts, &ProgressTracker::noop("create"), &cancel);
    assert!(matches!(res, Err(RustyRarError::Cancelled)), "{res:?}");
}

/// Sum of every regular file under `root`, the number the progress total must equal.
fn total_file_bytes(root: &Path) -> u64 {
    walkdir_files(root)
        .iter()
        .map(|p| fs::metadata(p).unwrap().len())
        .sum()
}

fn walkdir_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(root).unwrap().flatten() {
        let p = entry.path();
        if p.is_dir() {
            out.extend(walkdir_files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// Regression for the "6 B" report: a tiny file next to a large one. The bytes shown must
/// be the sum of all files, both in the final progress event and in the returned summary.
#[test]
fn progress_total_equals_sum_of_file_sizes() {
    use std::sync::{Arc, Mutex};
    let tmp = TempDir::new().unwrap();
    let project = seed_tree(tmp.path());
    fs::write(project.join("a.txt"), b"hello\n").unwrap(); // 6 bytes, sorts before the blob
    let expected = total_file_bytes(&project);
    assert!(expected > 300_000, "fixture should be large");

    let last = Arc::new(Mutex::new(0u64));
    let sink = Arc::clone(&last);
    let tracker = ProgressTracker::new("create", 0, 0, move |ev| {
        *sink.lock().unwrap() = ev.bytes_done;
    });
    let mut opts = rar_options(RarOptions::default());
    opts.inputs = vec![project];
    opts.output_path = tmp.path().join("progress.rar");
    let summary = create_archive(&opts, &tracker, &CancelToken::new()).unwrap();

    assert_eq!(
        summary.bytes_processed, expected,
        "summary bytes differ from input total"
    );
    assert_eq!(
        *last.lock().unwrap(),
        expected,
        "final progress event differs from input total"
    );
}
