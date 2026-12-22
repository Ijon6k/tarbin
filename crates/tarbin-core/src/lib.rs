pub mod archive;
pub mod desktop;
pub mod detector;
pub mod error;
pub mod manager;
pub mod paths;
pub mod registry;
pub mod updater;

pub use archive::{
    compute_sha256, detect_format_from_magic, extract_archive, extract_single_entry,
    preview_archive, verify_sha256, ArchiveEntry, ArchiveFormat, ArchivePreview, ExecutableKind,
};
pub use desktop::{create_symlink, generate_desktop_file, DesktopEntryConfig};
pub use detector::{
    collect_binary_candidates_from_preview, collect_icon_candidates_from_preview,
    detect_arch_mismatch, detect_filename_arch_mismatch, has_source_build_files, host_arch,
    rank_detection, scan_directory, select_best_icon_from_preview, DetectionResult,
};
pub use error::{Result, TarbinError};
pub use manager::{AppSettingsUpdate, InstallOptions, TarbinManager};
pub use paths::{PathHealth, TarbinPaths};
pub use registry::{AppRecord, AppType, HistoryAction, HistoryEntry, Registry};
pub use updater::{check_for_updates, compare_semver, UpdateInfo, RELEASES_URL, REPO_URL};
