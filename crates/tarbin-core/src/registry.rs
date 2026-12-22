use crate::error::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppType {
    Gui,
    Cli,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRecord {
    pub name: String,
    #[serde(default)]
    pub command_name: String,
    pub version: String,
    pub app_type: AppType,
    pub install_dir: PathBuf,
    pub binary_rel_path: PathBuf,
    pub symlink_path: Option<PathBuf>,
    pub desktop_file_path: Option<PathBuf>,
    pub icon_path: Option<PathBuf>,
    pub category: String,
    pub launch_args: Vec<String>,
    pub env_vars: BTreeMap<String, String>,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub installed_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub has_backup: bool,
    pub backup_version: Option<String>,
    pub backup_size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryAction {
    Install,
    Update,
    Rollback,
    Uninstall,
    CleanBackups,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub timestamp: DateTime<Utc>,
    pub action: HistoryAction,
    pub app_name: String,
    pub version: String,
    pub details: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Registry {
    pub apps: BTreeMap<String, AppRecord>,
    pub history: Vec<HistoryEntry>,
}

impl Registry {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let content = std::fs::read_to_string(path)?;
        let registry: Registry = serde_json::from_str(&content)?;
        Ok(registry)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("registry.json");
        let tmp_path = path.with_file_name(format!(".{}.tmp.{}", file_name, std::process::id()));
        {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp_path)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()?;
        }
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err.into());
        }
        Ok(())
    }

    pub const MAX_HISTORY_ENTRIES: usize = 500;

    pub fn record_history(
        &mut self,
        action: HistoryAction,
        app_name: impl Into<String>,
        version: impl Into<String>,
        details: Option<String>,
    ) {
        self.history.push(HistoryEntry {
            timestamp: Utc::now(),
            action,
            app_name: app_name.into(),
            version: version.into(),
            details,
        });
        if self.history.len() > Self::MAX_HISTORY_ENTRIES {
            let excess = self.history.len() - Self::MAX_HISTORY_ENTRIES;
            self.history.drain(0..excess);
        }
    }

    pub fn total_backup_size(&self) -> u64 {
        self.apps
            .values()
            .filter(|a| a.has_backup)
            .map(|a| a.backup_size_bytes)
            .sum()
    }

    pub fn export_json(&self, dest: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(dest, json)?;
        Ok(())
    }

    pub fn import_json(src: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(src)?;
        let registry: Registry = serde_json::from_str(&content)?;
        Ok(registry)
    }
}
