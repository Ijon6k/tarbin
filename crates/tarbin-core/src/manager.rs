use crate::archive::{compute_sha256, extract_archive, preview_archive, verify_sha256, ArchivePreview};
use crate::desktop::{create_symlink, generate_desktop_file, remove_file_if_exists, DesktopEntryConfig};
use crate::detector::{rank_detection, scan_directory, DetectionResult};
use crate::error::{Result, TarbinError};
use crate::paths::{PathHealth, TarbinPaths};
use crate::registry::{AppRecord, AppType, HistoryAction, HistoryEntry, Registry};
use chrono::Utc;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub archive_path: PathBuf,
    pub name: Option<String>,
    pub command_name: Option<String>,
    pub version: Option<String>,
    pub binary_rel_path: Option<PathBuf>,
    pub cli_only: bool,
    pub sha256: Option<String>,
    pub custom_icon: Option<PathBuf>,
    pub icon_rel_path: Option<PathBuf>,
    pub category: Option<String>,
    pub launch_args: Vec<String>,
    pub env_vars: BTreeMap<String, String>,
}

impl InstallOptions {
    pub fn new(archive_path: impl Into<PathBuf>) -> Self {
        Self {
            archive_path: archive_path.into(),
            name: None,
            command_name: None,
            version: None,
            binary_rel_path: None,
            cli_only: false,
            sha256: None,
            custom_icon: None,
            icon_rel_path: None,
            category: None,
            launch_args: Vec::new(),
            env_vars: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AppSettingsUpdate {
    pub category: Option<String>,
    pub custom_icon: Option<PathBuf>,
    pub launch_args: Vec<String>,
    pub env_vars: BTreeMap<String, String>,
}

pub struct TarbinManager {
    paths: TarbinPaths,
    registry: Registry,
}

impl TarbinManager {
    pub fn new() -> Result<Self> {
        let paths = TarbinPaths::default_user_paths()?;
        Self::with_paths(paths)
    }

    pub fn with_paths(paths: TarbinPaths) -> Result<Self> {
        paths.ensure_dirs()?;
        let registry = Registry::load(&paths.registry_file)?;
        Ok(Self { paths, registry })
    }

    pub fn paths(&self) -> &TarbinPaths {
        &self.paths
    }

    pub fn check_path_health(&self) -> PathHealth {
        self.paths.check_path_health()
    }

    pub fn preview(&self, archive_path: &Path) -> Result<ArchivePreview> {
        preview_archive(archive_path)
    }

    pub fn detect(&self, dir: &Path) -> Result<DetectionResult> {
        scan_directory(dir)
    }

    pub fn list_apps(&self) -> Vec<&AppRecord> {
        self.registry.apps.values().collect()
    }

    pub fn get_app(&self, name: &str) -> Option<&AppRecord> {
        self.registry.apps.get(name)
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.registry.history
    }

    pub fn total_backup_size(&self) -> u64 {
        self.registry.total_backup_size()
    }

    pub fn export_registry(&self, dest: &Path) -> Result<()> {
        self.registry.export_json(dest)
    }

    pub fn import_registry(&mut self, src: &Path) -> Result<()> {
        let imported = Registry::import_json(src)?;
        self.registry = imported;
        self.registry.save(&self.paths.registry_file)?;
        Ok(())
    }

    pub fn install(&mut self, opts: InstallOptions) -> Result<AppRecord> {
        let app_name = derive_app_name(&opts.archive_path, opts.name.as_deref());
        validate_app_name(&app_name)?;
        let command_name = opts
            .command_name
            .as_deref()
            .map(sanitize_command_name)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| sanitize_command_name(&app_name));

        if self.registry.apps.contains_key(&app_name) {
            return Err(TarbinError::AlreadyInstalled(app_name));
        }

        if let Some(ref expected) = opts.sha256 {
            verify_sha256(&opts.archive_path, expected)?;
        }
        let actual_sha256 = compute_sha256(&opts.archive_path).ok();

        let install_dir = self.paths.apps_dir.join(&app_name);
        let size_bytes = extract_archive(&opts.archive_path, &install_dir, true)?;

        let finalize = (|| -> Result<AppRecord> {
            let mut detection = scan_directory(&install_dir)?;
            rank_detection(&mut detection, &command_name);
            let binary_rel_path = select_binary(&detection, opts.binary_rel_path.as_ref())?;
            let exec_abs_path = install_dir.join(&binary_rel_path);
            ensure_executable(&exec_abs_path);

            let symlink_path = create_symlink(&exec_abs_path, &self.paths.bin_dir, &command_name)?;

            let icon_path = opts
                .custom_icon
                .clone()
                .or_else(|| opts.icon_rel_path.as_ref().map(|rel| resolve_archive_icon(&install_dir, rel)))
                .or_else(|| {
                    detection
                        .icons
                        .first()
                        .map(|rel| install_dir.join(rel))
                });

            let bundled = detection.desktop_meta.as_ref();
            let category = opts
                .category
                .clone()
                .or_else(|| bundled.and_then(|b| b.categories.clone()))
                .unwrap_or_else(|| "Utility".to_string());
            let comment = bundled.and_then(|b| b.comment.clone());
            let startup_wm_class = bundled
                .and_then(|b| b.startup_wm_class.clone())
                .or_else(|| Some(command_name.clone()));
            let app_type = if opts.cli_only { AppType::Cli } else { AppType::Gui };

            let desktop_file_path = if !opts.cli_only {
                let desktop_cfg = DesktopEntryConfig {
                    name: app_name.clone(),
                    exec_path: exec_abs_path,
                    icon_path: icon_path.clone(),
                    category: category.clone(),
                    launch_args: opts.launch_args.clone(),
                    env_vars: opts.env_vars.clone(),
                    comment,
                    startup_wm_class,
                    terminal: false,
                };
                match generate_desktop_file(
                    &desktop_cfg,
                    &self.paths.applications_dir,
                    &command_name,
                ) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        let _ = remove_file_if_exists(&symlink_path);
                        return Err(e);
                    }
                }
            } else {
                None
            };

            let now = Utc::now();
            let version = opts.version.unwrap_or_else(|| "latest".to_string());

            let record = AppRecord {
                name: app_name.clone(),
                command_name,
                version: version.clone(),
                app_type,
                install_dir: install_dir.clone(),
                binary_rel_path,
                symlink_path: Some(symlink_path),
                desktop_file_path,
                icon_path,
                category,
                launch_args: opts.launch_args,
                env_vars: opts.env_vars,
                size_bytes,
                sha256: actual_sha256,
                installed_at: now,
                updated_at: now,
                has_backup: false,
                backup_version: None,
                backup_size_bytes: 0,
            };

            self.registry.apps.insert(app_name.clone(), record.clone());
            self.registry
                .record_history(HistoryAction::Install, &app_name, &version, None);
            self.registry.save(&self.paths.registry_file)?;

            Ok(record)
        })();

        match finalize {
            Ok(rec) => Ok(rec),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&install_dir);
                Err(e)
            }
        }
    }

    pub fn update(&mut self, app_name: &str, opts: InstallOptions) -> Result<AppRecord> {
        let existing = self
            .registry
            .apps
            .get(app_name)
            .cloned()
            .ok_or_else(|| TarbinError::NotInstalled(app_name.to_string()))?;

        if let Some(ref expected) = opts.sha256 {
            verify_sha256(&opts.archive_path, expected)?;
        }
        let actual_sha256 = compute_sha256(&opts.archive_path).ok();

        let backup_dir = self.paths.backups_dir.join(app_name);
        if backup_dir.exists() {
            std::fs::remove_dir_all(&backup_dir)?;
        }
        let had_existing_dir = existing.install_dir.exists();
        if had_existing_dir {
            std::fs::rename(&existing.install_dir, &backup_dir)?;
        }

        let update_res = (|| -> Result<AppRecord> {
            let size_bytes = extract_archive(&opts.archive_path, &existing.install_dir, true)?;
            let mut detection = scan_directory(&existing.install_dir)?;
            rank_detection(&mut detection, app_name);
            let binary_rel_path = select_binary(
                &detection,
                opts.binary_rel_path.as_ref().or(Some(&existing.binary_rel_path)),
            )?;
            let exec_abs_path = existing.install_dir.join(&binary_rel_path);
            ensure_executable(&exec_abs_path);

            let cmd_name = if existing.command_name.is_empty() {
                sanitize_command_name(app_name)
            } else {
                existing.command_name.clone()
            };

            let symlink_path = create_symlink(&exec_abs_path, &self.paths.bin_dir, &cmd_name)?;

            let icon_path = opts.custom_icon.clone().or(existing.icon_path.clone()).or_else(|| {
                detection
                    .icons
                    .first()
                    .map(|rel| existing.install_dir.join(rel))
            });

            let category = opts.category.unwrap_or(existing.category);
            let launch_args = if opts.launch_args.is_empty() {
                existing.launch_args
            } else {
                opts.launch_args
            };
            let env_vars = if opts.env_vars.is_empty() {
                existing.env_vars
            } else {
                opts.env_vars
            };

            let bundled = detection.desktop_meta.as_ref();
            let comment = bundled.and_then(|b| b.comment.clone());
            let startup_wm_class = bundled
                .and_then(|b| b.startup_wm_class.clone())
                .or_else(|| Some(cmd_name.clone()));

            let desktop_file_path = if existing.app_type == AppType::Gui {
                let desktop_cfg = DesktopEntryConfig {
                    name: app_name.to_string(),
                    exec_path: exec_abs_path,
                    icon_path: icon_path.clone(),
                    category: category.clone(),
                    launch_args: launch_args.clone(),
                    env_vars: env_vars.clone(),
                    comment,
                    startup_wm_class,
                    terminal: false,
                };
                Some(generate_desktop_file(
                    &desktop_cfg,
                    &self.paths.applications_dir,
                    &cmd_name,
                )?)
            } else {
                None
            };

            let new_version = opts.version.unwrap_or_else(|| "latest".to_string());
            let record = AppRecord {
                name: app_name.to_string(),
                command_name: cmd_name,
                version: new_version.clone(),
                app_type: existing.app_type,
                install_dir: existing.install_dir.clone(),
                binary_rel_path,
                symlink_path: Some(symlink_path),
                desktop_file_path,
                icon_path,
                category,
                launch_args,
                env_vars,
                size_bytes,
                sha256: actual_sha256,
                installed_at: existing.installed_at,
                updated_at: Utc::now(),
                has_backup: true,
                backup_version: Some(existing.version.clone()),
                backup_size_bytes: existing.size_bytes,
            };

            self.registry.apps.insert(app_name.to_string(), record.clone());
            self.registry.record_history(
                HistoryAction::Update,
                app_name,
                &new_version,
                Some(format!("Previous version: {}", existing.version)),
            );
            self.registry.save(&self.paths.registry_file)?;

            Ok(record)
        })();

        match update_res {
            Ok(rec) => Ok(rec),
            Err(e) => {
                if existing.install_dir.exists() {
                    let _ = std::fs::remove_dir_all(&existing.install_dir);
                }
                if had_existing_dir && backup_dir.exists() {
                    let _ = std::fs::rename(&backup_dir, &existing.install_dir);
                }
                Err(e)
            }
        }
    }

    pub fn rollback(&mut self, app_name: &str) -> Result<AppRecord> {
        let mut record = self
            .registry
            .apps
            .get(app_name)
            .cloned()
            .ok_or_else(|| TarbinError::NotInstalled(app_name.to_string()))?;

        if !record.has_backup {
            return Err(TarbinError::NoBackup(app_name.to_string()));
        }

        let backup_dir = self.paths.backups_dir.join(app_name);
        if !backup_dir.exists() {
            return Err(TarbinError::NoBackup(app_name.to_string()));
        }

        if record.install_dir.exists() {
            std::fs::remove_dir_all(&record.install_dir)?;
        }
        std::fs::rename(&backup_dir, &record.install_dir)?;

        let cmd_name = if record.command_name.is_empty() {
            sanitize_command_name(app_name)
        } else {
            record.command_name.clone()
        };
        record.command_name = cmd_name.clone();

        let exec_abs_path = record.install_dir.join(&record.binary_rel_path);
        let symlink_path = create_symlink(&exec_abs_path, &self.paths.bin_dir, &cmd_name)?;
        record.symlink_path = Some(symlink_path);

        if record.app_type == AppType::Gui {
            let desktop_cfg = DesktopEntryConfig {
                name: record.name.clone(),
                exec_path: exec_abs_path,
                icon_path: record.icon_path.clone(),
                category: record.category.clone(),
                launch_args: record.launch_args.clone(),
                env_vars: record.env_vars.clone(),
                comment: None,
                startup_wm_class: Some(cmd_name.clone()),
                terminal: false,
            };
            record.desktop_file_path = Some(generate_desktop_file(
                &desktop_cfg,
                &self.paths.applications_dir,
                &cmd_name,
            )?);
        }

        let restored_version = record
            .backup_version
            .take()
            .unwrap_or_else(|| "previous".to_string());
        record.version = restored_version.clone();
        record.size_bytes = record.backup_size_bytes;
        record.backup_size_bytes = 0;
        record.has_backup = false;
        record.updated_at = Utc::now();

        self.registry.apps.insert(app_name.to_string(), record.clone());
        self.registry
            .record_history(HistoryAction::Rollback, app_name, &restored_version, None);
        self.registry.save(&self.paths.registry_file)?;

        Ok(record)
    }

    pub fn delete_backup(&mut self, app_name: &str) -> Result<u64> {
        let record = self
            .registry
            .apps
            .get_mut(app_name)
            .ok_or_else(|| TarbinError::NotInstalled(app_name.to_string()))?;

        let freed = record.backup_size_bytes;
        let backup_dir = self.paths.backups_dir.join(app_name);
        if backup_dir.exists() {
            std::fs::remove_dir_all(&backup_dir)?;
        }

        record.has_backup = false;
        record.backup_version = None;
        record.backup_size_bytes = 0;

        self.registry.record_history(
            HistoryAction::CleanBackups,
            app_name,
            "-",
            Some(format!("Freed {} bytes", freed)),
        );
        self.registry.save(&self.paths.registry_file)?;

        Ok(freed)
    }

    pub fn clean_all_backups(&mut self) -> Result<u64> {
        let mut total_freed = 0u64;
        for (name, record) in self.registry.apps.iter_mut() {
            if record.has_backup {
                total_freed = total_freed.saturating_add(record.backup_size_bytes);
                let backup_dir = self.paths.backups_dir.join(name);
                if backup_dir.exists() {
                    std::fs::remove_dir_all(&backup_dir)?;
                }
                record.has_backup = false;
                record.backup_version = None;
                record.backup_size_bytes = 0;
            }
        }

        self.registry.record_history(
            HistoryAction::CleanBackups,
            "all",
            "-",
            Some(format!("Freed {} bytes", total_freed)),
        );
        self.registry.save(&self.paths.registry_file)?;
        Ok(total_freed)
    }

    pub fn update_app_settings(
        &mut self,
        app_name: &str,
        update: AppSettingsUpdate,
    ) -> Result<AppRecord> {
        let mut record = self
            .registry
            .apps
            .get(app_name)
            .cloned()
            .ok_or_else(|| TarbinError::NotInstalled(app_name.to_string()))?;

        if let Some(cat) = update.category {
            if !cat.trim().is_empty() {
                record.category = cat.trim().to_string();
            }
        }
        if let Some(icon) = update.custom_icon {
            record.icon_path = Some(icon);
        }
        record.launch_args = update.launch_args;
        record.env_vars = update.env_vars;
        record.updated_at = Utc::now();

        if record.app_type == AppType::Gui {
            let cmd_name = if record.command_name.is_empty() {
                sanitize_command_name(app_name)
            } else {
                record.command_name.clone()
            };
            let exec_abs_path = record.install_dir.join(&record.binary_rel_path);
            let detection = scan_directory(&record.install_dir).ok();
            let bundled = detection.as_ref().and_then(|d| d.desktop_meta.as_ref());
            let desktop_cfg = DesktopEntryConfig {
                name: record.name.clone(),
                exec_path: exec_abs_path,
                icon_path: record.icon_path.clone(),
                category: record.category.clone(),
                launch_args: record.launch_args.clone(),
                env_vars: record.env_vars.clone(),
                comment: bundled.and_then(|b| b.comment.clone()),
                startup_wm_class: bundled
                    .and_then(|b| b.startup_wm_class.clone())
                    .or(Some(cmd_name.clone())),
                terminal: false,
            };
            record.desktop_file_path = Some(generate_desktop_file(
                &desktop_cfg,
                &self.paths.applications_dir,
                &cmd_name,
            )?);
        }

        self.registry.apps.insert(app_name.to_string(), record.clone());
        self.registry.save(&self.paths.registry_file)?;
        Ok(record)
    }

    pub fn uninstall(&mut self, app_name: &str) -> Result<()> {
        let record = self
            .registry
            .apps
            .remove(app_name)
            .ok_or_else(|| TarbinError::NotInstalled(app_name.to_string()))?;

        if record.install_dir.exists() {
            std::fs::remove_dir_all(&record.install_dir)?;
        }

        let backup_dir = self.paths.backups_dir.join(app_name);
        if backup_dir.exists() {
            std::fs::remove_dir_all(&backup_dir)?;
        }

        if let Some(ref sym) = record.symlink_path {
            remove_file_if_exists(sym)?;
        }
        if let Some(ref desktop) = record.desktop_file_path {
            remove_file_if_exists(desktop)?;
        }

        self.registry.record_history(
            HistoryAction::Uninstall,
            app_name,
            &record.version,
            None,
        );
        self.registry.save(&self.paths.registry_file)?;
        Ok(())
    }
}

fn resolve_archive_icon(install_dir: &Path, rel: &Path) -> PathBuf {
    let direct = install_dir.join(rel);
    if direct.exists() {
        return direct;
    }
    // Archive entry path may still carry the stripped single root prefix
    let mut comps = rel.components();
    comps.next();
    let stripped = install_dir.join(comps.as_path());
    if stripped.exists() {
        stripped
    } else {
        direct
    }
}

fn validate_app_name(name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(TarbinError::InvalidAppName(name.to_string()));
    }
    Ok(())
}

fn ensure_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mode = meta.permissions().mode();
        if mode & 0o111 == 0 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o755));
        }
    }
}

fn sanitize_command_name(name: &str) -> String {
    name.trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect()
}

fn derive_app_name(archive_path: &Path, override_name: Option<&str>) -> String {
    if let Some(name) = override_name {
        return name.trim().to_string();
    }
    let file_name = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("app");

    let stripped = file_name
        .strip_suffix(".tar.gz")
        .or_else(|| file_name.strip_suffix(".tgz"))
        .or_else(|| file_name.strip_suffix(".tar.xz"))
        .or_else(|| file_name.strip_suffix(".txz"))
        .or_else(|| file_name.strip_suffix(".tar.zst"))
        .or_else(|| file_name.strip_suffix(".tzst"))
        .or_else(|| file_name.strip_suffix(".zip"))
        .unwrap_or(file_name);

    stripped.to_string()
}

fn select_binary(detection: &DetectionResult, preferred: Option<&PathBuf>) -> Result<PathBuf> {
    if let Some(pref) = preferred {
        if detection.executables.contains(pref) {
            return Ok(pref.clone());
        }
        return Err(TarbinError::InvalidBinary(pref.display().to_string()));
    }

    detection
        .executables
        .first()
        .cloned()
        .ok_or(TarbinError::NoExecutableFound)
}
