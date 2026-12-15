use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::config::VeloxPaths;
use crate::error::EngineError;
use crate::runtimes::ConfigTemplates;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigTarget {
    PhpIni,
    MyIni,
}

pub fn format_localhost_url(http_port: u16) -> String {
    if http_port == 80 {
        "http://localhost".to_string()
    } else {
        format!("http://localhost:{http_port}")
    }
}

pub fn build_velox_terminal_env_path(paths: &VeloxPaths, current_path: &str) -> String {
    let php_dir = paths.bin_php.to_string_lossy();
    let maria_bin = paths.bin_mariadb.join("bin");
    let maria_bin_str = maria_bin.to_string_lossy();
    let maria_root = paths.bin_mariadb.to_string_lossy();
    format!("{php_dir};{maria_bin_str};{maria_root};{current_path}")
}

pub fn ensure_config_file_exists(
    paths: &VeloxPaths,
    mariadb_port: u16,
    target: ConfigTarget,
) -> Result<PathBuf, EngineError> {
    match target {
        ConfigTarget::PhpIni => {
            fs::create_dir_all(&paths.bin_php)?;
            fs::create_dir_all(&paths.logs_dir)?;
            let ini_path = paths.bin_php.join("php.ini");
            if !ini_path.is_file() {
                let body = ConfigTemplates::render_php_ini(paths);
                fs::write(&ini_path, body.as_bytes())?;
            }
            Ok(ini_path)
        }
        ConfigTarget::MyIni => {
            fs::create_dir_all(&paths.config_dir)?;
            let ini_path = ConfigTemplates::my_ini_path(paths);
            let body = ConfigTemplates::render_my_ini(paths, mariadb_port);
            if !ini_path.is_file() {
                fs::write(&ini_path, body.as_bytes())?;
            }
            Ok(ini_path)
        }
    }
}

pub fn open_web_browser(http_port: u16) -> Result<(), EngineError> {
    let url = format_localhost_url(http_port);
    Command::new("cmd.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/C", "start", "", &url])
        .spawn()?;
    Ok(())
}

pub fn open_www_explorer(paths: &VeloxPaths) -> Result<(), EngineError> {
    fs::create_dir_all(&paths.www_dir)?;
    Command::new("explorer.exe").arg(&paths.www_dir).spawn()?;
    Ok(())
}

pub fn open_velox_terminal(paths: &VeloxPaths) -> Result<(), EngineError> {
    fs::create_dir_all(&paths.www_dir)?;
    let inherited_path = std::env::var("PATH").unwrap_or_default();
    let enhanced_path = build_velox_terminal_env_path(paths, &inherited_path);

    // Prefer Windows Terminal (wt.exe) if installed, otherwise standard cmd.exe console.
    let wt_attempt = Command::new("wt.exe")
        .arg("-d")
        .arg(&paths.www_dir)
        .env("PATH", &enhanced_path)
        .spawn();

    if wt_attempt.is_err() {
        Command::new("cmd.exe")
            .current_dir(&paths.www_dir)
            .env("PATH", &enhanced_path)
            .args([
                "/K",
                "title Velox Terminal && echo Velox Terminal siap (php, mysql, node aktif di folder www)",
            ])
            .spawn()?;
    }
    Ok(())
}

pub fn open_config_in_editor(
    paths: &VeloxPaths,
    mariadb_port: u16,
    target: ConfigTarget,
) -> Result<(), EngineError> {
    let path = ensure_config_file_exists(paths, mariadb_port, target)?;
    Command::new("notepad.exe").arg(&path).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_clean_localhost_urls_and_prepends_portable_runtime_paths() {
        assert_eq!(format_localhost_url(80), "http://localhost");
        assert_eq!(format_localhost_url(8080), "http://localhost:8080");

        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        let env_path = build_velox_terminal_env_path(&paths, "C:\\Windows\\System32");
        assert!(env_path.starts_with(&paths.bin_php.to_string_lossy().into_owned()));
        assert!(env_path.contains(&paths.bin_mariadb.join("bin").to_string_lossy().into_owned()));
        assert!(env_path.ends_with("C:\\Windows\\System32"));
    }

    #[test]
    fn creates_php_ini_and_my_ini_on_demand_before_opening_editor() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        paths.ensure_dirs().unwrap();

        let php_ini = ensure_config_file_exists(&paths, 3306, ConfigTarget::PhpIni).unwrap();
        let my_ini = ensure_config_file_exists(&paths, 3307, ConfigTarget::MyIni).unwrap();
        assert!(php_ini.is_file());
        assert!(my_ini.is_file());
        assert!(std::fs::read_to_string(my_ini)
            .unwrap()
            .contains("port=3307"));
    }
}
