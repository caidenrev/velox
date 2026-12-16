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
    pub www_dir: PathBuf,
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
            www_dir: root.join("www"),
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
            self.www_dir.as_path(),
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
        seed_default_www_welcome(&self.www_dir)?;
        Ok(())
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn php_version_dir(&self, version: &str) -> PathBuf {
        let versioned = self.root.join("bin").join("php").join(version);
        if version == "8.3" && !versioned.join("php-cgi.exe").is_file() {
            return self.bin_php.clone();
        }
        versioned
    }
}

pub fn seed_default_www_welcome(www_dir: &Path) -> Result<(), EngineError> {
    let index_php = www_dir.join("index.php");
    let index_html = www_dir.join("index.html");
    if index_php.exists() || index_html.exists() {
        return Ok(());
    }
    let has_any_entry = fs::read_dir(www_dir)?
        .next()
        .transpose()?
        .is_some();
    if has_any_entry {
        return Ok(());
    }

    let welcome = r#"<?php
$dirs = array_filter(glob(__DIR__ . '/*'), 'is_dir');
?>
<!DOCTYPE html>
<html lang="id">
<head>
  <meta charset="UTF-8" />
  <title>Velox Localhost</title>
  <style>
    body { margin: 0; font-family: Inter, -apple-system, Segoe UI, sans-serif; background: #F3F4F2; color: #141517; padding: 48px 24px; }
    .wrap { max-width: 820px; margin: 0 auto; }
    .hero { background: #16171A; color: #FFF; border-radius: 22px; padding: 28px 32px; }
    .pill { display: inline-block; background: #1A3828; color: #4ADE80; padding: 4px 12px; border-radius: 999px; font-size: 12px; font-weight: 600; }
    h1 { margin: 14px 0 6px; font-size: 28px; letter-spacing: -0.02em; }
    p { margin: 0; color: rgba(255,255,255,0.68); font-size: 14px; }
    .card { margin-top: 18px; background: #FFF; border-radius: 22px; padding: 24px 28px; border: 1px solid rgba(0,0,0,0.05); }
    .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(210px, 1fr)); gap: 12px; margin-top: 14px; }
    a.proj { display: block; padding: 14px 16px; border-radius: 14px; background: #F7F8F6; color: #141517; text-decoration: none; font-weight: 600; border: 1px solid rgba(0,0,0,0.05); }
    a.proj:hover { background: #E9EBEA; }
    code { background: rgba(0,0,0,0.06); padding: 2px 6px; border-radius: 6px; font-size: 12.5px; }
  </style>
</head>
<body>
  <div class="wrap">
    <div class="hero">
      <span class="pill">● Velox Web Server Aktif</span>
      <h1>Localhost Siap Dipakai</h1>
      <p>PHP <?= htmlspecialchars(PHP_VERSION) ?> · Root folder: <?= htmlspecialchars(__DIR__) ?></p>
    </div>
    <div class="card">
      <strong>Daftar Folder Project di <code>www/</code></strong>
      <?php if (empty($dirs)): ?>
        <p style="color:#6B7077;margin-top:10px;">Belum ada folder project. Klik tombol <b>Explorer (www)</b> di Velox untuk menaruh folder PHP / Laravel kamu.</p>
      <?php else: ?>
        <div class="grid">
          <?php foreach ($dirs as $d): $name = basename($d); ?>
            <a class="proj" href="/<?= rawurlencode($name) ?>/"><?= htmlspecialchars($name) ?></a>
          <?php endforeach; ?>
        </div>
      <?php endif; ?>
    </div>
  </div>
</body>
</html>
"#;
    fs::write(index_php, welcome.as_bytes())?;
    Ok(())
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
    pub www_dir: Option<PathBuf>,
    pub active_php_version: String,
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
            www_dir: None,
            active_php_version: "8.3".to_string(),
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
        assert!(portable.www_dir.join("index.php").is_file());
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
