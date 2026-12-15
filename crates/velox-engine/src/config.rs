use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::EngineError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VeloxPaths {
    pub root: PathBuf,
    pub bin_php: PathBuf,
    pub bin_mariadb: PathBuf,
    pub data_mariadb: PathBuf,
    pub certs_dir: PathBuf,
    pub config_dir: PathBuf,
    pub collections_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl VeloxPaths {
    pub fn resolve(exe_dir: &Path, local_app_data: &Path) -> Self {
        let root = if exe_dir.join("portable.flag").exists() {
            exe_dir.join("velox-data")
        } else {
            local_app_data.join("Velox")
        };

        Self {
            bin_php: root.join("bin").join("php").join("current"),
            bin_mariadb: root.join("bin").join("mariadb").join("current"),
            data_mariadb: root.join("data").join("mariadb"),
            certs_dir: root.join("certs"),
            config_dir: root.join("config"),
            collections_dir: root.join("collections"),
            logs_dir: root.join("logs"),
            root,
        }
    }

    pub fn ensure_dirs(&self) -> Result<(), EngineError> {
        let bin_php_parent = self.bin_php.parent().unwrap_or(&self.root);
        let bin_mariadb_parent = self.bin_mariadb.parent().unwrap_or(&self.root);
        for dir in [
            self.root.as_path(),
            bin_php_parent,
            bin_mariadb_parent,
            self.data_mariadb.as_path(),
            self.certs_dir.as_path(),
            self.config_dir.as_path(),
            self.collections_dir.as_path(),
            self.logs_dir.as_path(),
        ] {
            fs::create_dir_all(dir)?;
        }
        fs::create_dir_all(self.certs_dir.join("sites"))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub http_port: u16,
    pub https_port: u16,
    pub mariadb_port: u16,
    pub php_fcgi_port: u16,
    pub idle_sleep_minutes: u32,
    pub theme: ThemeMode,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            http_port: 80,
            https_port: 443,
            mariadb_port: 3306,
            php_fcgi_port: 9000,
            idle_sleep_minutes: 15,
            theme: ThemeMode::Light,
        }
    }
}

pub struct ConfigStore;

impl ConfigStore {
    const FILE_NAME: &'static str = "settings.json";
    const TMP_NAME: &'static str = "settings.json.tmp";
    const CORRUPT_BAK_NAME: &'static str = "settings.json.corrupt.bak";

    pub fn load_or_recover(config_dir: &Path) -> Result<AppSettings, EngineError> {
        let path = config_dir.join(Self::FILE_NAME);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AppSettings::default());
            }
            Err(e) => return Err(EngineError::Io(e)),
        };

        match serde_json::from_slice::<AppSettings>(&bytes) {
            Ok(settings) => Ok(settings),
            Err(_) => {
                let bak = config_dir.join(Self::CORRUPT_BAK_NAME);
                let _ = fs::remove_file(&bak);
                fs::rename(&path, &bak)?;
                Ok(AppSettings::default())
            }
        }
    }

    pub fn save_atomic(config_dir: &Path, settings: &AppSettings) -> Result<(), EngineError> {
        fs::create_dir_all(config_dir)?;
        let tmp_path = config_dir.join(Self::TMP_NAME);
        let dest_path = config_dir.join(Self::FILE_NAME);

        let payload = serde_json::to_vec_pretty(settings)?;
        {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&payload)?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, &dest_path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn resolves_portable_root_when_flag_exists_else_appdata() {
        let exe = tempdir().unwrap();
        let appdata = tempdir().unwrap();

        let standard = VeloxPaths::resolve(exe.path(), appdata.path());
        assert_eq!(standard.root, appdata.path().join("Velox"));

        std::fs::write(exe.path().join("portable.flag"), b"").unwrap();
        let portable = VeloxPaths::resolve(exe.path(), appdata.path());
        assert_eq!(portable.root, exe.path().join("velox-data"));
        assert_eq!(
            portable.bin_php,
            exe.path().join("velox-data").join("bin").join("php").join("current")
        );
        portable.ensure_dirs().unwrap();
        assert!(portable.certs_dir.join("sites").is_dir());
    }

    #[test]
    fn recovers_from_corrupted_settings_json_with_backup() {
        let dir = tempdir().unwrap();
        let settings_file = dir.path().join("settings.json");
        std::fs::write(&settings_file, b"{ broken json").unwrap();

        let loaded = ConfigStore::load_or_recover(dir.path()).unwrap();
        assert_eq!(loaded.http_port, 80);
        assert_eq!(loaded.mariadb_port, 3306);
        assert_eq!(loaded.idle_sleep_minutes, 15);
        assert!(dir.path().join("settings.json.corrupt.bak").exists());
    }

    #[test]
    fn saves_and_reloads_settings_atomically() {
        let dir = tempdir().unwrap();
        let mut s = AppSettings::default();
        s.mariadb_port = 3307;
        s.theme = ThemeMode::Dark;

        ConfigStore::save_atomic(dir.path(), &s).unwrap();
        let loaded = ConfigStore::load_or_recover(dir.path()).unwrap();
        assert_eq!(loaded.mariadb_port, 3307);
        assert_eq!(loaded.theme, ThemeMode::Dark);
        assert!(!dir.path().join("settings.json.tmp").exists());
    }
}
