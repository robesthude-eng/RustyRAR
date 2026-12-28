//! `cargo bench -p rustyrar-core`: create and extract throughput per format.

use std::path::{Path, PathBuf};

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, CreateOptions, ExtractOptions, ExtractTarget,
    ProgressTracker, RarOptions, create_archive, extract_archive,
};

const FILES: usize = 16;
const FILE_SIZE: usize = 512 * 1024;

/// Deterministic data: half text (compressible), half pseudo-random bytes.
fn corpus(dir: &Path) {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    for index in 0..FILES {
        let mut data = b"RustyRAR benchmark line of ordinary text.\n".repeat(FILE_SIZE / 84);
        while data.len() < FILE_SIZE {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            data.extend_from_slice(&seed.to_le_bytes());
        }
        std::fs::write(dir.join(format!("file{index}.bin")), &data[..FILE_SIZE]).unwrap();
    }
}

fn create(input: &Path, output: PathBuf, format: ArchiveFormat) {
    let options = CreateOptions {
        inputs: vec![input.to_path_buf()],
        output_path: output,
        format,
        level: CompressionLevel::Normal,
        password: None,
        threads: 0,
        rar: RarOptions::default(),
    };
    let tracker = ProgressTracker::noop("bench");
    create_archive(&options, &tracker, &CancelToken::new()).unwrap();
}

fn formats(c: &mut Criterion) {
    let input = tempfile::tempdir().unwrap();
    corpus(input.path());

    for format in [
        ArchiveFormat::Zip,
        ArchiveFormat::SevenZ,
        ArchiveFormat::Rar,
        ArchiveFormat::TarGz,
        ArchiveFormat::TarZst,
    ] {
        let mut group = c.benchmark_group(format.label());
        group.sample_size(10);
        group.throughput(Throughput::Bytes((FILES * FILE_SIZE) as u64));

        group.bench_function("create", |b| {
            b.iter_batched(
                || tempfile::tempdir().unwrap(),
                |out| {
                    let path = out.path().join(format!("a.{}", format.extension()));
                    create(input.path(), path, format);
                    out
                },
                BatchSize::PerIteration,
            )
        });

        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join(format!("a.{}", format.extension()));
        create(input.path(), archive.clone(), format);
        group.bench_function("extract", |b| {
            b.iter_batched(
                || tempfile::tempdir().unwrap(),
                |out| {
                    let options = ExtractOptions {
                        archive_path: archive.clone(),
                        target: ExtractTarget::Custom(out.path().to_path_buf()),
                        password: None,
                        selected_entries: Vec::new(),
                        overwrite: true,
                    };
                    let tracker = ProgressTracker::noop("bench");
                    extract_archive(&options, 0, &tracker, &CancelToken::new()).unwrap();
                    out
                },
                BatchSize::PerIteration,
            )
        });
        group.finish();
    }
}

criterion_group!(benches, formats);
criterion_main!(benches);
