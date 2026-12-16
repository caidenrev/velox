use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

/// Grants Windows foreground-activation permission from the currently focused UI window
/// so external apps spawned by the background daemon (Terminal, Explorer, Notepad, Browser)
/// pop cleanly to the front instead of opening behind Velox.
pub fn allow_foreground_handoff() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

use crate::config::VeloxPaths;
use crate::error::EngineError;
use crate::runtimes::{ConfigTemplates, MariaDbManager};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigTarget {
    PhpIni,
    MyIni,
    SettingsJson,
    PhpErrorLog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirectoryTarget {
    Root,
    Www,
    BinPhp,
    BinMariaDb,
    DataMariaDb,
    Config,
    Logs,
}

pub fn format_localhost_url(http_port: u16) -> String {
    if http_port == 80 {
        "http://localhost".to_string()
    } else {
        format!("http://localhost:{http_port}")
    }
}

pub fn format_project_url(http_port: u16, project_name: &str) -> String {
    let base = format_localhost_url(http_port);
    format!("{base}/{project_name}/")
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
        ConfigTarget::PhpIni => ConfigTemplates::ensure_or_patch_php_ini(paths, mariadb_port),
        ConfigTarget::MyIni => ConfigTemplates::ensure_or_patch_my_ini(paths, mariadb_port),
        ConfigTarget::SettingsJson => {
            fs::create_dir_all(&paths.config_dir)?;
            let p = paths.config_dir.join("settings.json");
            if !p.is_file() {
                fs::write(&p, b"{}\n")?;
            }
            Ok(p)
        }
        ConfigTarget::PhpErrorLog => {
            fs::create_dir_all(&paths.logs_dir)?;
            let p = paths.logs_dir.join("php-error.log");
            if !p.is_file() {
                fs::write(&p, b"")?;
            }
            Ok(p)
        }
    }
}

pub fn resolve_directory_target(
    paths: &VeloxPaths,
    effective_www: &Path,
    target: DirectoryTarget,
) -> PathBuf {
    match target {
        DirectoryTarget::Root => paths.root.clone(),
        DirectoryTarget::Www => effective_www.to_path_buf(),
        DirectoryTarget::BinPhp => paths.bin_php.clone(),
        DirectoryTarget::BinMariaDb => paths.bin_mariadb.clone(),
        DirectoryTarget::DataMariaDb => paths.data_mariadb.clone(),
        DirectoryTarget::Config => paths.config_dir.clone(),
        DirectoryTarget::Logs => paths.logs_dir.clone(),
    }
}

pub fn write_terminal_init_script(paths: &VeloxPaths) -> Result<PathBuf, EngineError> {
    fs::create_dir_all(&paths.config_dir)?;
    let init_path = paths.config_dir.join("velox-shell-init.cmd");
    let php_dir = paths.bin_php.to_string_lossy();
    let maria_bin = paths.bin_mariadb.join("bin");
    let maria_bin_str = maria_bin.to_string_lossy();
    let maria_root = paths.bin_mariadb.to_string_lossy();

    let script = format!(
        "@echo off\r\n\
         set \"PATH={php_dir};{maria_bin_str};{maria_root};%PATH%\"\r\n\
         title Velox Terminal\r\n\
         echo Velox Terminal siap (php, mysql, node aktif di folder www)\r\n"
    );
    fs::write(&init_path, script.as_bytes())?;
    Ok(init_path)
}

pub fn write_mysql_cli_script(
    paths: &VeloxPaths,
    mariadb_port: u16,
) -> Result<PathBuf, EngineError> {
    let client_exe = MariaDbManager::resolve_binary(
        &paths.bin_mariadb,
        &["mariadb.exe", "mysql.exe"],
    )
    .ok_or_else(|| {
        EngineError::Runtime(
            "MySQL CLI (mariadb.exe / mysql.exe) belum terpasang. Install MySQL dulu di tab Runtimes.".into(),
        )
    })?;

    fs::create_dir_all(&paths.config_dir)?;
    let cli_path = paths.config_dir.join("velox-mysql-cli.cmd");
    let php_dir = paths.bin_php.to_string_lossy();
    let maria_bin = paths.bin_mariadb.join("bin");
    let maria_bin_str = maria_bin.to_string_lossy();
    let maria_root = paths.bin_mariadb.to_string_lossy();
    let exe_str = client_exe.to_string_lossy();

    let script = format!(
        "@echo off\r\n\
         set \"PATH={php_dir};{maria_bin_str};{maria_root};%PATH%\"\r\n\
         title Velox MySQL CLI (127.0.0.1:{mariadb_port})\r\n\
         echo Menyambungkan ke MySQL / MariaDB di 127.0.0.1:{mariadb_port} (user: root)...\r\n\
         \"{exe_str}\" -u root --protocol=tcp --host=127.0.0.1 --port={mariadb_port}\r\n"
    );
    fs::write(&cli_path, script.as_bytes())?;
    Ok(cli_path)
}

pub fn open_web_browser(http_port: u16) -> Result<(), EngineError> {
    let url = format_localhost_url(http_port);
    open_local_url(&url)
}

pub fn open_local_url(url: &str) -> Result<(), EngineError> {
    if url.chars().any(|c| c.is_whitespace() || (c as u32) < 0x20) {
        return Err(EngineError::Runtime(
            "URL mengandung karakter tidak valid.".into(),
        ));
    }
    let is_localhost = url.starts_with("http://localhost") || url.starts_with("https://localhost");
    let host_part = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next());
    let is_local_test = (url.starts_with("http://") || url.starts_with("https://"))
        && host_part
            .and_then(|host| host.split(':').next())
            .is_some_and(|h| !h.contains('@') && h.ends_with(".test") && h.len() > 5);
    let is_trycloudflare = url.starts_with("https://")
        && host_part
            .and_then(|h| h.strip_suffix(".trycloudflare.com"))
            .is_some_and(|sub| {
                !sub.is_empty()
                    && !sub.starts_with('-')
                    && !sub.ends_with('-')
                    && sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });

    if !is_localhost && !is_local_test && !is_trycloudflare {
        return Err(EngineError::Runtime(
            "Hanya URL localhost, domain lokal *.test, atau tunnel *.trycloudflare.com yang diizinkan untuk dibuka langsung."
                .into(),
        ));
    }

    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = std::ffi::OsStr::new("open")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let target: Vec<u16> = std::ffi::OsStr::new(url)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (rc as isize) <= 32 {
        return Err(EngineError::Runtime(format!(
            "Gagal membuka browser untuk {url}"
        )));
    }
    Ok(())
}

pub fn open_directory(dir: &Path) -> Result<(), EngineError> {
    fs::create_dir_all(dir)?;
    Command::new("explorer.exe").arg(dir).spawn()?;
    Ok(())
}

pub fn open_velox_terminal(paths: &VeloxPaths, www_dir: &Path) -> Result<(), EngineError> {
    fs::create_dir_all(www_dir)?;
    let inherited_path = std::env::var("PATH").unwrap_or_default();
    let enhanced_path = build_velox_terminal_env_path(paths, &inherited_path);
    let init_script = write_terminal_init_script(paths)?;

    let wt_attempt = Command::new("wt.exe")
        .args(["-w", "new", "-d"])
        .arg(www_dir)
        .arg("cmd.exe")
        .arg("/K")
        .arg(&init_script)
        .env("PATH", &enhanced_path)
        .spawn();

    if wt_attempt.is_err() {
        Command::new("cmd.exe")
            .creation_flags(CREATE_NEW_CONSOLE)
            .current_dir(www_dir)
            .env("PATH", &enhanced_path)
            .arg("/K")
            .arg(&init_script)
            .spawn()?;
    }
    Ok(())
}

pub fn open_mysql_terminal(
    paths: &VeloxPaths,
    www_dir: &Path,
    mariadb_port: u16,
) -> Result<(), EngineError> {
    fs::create_dir_all(www_dir)?;
    let inherited_path = std::env::var("PATH").unwrap_or_default();
    let enhanced_path = build_velox_terminal_env_path(paths, &inherited_path);
    let cli_script = write_mysql_cli_script(paths, mariadb_port)?;

    let wt_attempt = Command::new("wt.exe")
        .args(["-w", "new", "-d"])
        .arg(www_dir)
        .arg("cmd.exe")
        .arg("/K")
        .arg(&cli_script)
        .env("PATH", &enhanced_path)
        .spawn();

    if wt_attempt.is_err() {
        Command::new("cmd.exe")
            .creation_flags(CREATE_NEW_CONSOLE)
            .current_dir(www_dir)
            .env("PATH", &enhanced_path)
            .arg("/K")
            .arg(&cli_script)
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
        assert_eq!(
            format_project_url(80, "belajar-laravel"),
            "http://localhost/belajar-laravel/"
        );

        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        let env_path = build_velox_terminal_env_path(&paths, "C:\\Windows\\System32");
        assert!(env_path.starts_with(&paths.bin_php.to_string_lossy().into_owned()));
        assert!(env_path.contains(&paths.bin_mariadb.join("bin").to_string_lossy().into_owned()));
        assert!(env_path.ends_with("C:\\Windows\\System32"));

        let init_cmd = write_terminal_init_script(&paths).unwrap();
        let cmd_text = std::fs::read_to_string(init_cmd).unwrap();
        assert!(cmd_text.contains("%PATH%"));
        assert!(cmd_text.contains(&paths.bin_php.to_string_lossy().into_owned()));
    }

    #[test]
    fn generates_mysql_cli_script_with_active_port() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        paths.ensure_dirs().unwrap();
        let maria_bin = paths.bin_mariadb.join("bin");
        fs::create_dir_all(&maria_bin).unwrap();
        fs::write(maria_bin.join("mariadb.exe"), b"stub").unwrap();

        let script = write_mysql_cli_script(&paths, 3307).unwrap();
        let text = fs::read_to_string(script).unwrap();
        assert!(text.contains("--port=3307"));
        assert!(text.contains("mariadb.exe"));
        assert!(text.contains("-u root"));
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
