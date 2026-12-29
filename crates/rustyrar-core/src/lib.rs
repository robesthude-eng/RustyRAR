mod cleanup;
pub mod detect;
pub mod formats;
pub mod model;
pub mod ops;
pub mod preview;
pub mod progress;
mod safety;
pub mod security;

use thiserror::Error;

pub use cleanup::{check_delete_is_safe, delete_sources};
pub use detect::{archive_folder_stem, detect_by_extension, detect_format};
pub use model::{
    ArchiveEntry, ArchiveFormat, ArchiveListing, CompressionLevel, CreateOptions, ExtractOptions,
    ExtractTarget, OperationSummary, PreviewContent, RarOptions, RepairSummary, TestSummary,
    UpdateOptions,
};
pub use ops::{
    create_archive, extract_archive, extract_archive_with, find_conflicts, list_archive,
    preview_entry, repair_rar, update_archive,
    resolve_extract_destination, test_archive,
};
pub use progress::{CancelToken, ProgressEvent, ProgressTracker};
pub use safety::ConflictPolicy;
pub use security::{normalize_archive_entry_path, sanitize_extract_path};

#[derive(Debug, Error)]
pub enum RustyRarError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("7z archive error: {0}")]
    SevenZ(String),

    #[error("RAR archive error: {0}")]
    Rar(String),

    #[error("unsupported archive format: {0}")]
    UnsupportedFormat(String),

    #[error("unsafe path blocked (Zip-Slip protection) for entry '{entry}': {reason}")]
    UnsafePath { entry: String, reason: String },

    #[error("password required to open or extract this archive")]
    PasswordRequired,

    #[error("incorrect password for encrypted archive")]
    InvalidPassword,

    #[error("entry not found inside archive: {0}")]
    EntryNotFound(String),

    #[error("destination file already exists: {0}")]
    AlreadyExists(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("operation cancelled by user")]
    Cancelled,

    #[error("{0}")]
    Other(String),
}
