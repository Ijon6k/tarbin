use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, TarbinError>;

#[derive(Debug, Error)]
pub enum TarbinError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("Download failed: {0}")]
    DownloadFailed(String),

    #[error("Unsupported archive format: {0}")]
    UnsupportedArchive(PathBuf),

    #[error("Corrupt or unsupported archive: {0}")]
    CorruptArchive(String),

    #[error("Empty archive: no files found to extract")]
    EmptyArchive,

    #[error("Archive safety limit exceeded: {0}")]
    ArchiveLimitExceeded(String),

    #[error("Unsafe symlink target '{target}' from '{link}'")]
    UnsafeSymlink { link: PathBuf, target: PathBuf },

    #[error("Invalid application name: {0}")]
    InvalidAppName(String),

    #[error("SHA256 checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },

    #[error("Invalid archive path (path traversal detected): {0}")]
    PathTraversal(PathBuf),

    #[error("App '{0}' is already installed (use update instead)")]
    AlreadyInstalled(String),

    #[error("App '{0}' is not installed")]
    NotInstalled(String),

    #[error("No backup available for '{0}'")]
    NoBackup(String),

    #[error("No executable binary found in archive")]
    NoExecutableFound,

    #[error("Invalid binary selection: {0}")]
    InvalidBinary(String),

    #[error("Could not determine home/data directory")]
    MissingHomeDir,
}
