use clap::{Parser, Subcommand, ValueEnum};
use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, ConflictPolicy, CreateOptions, ExtractOptions,
    ExtractTarget, ProgressTracker, RarOptions, RustyRarError, UpdateOptions, create_archive,
    detect_by_extension, extract_archive_with, list_archive, preview_entry, repair_rar,
    test_archive, update_archive,
};
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "rustyrar",
    author,
    version,
    about = "RustyRAR — fast, memory-safe, multi-threaded archive utility",
    after_help = "Source: https://github.com/robesthude-eng/RustyRAR"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Copy, Clone, ValueEnum)]
enum CliFormat {
    Zip,
    #[value(name = "7z")]
    SevenZ,
    Tar,
    #[value(name = "tar-gz", alias = "tgz")]
    TarGz,
    #[value(name = "tar-zst", alias = "tzst")]
    TarZst,
    Gz,
    Zst,
    Rar,
}

impl From<CliFormat> for ArchiveFormat {
    fn from(value: CliFormat) -> Self {
        match value {
            CliFormat::Zip => ArchiveFormat::Zip,
            CliFormat::SevenZ => ArchiveFormat::SevenZ,
            CliFormat::Rar => ArchiveFormat::Rar,
            CliFormat::Tar => ArchiveFormat::Tar,
            CliFormat::TarGz => ArchiveFormat::TarGz,
            CliFormat::TarZst => ArchiveFormat::TarZst,
            CliFormat::Gz => ArchiveFormat::Gz,
            CliFormat::Zst => ArchiveFormat::Zst,
        }
    }
}

#[derive(Copy, Clone, ValueEnum)]
enum CliLevel {
    Store,
    Fast,
    Normal,
    Maximum,
}

impl From<CliLevel> for CompressionLevel {
    fn from(value: CliLevel) -> Self {
        match value {
            CliLevel::Store => CompressionLevel::Store,
            CliLevel::Fast => CompressionLevel::Fast,
            CliLevel::Normal => CompressionLevel::Normal,
            CliLevel::Maximum => CompressionLevel::Maximum,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// List archive entries without extracting
    List {
        archive: PathBuf,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Create a new archive (.zip, .7z, .rar, .tar, .tar.gz, .tar.zst, .gz, .zst)
    Create {
        output: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[arg(short, long, value_enum)]
        format: Option<CliFormat>,
        #[arg(short, long, value_enum, default_value_t = CliLevel::Normal)]
        level: CliLevel,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(short = 'j', long, default_value_t = 0)]
        threads: usize,
        /// RAR only: compression level 0 (store) to 5 (best); overrides --level
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=5))]
        rar_level: Option<u8>,
        /// RAR only: share one compression chain across all files
        #[arg(long)]
        solid: bool,
        /// RAR only: also encrypt file names and headers (needs --password)
        #[arg(long)]
        encrypt_headers: bool,
        /// RAR only: recovery record size in percent of the archive (0-100)
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u8).range(0..=100))]
        recovery: u8,
        /// RAR only: split into volumes of this size, e.g. 700M, 4G, or plain bytes
        #[arg(long, value_parser = parse_size)]
        volume_size: Option<u64>,
    },
    /// Repair a damaged RAR archive using its recovery record
    Repair {
        archive: PathBuf,
        /// Where to write the repaired archive
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long)]
        password: Option<String>,
    },
    /// Extract an archive (.zip, .rar, .7z, .tar, .tar.gz, .gz, .zst)
    Extract {
        archive: PathBuf,
        /// Extract directly beside the archive
        #[arg(long, conflicts_with_all = ["to_folder", "output"])]
        here: bool,
        /// Extract into a subfolder named after the archive
        #[arg(long, conflicts_with_all = ["here", "output"])]
        to_folder: bool,
        /// Extract into a custom directory
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Optional specific archive entries to extract
        #[arg(long = "entry")]
        entries: Vec<String>,
        #[arg(short, long)]
        password: Option<String>,
        /// Replace existing files
        #[arg(long, conflicts_with_all = ["skip_existing", "rename"])]
        overwrite: bool,
        /// Keep existing files and extract the rest
        #[arg(long, conflicts_with = "rename")]
        skip_existing: bool,
        /// Keep both: write new files as "name (2).ext"
        #[arg(long)]
        rename: bool,
        #[arg(short = 'j', long, default_value_t = 0)]
        threads: usize,
    },
    /// Add files to an existing ZIP archive (same names are replaced)
    Add {
        archive: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[arg(short, long, value_enum, default_value_t = CliLevel::Normal)]
        level: CliLevel,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(short = 'j', long, default_value_t = 0)]
        threads: usize,
    },
    /// Delete entries or folders from a ZIP archive
    Delete {
        archive: PathBuf,
        #[arg(required = true)]
        entries: Vec<String>,
    },
    /// Verify archive integrity and checksums
    Test {
        archive: PathBuf,
        #[arg(short, long)]
        password: Option<String>,
    },
    /// Preview a text, code, or image entry inside an archive
    Preview {
        archive: PathBuf,
        entry: String,
        #[arg(short, long)]
        password: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

/// Exit codes, so scripts can tell the failure kinds apart.
mod exit {
    pub const OK: u8 = 0;
    /// Any other error (I/O, format, internal).
    pub const FAILURE: u8 = 1;
    /// Bad input: missing file, invalid option, unsafe entry name.
    pub const USAGE: u8 = 2;
    /// The archive is encrypted and the password is missing or wrong.
    pub const PASSWORD: u8 = 3;
    /// The operation was cancelled.
    pub const CANCELLED: u8 = 4;
    /// The archive is damaged and could not be fully repaired.
    pub const DAMAGED: u8 = 5;
    /// Format or feature not supported by this build.
    pub const UNSUPPORTED: u8 = 6;
}

/// Marks a repair that could not fully recover the archive (exit code 5).
#[derive(Debug)]
struct DamagedArchive(String);

impl std::fmt::Display for DamagedArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DamagedArchive {}

fn exit_code_for(err: &(dyn std::error::Error + 'static)) -> u8 {
    if err.downcast_ref::<DamagedArchive>().is_some() {
        return exit::DAMAGED;
    }
    match err.downcast_ref::<RustyRarError>() {
        Some(RustyRarError::PasswordRequired | RustyRarError::InvalidPassword) => exit::PASSWORD,
        Some(RustyRarError::Cancelled) => exit::CANCELLED,
        Some(RustyRarError::InvalidInput(_) | RustyRarError::UnsafePath { .. }) => exit::USAGE,
        Some(RustyRarError::UnsupportedFormat(_)) => exit::UNSUPPORTED,
        _ => exit::FAILURE,
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cancel = CancelToken::new();
    // Ctrl+C stops the operation cleanly: temporary files are removed and old files kept.
    let on_signal = cancel.clone();
    if let Err(err) = ctrlc::set_handler(move || on_signal.cancel()) {
        eprintln!("warning: Ctrl+C will not clean up temporary files: {err}");
    }

    match run(cli, &cancel) {
        Ok(()) => ExitCode::from(exit::OK),
        Err(err) => {
            eprintln!("\nrustyrar error: {err}");
            ExitCode::from(exit_code_for(err.as_ref()))
        }
    }
}

/// Parses sizes such as `700M`, `4g`, `512k`, or plain bytes. Powers of 1024.
fn parse_size(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    let (digits, mult) = match trimmed.chars().last().map(|c| c.to_ascii_lowercase()) {
        Some('k') => (&trimmed[..trimmed.len() - 1], 1024u64),
        Some('m') => (&trimmed[..trimmed.len() - 1], 1024 * 1024),
        Some('g') => (&trimmed[..trimmed.len() - 1], 1024 * 1024 * 1024),
        _ => (trimmed, 1),
    };
    let value: u64 = digits
        .parse()
        .map_err(|_| format!("invalid size '{raw}': use bytes or a K/M/G suffix"))?;
    value
        .checked_mul(mult)
        .filter(|v| *v > 0)
        .ok_or_else(|| format!("invalid size '{raw}': must be greater than zero"))
}

fn run(cli: Cli, cancel: &CancelToken) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Commands::List {
            archive,
            password,
            json,
        } => {
            let listing = list_archive(&archive, password_or_env(password).as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&listing)?);
            } else {
                println!(
                    "{} ({}) — {} files, {} folders, {} uncompressed",
                    listing.archive_path.display(),
                    listing.format_label,
                    listing.entry_count,
                    listing.folder_count,
                    human_bytes(listing.total_uncompressed)
                );
                println!("{:<12} {:<12} {:<8} {:<5} Path", "Size", "Packed", "Ratio", "Enc");
                for e in listing.entries {
                    let size = if e.is_dir {
                        "<DIR>".to_owned()
                    } else {
                        human_bytes(e.size)
                    };
                    let packed = e
                        .compressed_size
                        .map(human_bytes)
                        .unwrap_or_else(|| "-".to_owned());
                    let ratio = e
                        .ratio
                        .map(|r| format!("{r:.1}%"))
                        .unwrap_or_else(|| "-".to_owned());
                    let enc = if e.encrypted { "AES" } else { "-" };
                    println!("{size:<12} {packed:<12} {ratio:<8} {enc:<5} {}", e.path);
                }
            }
        }
        Commands::Create {
            output,
            inputs,
            format,
            level,
            password,
            threads,
            rar_level,
            solid,
            encrypt_headers,
            recovery,
            volume_size,
        } => {
            let resolved_fmt = match format {
                Some(f) => f.into(),
                None => detect_by_extension(&output)?,
            };
            let rar_only_flags = rar_level.is_some()
                || solid
                || encrypt_headers
                || recovery > 0
                || volume_size.is_some();
            if rar_only_flags && resolved_fmt != ArchiveFormat::Rar {
                return Err(Box::new(RustyRarError::InvalidInput(
                    "--rar-level, --solid, --encrypt-headers, --recovery and --volume-size need a RAR archive (-f rar or a .rar name)".to_owned(),
                )));
            }
            let tracker = make_cli_tracker("create");
            let opts = CreateOptions {
                inputs,
                output_path: output,
                format: resolved_fmt,
                level: level.into(),
                password: password_or_env(password),
                threads,
                rar: RarOptions {
                    level: rar_level,
                    solid,
                    encrypt_headers,
                    recovery_percent: recovery,
                    volume_size,
                },
            };
            let summary = create_archive(&opts, &tracker, cancel)?;
            eprintln!();
            println!(
                "Created {} ({}) — {} files ({}) in {} ms ({:.2} MB/s)",
                summary.output_path.display(),
                summary.format.label(),
                summary.files_processed,
                human_bytes(summary.bytes_processed),
                summary.elapsed_ms,
                summary.average_speed_mb_s
            );
        }
        Commands::Repair {
            archive,
            output,
            password,
        } => {
            let summary = repair_rar(&archive, &output, password_or_env(password).as_deref())?;
            if summary.intact {
                println!(
                    "{} is intact, nothing to repair; copied to {}",
                    archive.display(),
                    summary.output_path.display()
                );
            } else if summary.repaired {
                println!(
                    "Repaired {} -> {}",
                    archive.display(),
                    summary.output_path.display()
                );
            } else {
                return Err(Box::new(DamagedArchive(
                    "archive is damaged beyond the recovery record".to_owned(),
                )));
            }
        }
        Commands::Extract {
            archive,
            here,
            to_folder: _,
            output,
            entries,
            password,
            overwrite,
            skip_existing,
            rename,
            threads,
        } => {
            let policy = if overwrite {
                ConflictPolicy::Overwrite
            } else if skip_existing {
                ConflictPolicy::Skip
            } else if rename {
                ConflictPolicy::Rename
            } else {
                ConflictPolicy::Fail
            };
            let target = if let Some(dir) = output {
                ExtractTarget::Custom(dir)
            } else if here {
                ExtractTarget::Here
            } else {
                // `--to-folder` is the default, so it needs no branch of its own.
                ExtractTarget::ToFolder
            };
            let tracker = make_cli_tracker("extract");
            let opts = ExtractOptions {
                archive_path: archive,
                target,
                password: password_or_env(password),
                selected_entries: entries,
                overwrite,
            };
            let summary = extract_archive_with(&opts, policy, threads, &tracker, cancel)?;
            eprintln!();
            println!(
                "Extracted to {} ({}) — {} files ({}) in {} ms ({:.2} MB/s)",
                summary.output_path.display(),
                summary.format.label(),
                summary.files_processed,
                human_bytes(summary.bytes_processed),
                summary.elapsed_ms,
                summary.average_speed_mb_s
            );
        }
        Commands::Add {
            archive,
            inputs,
            level,
            password,
            threads,
        } => {
            let opts = UpdateOptions {
                archive_path: archive,
                add: inputs,
                delete: Vec::new(),
                level: level.into(),
                password: password_or_env(password),
                threads,
            };
            let summary = update_archive(&opts, &make_cli_tracker("add"), cancel)?;
            eprintln!();
            println!(
                "Updated {} — added {} files ({})",
                summary.output_path.display(),
                summary.files_processed,
                human_bytes(summary.bytes_processed)
            );
        }
        Commands::Delete { archive, entries } => {
            let opts = UpdateOptions {
                archive_path: archive,
                add: Vec::new(),
                delete: entries,
                level: CompressionLevel::Normal,
                password: None,
                threads: 0,
            };
            let summary = update_archive(&opts, &make_cli_tracker("delete"), cancel)?;
            println!("Updated {}", summary.output_path.display());
        }
        Commands::Test { archive, password } => {
            let password = password_or_env(password);
            let tracker = make_cli_tracker("test");
            let summary = test_archive(&archive, password.as_deref(), &tracker, cancel)?;
            eprintln!();
            println!(
                "Verified {} ({}) — {} files ({}) OK in {} ms",
                summary.archive_path.display(),
                summary.format.label(),
                summary.files_tested,
                human_bytes(summary.bytes_verified),
                summary.elapsed_ms
            );
        }
        Commands::Preview {
            archive,
            entry,
            password,
            json,
        } => {
            let content = preview_entry(&archive, &entry, password_or_env(password).as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&content)?);
            } else {
                match content {
                    rustyrar_core::PreviewContent::Text { text, language, .. } => {
                        println!("--- [{language}] {entry} ---\n{text}");
                    }
                    rustyrar_core::PreviewContent::Image { mime, size, .. } => {
                        println!("Image ({mime}, {})", human_bytes(size));
                    }
                    rustyrar_core::PreviewContent::Binary {
                        size,
                        hex_head,
                        message,
                    } => {
                        println!("{message} ({})\n{hex_head}", human_bytes(size));
                    }
                }
            }
        }
    };
    Ok(())
}

/// `-p` is visible to other users in the process list, so the environment works too.
fn password_or_env(flag: Option<String>) -> Option<String> {
    flag.or_else(|| std::env::var("RUSTYRAR_PASSWORD").ok().filter(|p| !p.is_empty()))
}

fn make_cli_tracker(op: &str) -> ProgressTracker {
    let terminal = io::stderr().is_terminal();
    ProgressTracker::new(op, 0, 0, move |ev| {
        // A progress line would only clutter logs and pipes.
        if !terminal {
            return;
        }
        eprint!(
            "\r\x1b[2K[{:.1}%] {}/{} files · {:.2} MB/s · {}",
            ev.percent, ev.files_done, ev.files_total, ev.speed_mb_s, ev.current_file
        );
        let _ = io::stderr().flush();
    })
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{val:.1} {}", UNITS[idx])
    }
}
