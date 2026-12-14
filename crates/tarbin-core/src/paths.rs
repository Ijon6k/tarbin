use crate::error::{Result, TarbinError};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TarbinPaths {
    pub data_dir: PathBuf,
    pub apps_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub registry_file: PathBuf,
    pub bin_dir: PathBuf,
    pub applications_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathHealth {
    pub bin_dir: PathBuf,
    pub in_path: bool,
    pub path_env: String,
}

impl TarbinPaths {
    pub fn default_user_paths() -> Result<Self> {
        let data_home = dirs::data_local_dir().ok_or(TarbinError::MissingHomeDir)?;
        let home = dirs::home_dir().ok_or(TarbinError::MissingHomeDir)?;

        let data_dir = data_home.join("tarbin");
        let apps_dir = data_dir.join("apps");
        let backups_dir = data_dir.join("backups");
        let registry_file = data_dir.join("registry.json");
        let bin_dir = home.join(".local").join("bin");
        let applications_dir = data_home.join("applications");

        Ok(Self {
            data_dir,
            apps_dir,
            backups_dir,
            registry_file,
            bin_dir,
            applications_dir,
        })
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.apps_dir)?;
        std::fs::create_dir_all(&self.backups_dir)?;
        std::fs::create_dir_all(&self.bin_dir)?;
        std::fs::create_dir_all(&self.applications_dir)?;
        Ok(())
    }

    pub fn check_path_health(&self) -> PathHealth {
        let path_env = std::env::var("PATH").unwrap_or_default();
        let in_path = std::env::split_paths(&path_env).any(|p| p == self.bin_dir);
        PathHealth {
            bin_dir: self.bin_dir.clone(),
            in_path,
            path_env,
        }
    }
}
