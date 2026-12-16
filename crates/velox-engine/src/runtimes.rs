use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::watch;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::config::VeloxPaths;
use crate::error::EngineError;
use crate::log_hub::{LogEntry, ServiceId};
use crate::supervisor::JobSupervisor;

const DEFAULT_PHP_WIN64_ZIP_URL: &str =
    "https://windows.php.net/downloads/releases/latest/php-8.3-nts-Win32-vs16-x64-latest.zip";
const DEFAULT_MARIADB_WIN64_ZIP_URL: &str =
    "https://archive.mariadb.org/mariadb-11.4.4/winx64-packages/mariadb-11.4.4-winx64.zip";

pub const SUPPORTED_PHP_VERSIONS: &[(&str, &str)] = &[
    (
        "8.1",
        "https://windows.php.net/downloads/releases/latest/php-8.1-nts-Win32-vs16-x64-latest.zip",
    ),
    (
        "8.2",
        "https://windows.php.net/downloads/releases/latest/php-8.2-nts-Win32-vs16-x64-latest.zip",
    ),
    (
        "8.3",
        "https://windows.php.net/downloads/releases/latest/php-8.3-nts-Win32-vs16-x64-latest.zip",
    ),
    (
        "8.4",
        "https://windows.php.net/downloads/releases/latest/php-8.4-nts-Win32-vs17-x64-latest.zip",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhpVersionSlot {
    pub version: String,
    pub installed: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeKind {
    Php,
    MariaDb,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootstrapPhase {
    Downloading,
    Extracting,
    Complete,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub kind: RuntimeKind,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub phase: BootstrapPhase,
}

pub struct RuntimeBootstrapper;

impl RuntimeBootstrapper {
    pub fn install_from_zip_atomic(
        archive_path: &Path,
        target_dir: &Path,
        required_exes: &[&str],
    ) -> Result<(), EngineError> {
        if required_exes.is_empty() {
            return Err(EngineError::Runtime(
                "at least one required executable must be specified".into(),
            ));
        }

        let parent = target_dir.parent().ok_or_else(|| {
            EngineError::Runtime(format!("invalid target runtime directory {target_dir:?}"))
        })?;
        fs::create_dir_all(parent)?;

        let parent_tag = parent
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "rt".into());
        let staging_outer = parent.join(format!(".velox-extract-staging-{parent_tag}"));
        if staging_outer.exists() {
            fs::remove_dir_all(&staging_outer)?;
        }

        let extract_result = (|| -> Result<PathBuf, EngineError> {
            let file = File::open(archive_path)?;
            let mut archive = zip::ZipArchive::new(file)
                .map_err(|e| EngineError::Runtime(format!("invalid zip archive: {e}")))?;

            fs::create_dir_all(&staging_outer)?;

            for idx in 0..archive.len() {
                let mut entry = archive
                    .by_index(idx)
                    .map_err(|e| EngineError::Runtime(format!("corrupt zip entry: {e}")))?;
                let Some(rel_path) = entry.enclosed_name() else {
                    return Err(EngineError::Runtime(
                        "zip entry attempted directory traversal".into(),
                    ));
                };
                let out_path = staging_outer.join(rel_path);
                if entry.is_dir() {
                    fs::create_dir_all(&out_path)?;
                } else {
                    if let Some(p) = out_path.parent() {
                        fs::create_dir_all(p)?;
                    }
                    let mut outfile = File::create(&out_path)?;
                    io::copy(&mut entry, &mut outfile)?;
                }
            }

            let effective_root = unwrap_single_top_folder(&staging_outer)?;
            let found_any = required_exes
                .iter()
                .any(|rel| effective_root.join(rel).is_file());
            if !found_any {
                return Err(EngineError::Runtime(format!(
                    "extracted archive missing required binary (expected one of {required_exes:?})"
                )));
            }
            Ok(effective_root)
        })();

        let effective_root = match extract_result {
            Ok(root) => root,
            Err(err) => {
                let _ = fs::remove_dir_all(&staging_outer);
                return Err(err);
            }
        };

        let backup_dir = parent.join(format!(".velox-prev-runtime-{parent_tag}"));
        if backup_dir.exists() {
            let _ = fs::remove_dir_all(&backup_dir);
        }
        if target_dir.exists() {
            fs::rename(target_dir, &backup_dir)?;
        }

        if let Err(err) = fs::rename(&effective_root, target_dir) {
            if backup_dir.exists() {
                let _ = fs::rename(&backup_dir, target_dir);
            }
            let _ = fs::remove_dir_all(&staging_outer);
            return Err(EngineError::Io(err));
        }

        let _ = fs::remove_dir_all(&backup_dir);
        if staging_outer.exists() {
            let _ = fs::remove_dir_all(&staging_outer);
        }
        Ok(())
    }

    pub async fn download_and_install(
        kind: RuntimeKind,
        paths: &VeloxPaths,
        progress_tx: watch::Sender<Option<DownloadProgress>>,
    ) -> Result<(), EngineError> {
        let (url, target_dir, required_exes, slug): (
            String,
            PathBuf,
            &'static [&'static str],
            &'static str,
        ) = match kind {
            RuntimeKind::Php => (
                std::env::var("VELOX_PHP_ZIP_URL")
                    .unwrap_or_else(|_| DEFAULT_PHP_WIN64_ZIP_URL.to_string()),
                paths.bin_php.clone(),
                &["php-cgi.exe"],
                "php",
            ),
            RuntimeKind::MariaDb => (
                std::env::var("VELOX_MARIADB_ZIP_URL")
                    .unwrap_or_else(|_| DEFAULT_MARIADB_WIN64_ZIP_URL.to_string()),
                paths.bin_mariadb.clone(),
                &["bin/mysqld.exe", "bin/mariadbd.exe"],
                "mariadb",
            ),
        };

        let bin_base = paths.root.join("bin");
        fs::create_dir_all(&bin_base)?;
        let part_path = bin_base.join(format!("{slug}.zip.part"));
        let zip_path = bin_base.join(format!("{slug}.zip"));
        let _ = fs::remove_file(&part_path);

        let result: Result<(), EngineError> = async {
            let mut client_builder =
                reqwest::Client::builder().connect_timeout(Duration::from_secs(20));
            if let Ok(ca_file) = std::env::var("SSL_CERT_FILE") {
                if let Ok(pem) = fs::read(&ca_file) {
                    if let Ok(cert) = reqwest::Certificate::from_pem(&pem) {
                        client_builder = client_builder.add_root_certificate(cert);
                    }
                }
            }
            let client = client_builder
                .build()
                .map_err(|e| EngineError::Runtime(format!("HTTP client init failed: {e}")))?;

            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| EngineError::Runtime(format!("download failed for {url}: {e}")))?;

            if !resp.status().is_success() {
                return Err(EngineError::Runtime(format!(
                    "download returned HTTP {} for {url}",
                    resp.status()
                )));
            }

            let total_bytes = resp.content_length();
            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes: 0,
                total_bytes,
                phase: BootstrapPhase::Downloading,
            }));

            let mut file = tokio::fs::File::create(&part_path).await?;
            let mut downloaded_bytes: u64 = 0;
            let mut stream = resp.bytes_stream();

            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|e| {
                    EngineError::Runtime(format!("network stream interrupted: {e}"))
                })?;
                file.write_all(&bytes).await?;
                downloaded_bytes += bytes.len() as u64;
                let _ = progress_tx.send(Some(DownloadProgress {
                    kind,
                    downloaded_bytes,
                    total_bytes,
                    phase: BootstrapPhase::Downloading,
                }));
            }
            file.flush().await?;
            file.sync_all().await?;
            drop(file);

            let _ = fs::remove_file(&zip_path);
            fs::rename(&part_path, &zip_path)?;

            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes,
                total_bytes,
                phase: BootstrapPhase::Extracting,
            }));

            let zip_for_extract = zip_path.clone();
            tokio::task::spawn_blocking(move || {
                Self::install_from_zip_atomic(&zip_for_extract, &target_dir, required_exes)
            })
            .await
            .map_err(|e| EngineError::Runtime(format!("extract task panicked: {e}")))??;

            let _ = fs::remove_file(&zip_path);
            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes,
                total_bytes,
                phase: BootstrapPhase::Complete,
            }));
            Ok(())
        }
        .await;

        if let Err(ref err) = result {
            let _ = fs::remove_file(&part_path);
            let _ = fs::remove_file(&zip_path);
            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes: 0,
                total_bytes: None,
                phase: BootstrapPhase::Failed(err.to_string()),
            }));
        }

        result
    }

    pub fn list_php_versions(paths: &VeloxPaths, active_version: &str) -> Vec<PhpVersionSlot> {
        SUPPORTED_PHP_VERSIONS
            .iter()
            .map(|(ver, _)| {
                let dir = paths.php_version_dir(ver);
                PhpVersionSlot {
                    version: (*ver).to_string(),
                    installed: dir.join("php-cgi.exe").is_file(),
                    active: *ver == active_version,
                }
            })
            .collect()
    }

    pub async fn download_and_install_php_version(
        paths: &VeloxPaths,
        version: &str,
        progress_tx: watch::Sender<Option<DownloadProgress>>,
    ) -> Result<(), EngineError> {
        let (_, default_url) = SUPPORTED_PHP_VERSIONS
            .iter()
            .find(|(v, _)| *v == version)
            .ok_or_else(|| {
                EngineError::Runtime(format!(
                    "Versi PHP `{version}` tidak didukung (pilih 8.1, 8.2, 8.3, atau 8.4)."
                ))
            })?;

        let url = (*default_url).to_string();
        let target_dir = if version == "8.3" {
            paths.bin_php.clone()
        } else {
            paths.root.join("bin").join("php").join(version)
        };
        let slug = format!("php-{version}");
        let kind = RuntimeKind::Php;

        let bin_base = paths.root.join("bin");
        fs::create_dir_all(&bin_base)?;
        let part_path = bin_base.join(format!("{slug}.zip.part"));
        let zip_path = bin_base.join(format!("{slug}.zip"));
        let _ = fs::remove_file(&part_path);

        let result: Result<(), EngineError> = async {
            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| EngineError::Runtime(format!("HTTP client init failed: {e}")))?;

            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| EngineError::Runtime(format!("download failed for {url}: {e}")))?;

            if !resp.status().is_success() {
                return Err(EngineError::Runtime(format!(
                    "download returned HTTP {} for {url}",
                    resp.status()
                )));
            }

            let total_bytes = resp.content_length();
            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes: 0,
                total_bytes,
                phase: BootstrapPhase::Downloading,
            }));

            let mut file = tokio::fs::File::create(&part_path).await?;
            let mut downloaded_bytes: u64 = 0;
            let mut stream = resp.bytes_stream();

            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|e| {
                    EngineError::Runtime(format!("network stream interrupted: {e}"))
                })?;
                file.write_all(&bytes).await?;
                downloaded_bytes += bytes.len() as u64;
                let _ = progress_tx.send(Some(DownloadProgress {
                    kind,
                    downloaded_bytes,
                    total_bytes,
                    phase: BootstrapPhase::Downloading,
                }));
            }
            file.flush().await?;
            file.sync_all().await?;
            drop(file);

            if let Some(expected) = total_bytes {
                if downloaded_bytes != expected {
                    return Err(EngineError::Runtime(format!(
                        "incomplete download: got {downloaded_bytes} of {expected} bytes"
                    )));
                }
            }

            let _ = fs::remove_file(&zip_path);
            fs::rename(&part_path, &zip_path)?;

            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes,
                total_bytes,
                phase: BootstrapPhase::Extracting,
            }));

            let zip_for_extract = zip_path.clone();
            tokio::task::spawn_blocking(move || {
                Self::install_from_zip_atomic(&zip_for_extract, &target_dir, &["php-cgi.exe"])
            })
            .await
            .map_err(|e| EngineError::Runtime(format!("extract task panicked: {e}")))??;

            let _ = fs::remove_file(&zip_path);
            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes,
                total_bytes,
                phase: BootstrapPhase::Complete,
            }));
            Ok(())
        }
        .await;

        if let Err(ref err) = result {
            let _ = fs::remove_file(&part_path);
            let _ = fs::remove_file(&zip_path);
            let _ = progress_tx.send(Some(DownloadProgress {
                kind,
                downloaded_bytes: 0,
                total_bytes: None,
                phase: BootstrapPhase::Failed(err.to_string()),
            }));
        }

        result
    }
}

fn unwrap_single_top_folder(staging_outer: &Path) -> Result<PathBuf, EngineError> {
    let entries: Vec<fs::DirEntry> = fs::read_dir(staging_outer)?.collect::<Result<_, _>>()?;
    if entries.len() == 1 && entries[0].file_type()?.is_dir() {
        Ok(entries[0].path())
    } else {
        Ok(staging_outer.to_path_buf())
    }
}

fn normalize_ini_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub struct ConfigTemplates;

impl ConfigTemplates {
    /// Stores Velox's managed `my.ini` in `config_dir` outside `data_mariadb` so
    /// first-run `mariadb-install-db.exe` sees a genuinely empty `datadir` and never overwrites Velox settings.
    pub fn my_ini_path(paths: &VeloxPaths) -> PathBuf {
        paths.config_dir.join("mariadb-my.ini")
    }

    pub fn render_my_ini(paths: &VeloxPaths, port: u16) -> String {
        let basedir = normalize_ini_path(&paths.bin_mariadb);
        let datadir = normalize_ini_path(&paths.data_mariadb);
        let pidfile = normalize_ini_path(&paths.data_mariadb.join("mysqld.pid"));

        format!(
            "[mysqld]\n\
             port={port}\n\
             bind-address=127.0.0.1\n\
             basedir=\"{basedir}\"\n\
             datadir=\"{datadir}\"\n\
             pid-file=\"{pidfile}\"\n\
             character-set-server=utf8mb4\n\
             collation-server=utf8mb4_unicode_ci\n\
             innodb_flush_log_at_trx_commit=1\n\
             skip-name-resolve\n\
             \n\
             [client]\n\
             port={port}\n\
             default-character-set=utf8mb4\n"
        )
    }

    pub fn render_php_ini(paths: &VeloxPaths, mariadb_port: u16) -> String {
        let ext_dir = normalize_ini_path(&paths.bin_php.join("ext"));
        let err_log = normalize_ini_path(&paths.logs_dir.join("php-error.log"));

        format!(
            "[PHP]\n\
             engine = On\n\
             short_open_tag = Off\n\
             memory_limit = 512M\n\
             max_execution_time = 120\n\
             upload_max_filesize = 64M\n\
             post_max_size = 64M\n\
             display_errors = On\n\
             log_errors = On\n\
             error_log = \"{err_log}\"\n\
             extension_dir = \"{ext_dir}\"\n\
             mysqli.default_port = {mariadb_port}\n\
             extension=curl\n\
             extension=fileinfo\n\
             extension=gd\n\
             extension=mbstring\n\
             extension=mysqli\n\
             extension=openssl\n\
             extension=pdo_mysql\n\
             extension=zip\n\
             cgi.force_redirect = 0\n\
             cgi.fix_pathinfo = 1\n"
        )
    }

    /// Creates `mariadb-my.ini` if missing, or updates only Velox-managed port/path directives
    /// while preserving any user edits made via the Control Panel `Config` button.
    pub fn ensure_or_patch_my_ini(paths: &VeloxPaths, port: u16) -> Result<PathBuf, EngineError> {
        fs::create_dir_all(&paths.config_dir)?;
        let ini_path = Self::my_ini_path(paths);
        let body = if ini_path.is_file() {
            let existing = fs::read_to_string(&ini_path)?;
            let basedir = format!("\"{}\"", normalize_ini_path(&paths.bin_mariadb));
            let datadir = format!("\"{}\"", normalize_ini_path(&paths.data_mariadb));
            let pidfile = format!(
                "\"{}\"",
                normalize_ini_path(&paths.data_mariadb.join("mysqld.pid"))
            );
            let port_str = port.to_string();
            patch_ini_keys(
                &existing,
                &[
                    ("port", &port_str, false),
                    ("basedir", &basedir, false),
                    ("datadir", &datadir, false),
                    ("pid-file", &pidfile, false),
                ],
            )
        } else {
            Self::render_my_ini(paths, port)
        };
        write_synced(&ini_path, body.as_bytes())?;
        Ok(ini_path)
    }

    /// Creates `php.ini` if missing, or updates portable path directives and `mysqli.default_port`
    /// while preserving all custom extensions and tuning saved by the user.
    pub fn ensure_or_patch_php_ini(
        paths: &VeloxPaths,
        mariadb_port: u16,
    ) -> Result<PathBuf, EngineError> {
        Self::ensure_or_patch_php_ini_for(paths, &paths.bin_php, mariadb_port)
    }

    pub fn ensure_or_patch_php_ini_for(
        paths: &VeloxPaths,
        php_dir: &Path,
        mariadb_port: u16,
    ) -> Result<PathBuf, EngineError> {
        fs::create_dir_all(php_dir)?;
        fs::create_dir_all(&paths.logs_dir)?;
        let ini_path = php_dir.join("php.ini");
        let port_str = mariadb_port.to_string();
        let ext_dir = format!("\"{}\"", normalize_ini_path(&php_dir.join("ext")));
        let err_log = format!(
            "\"{}\"",
            normalize_ini_path(&paths.logs_dir.join("php-error.log"))
        );
        let body = if ini_path.is_file() {
            let existing = fs::read_to_string(&ini_path)?;
            let patched = patch_ini_keys(
                &existing,
                &[
                    ("error_log", &err_log, true),
                    ("extension_dir", &ext_dir, true),
                    ("mysqli.default_port", &port_str, true),
                ],
            );
            ensure_php_ini_key(&patched, "mysqli.default_port", &port_str)
        } else {
            let mut rendered = Self::render_php_ini(paths, mariadb_port);
            rendered = patch_ini_keys(
                &rendered,
                &[
                    ("error_log", &err_log, true),
                    ("extension_dir", &ext_dir, true),
                    ("mysqli.default_port", &port_str, true),
                ],
            );
            rendered
        };
        write_synced(&ini_path, body.as_bytes())?;
        Ok(ini_path)
    }
}

fn ensure_php_ini_key(ini: &str, target_key: &str, value: &str) -> String {
    let exists = ini.lines().any(|line| {
        let trimmed = line.trim_start();
        if trimmed.is_empty()
            || trimmed.starts_with(';')
            || trimmed.starts_with('#')
            || trimmed.starts_with('[')
        {
            return false;
        }
        trimmed
            .split_once('=')
            .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(target_key))
    });
    if exists {
        return ini.to_string();
    }

    let directive = format!("{target_key} = {value}\n");
    let mut out = String::with_capacity(ini.len() + directive.len());
    let mut inserted = false;
    for line in ini.lines() {
        out.push_str(line);
        out.push('\n');
        if !inserted && line.trim().eq_ignore_ascii_case("[PHP]") {
            out.push_str(&directive);
            inserted = true;
        }
    }
    if !inserted {
        return format!("{directive}{out}");
    }
    out
}

fn patch_ini_keys(existing: &str, overrides: &[(&str, &str, bool)]) -> String {
    let mut out = String::with_capacity(existing.len() + 64);
    for line in existing.lines() {
        let trimmed = line.trim_start();
        let replaced = if trimmed.is_empty()
            || trimmed.starts_with(';')
            || trimmed.starts_with('#')
            || trimmed.starts_with('[')
        {
            None
        } else if let Some((raw_key, _)) = trimmed.split_once('=') {
            let key = raw_key.trim();
            overrides
                .iter()
                .find(|(k, _, _)| key.eq_ignore_ascii_case(k))
                .map(|(k, val, spaced)| {
                    if *spaced {
                        format!("{k} = {val}")
                    } else {
                        format!("{k}={val}")
                    }
                })
        } else {
            None
        };

        match replaced {
            Some(new_line) => out.push_str(&new_line),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    let mut f = File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

pub struct MariaDbManager;

impl MariaDbManager {
    pub fn clean_stale_pid(
        datadir: &Path,
        is_live_mysqld: impl Fn(u32) -> bool,
    ) -> Result<(), EngineError> {
        let pid_file = datadir.join("mysqld.pid");
        let content = match fs::read_to_string(&pid_file) {
            Ok(c) => c,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(EngineError::Io(e)),
        };

        if let Ok(pid) = content.trim().parse::<u32>() {
            if pid > 0 && is_live_mysqld(pid) {
                return Err(EngineError::Runtime(format!(
                    "MariaDB datadir is locked by an already-running mysqld process (PID {pid})"
                )));
            }
        }

        fs::remove_file(&pid_file)?;
        Ok(())
    }

    pub fn resolve_binary(bin_mariadb: &Path, names: &[&str]) -> Option<PathBuf> {
        for name in names {
            let in_bin = bin_mariadb.join("bin").join(name);
            if in_bin.is_file() {
                return Some(in_bin);
            }
            let direct = bin_mariadb.join(name);
            if direct.is_file() {
                return Some(direct);
            }
        }
        None
    }

    pub async fn start(
        &self,
        supervisor: &JobSupervisor,
        paths: &VeloxPaths,
        port: u16,
    ) -> Result<u32, EngineError> {
        let mysqld = Self::resolve_binary(&paths.bin_mariadb, &["mariadbd.exe", "mysqld.exe"])
            .ok_or_else(|| {
                EngineError::Runtime(
                    "MariaDB binary (mariadbd.exe / mysqld.exe) is not installed yet".into(),
                )
            })?;

        fs::create_dir_all(&paths.data_mariadb)?;
        fs::create_dir_all(&paths.config_dir)?;
        Self::clean_stale_pid(&paths.data_mariadb, is_live_mysqld_process)?;

        let my_ini_path = ConfigTemplates::my_ini_path(paths);

        if !paths.data_mariadb.join("mysql").is_dir() {
            initialize_mariadb_datadir(paths, &mysqld, &my_ini_path, port, supervisor).await?;
        }

        // Preserve user my.ini customizations while keeping managed port/paths up to date.
        let my_ini_path = ConfigTemplates::ensure_or_patch_my_ini(paths, port)?;

        let mut cmd = Command::new(&mysqld);
        cmd.arg(format!("--defaults-file={}", my_ini_path.display()))
            .arg("--console");

        supervisor.spawn_managed(ServiceId::MariaDb, cmd).await
    }

    pub async fn shutdown_graceful(
        &self,
        supervisor: &JobSupervisor,
        paths: &VeloxPaths,
        port: u16,
    ) -> Result<(), EngineError> {
        let _ = self
            .shutdown_graceful_checked(supervisor, paths, port)
            .await?;
        Ok(())
    }

    pub async fn shutdown_graceful_checked(
        &self,
        supervisor: &JobSupervisor,
        paths: &VeloxPaths,
        port: u16,
    ) -> Result<bool, EngineError> {
        if !supervisor.is_service_active(&ServiceId::MariaDb) {
            return Ok(false);
        }

        let mut invoked_admin = false;
        if let Some(admin_exe) =
            Self::resolve_binary(&paths.bin_mariadb, &["mariadb-admin.exe", "mysqladmin.exe"])
        {
            invoked_admin = true;
            let mut cmd = Command::new(admin_exe);
            cmd.creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .args([
                    "-u",
                    "root",
                    "--protocol=tcp",
                    "--host=127.0.0.1",
                    &format!("--port={port}"),
                    "shutdown",
                ]);

            if let Ok(mut child) = cmd.spawn() {
                let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
            }
        }

        let result = supervisor
            .wait_for_exit_or_kill(&ServiceId::MariaDb, Duration::from_secs(10))
            .await;
        let _ = Self::clean_stale_pid(&paths.data_mariadb, is_live_mysqld_process);
        result.map(|()| invoked_admin)
    }
}

fn is_live_mysqld_process(pid: u32) -> bool {
    let target = Pid::from_u32(pid);
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(target)
        .map(|p| {
            let n = p.name().to_string_lossy().to_ascii_lowercase();
            n.contains("mysqld") || n.contains("mariadbd")
        })
        .unwrap_or(false)
}

async fn initialize_mariadb_datadir(
    paths: &VeloxPaths,
    mysqld: &Path,
    my_ini_path: &Path,
    port: u16,
    supervisor: &JobSupervisor,
) -> Result<(), EngineError> {
    // Remove any stale my.ini inside datadir if left over from an earlier incomplete attempt.
    let stray_ini = paths.data_mariadb.join("my.ini");
    if stray_ini.is_file() {
        let _ = fs::remove_file(&stray_ini);
    }

    if let Some(install_db) = MariaDbManager::resolve_binary(
        &paths.bin_mariadb,
        &["mariadb-install-db.exe", "mysql_install_db.exe"],
    ) {
        let output = Command::new(&install_db)
            .creation_flags(CREATE_NO_WINDOW)
            .arg(format!("--datadir={}", paths.data_mariadb.display()))
            .arg(format!("--port={port}"))
            .output()
            .await?;

        let stderr_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !stderr_text.is_empty() {
            supervisor.push_log(LogEntry::now(ServiceId::MariaDb, true, stderr_text.clone()));
        }
        if !output.status.success() {
            return Err(EngineError::Runtime(format!(
                "mariadb-install-db failed ({}): {}",
                output.status, stderr_text
            )));
        }
        return Ok(());
    }

    // Fallback exclusively for manually provided Oracle MySQL binaries that lack mariadb-install-db.exe.
    let _ = ConfigTemplates::ensure_or_patch_my_ini(paths, port)?;

    let output = Command::new(mysqld)
        .creation_flags(CREATE_NO_WINDOW)
        .arg(format!("--defaults-file={}", my_ini_path.display()))
        .arg("--initialize-insecure")
        .output()
        .await?;

    if !output.status.success() {
        let stderr_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(EngineError::Runtime(format!(
            "Database data directory initialization failed ({}): {}",
            output.status, stderr_text
        )));
    }
    Ok(())
}

pub async fn start_php_fastcgi(
    supervisor: &JobSupervisor,
    paths: &VeloxPaths,
    port: u16,
    mariadb_port: u16,
) -> Result<u32, EngineError> {
    start_php_fastcgi_in(supervisor, paths, &paths.bin_php, port, mariadb_port).await
}

pub async fn start_php_fastcgi_in(
    supervisor: &JobSupervisor,
    paths: &VeloxPaths,
    php_dir: &Path,
    port: u16,
    mariadb_port: u16,
) -> Result<u32, EngineError> {
    let php_cgi = php_dir.join("php-cgi.exe");
    if !php_cgi.is_file() {
        return Err(EngineError::Runtime(
            "PHP binary (php-cgi.exe) is not installed yet".into(),
        ));
    }

    let php_ini_path = ConfigTemplates::ensure_or_patch_php_ini_for(paths, php_dir, mariadb_port)?;

    let mut cmd = Command::new(php_cgi);
    cmd.env("PHP_FCGI_MAX_REQUESTS", "0")
        .arg("-b")
        .arg(format!("127.0.0.1:{port}"))
        .arg("-c")
        .arg(&php_ini_path);

    supervisor.push_log(LogEntry::now(
        ServiceId::PhpFastCgi,
        false,
        format!("Starting PHP FastCGI on 127.0.0.1:{port} ({})", php_dir.display()),
    ));
    supervisor.spawn_managed(ServiceId::PhpFastCgi, cmd).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use zip::write::SimpleFileOptions;

    #[test]
    fn renders_quoted_forward_slash_paths_for_spaces_and_unicode() {
        let tmp = tempfile::tempdir().unwrap();
        let spaced = tmp.path().join("Folder Kuliah Rizky").join("データ");
        let paths = VeloxPaths::resolve(&spaced, &spaced);

        let my_ini = ConfigTemplates::render_my_ini(&paths, 3307);
        assert!(my_ini.contains("port=3307"));
        assert!(my_ini.contains("datadir=\""));
        assert!(
            !my_ini.contains('\\'),
            "MariaDB my.ini must use forward slashes to avoid escape bugs"
        );

        let php_ini = ConfigTemplates::render_php_ini(&paths, 3307);
        assert!(php_ini.contains("extension_dir = \""));
        assert!(php_ini.contains("mysqli.default_port = 3307"));
        assert!(!php_ini.contains('\\'));
    }

    #[test]
    fn preserves_user_edits_in_php_ini_and_my_ini_while_updating_ports_and_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        paths.ensure_dirs().unwrap();

        let php_ini_path = ConfigTemplates::ensure_or_patch_php_ini(&paths, 3306).unwrap();
        let mut custom_php = std::fs::read_to_string(&php_ini_path).unwrap();
        custom_php = custom_php.replace("upload_max_filesize = 64M", "upload_max_filesize = 256M");
        custom_php.push_str("extension=intl\n");
        std::fs::write(&php_ini_path, custom_php).unwrap();

        ConfigTemplates::ensure_or_patch_php_ini(&paths, 3308).unwrap();
        let patched_php = std::fs::read_to_string(&php_ini_path).unwrap();
        assert!(patched_php.contains("upload_max_filesize = 256M"));
        assert!(patched_php.contains("extension=intl"));
        assert!(patched_php.contains("mysqli.default_port = 3308"));

        let my_ini_path = ConfigTemplates::ensure_or_patch_my_ini(&paths, 3306).unwrap();
        let mut custom_my = std::fs::read_to_string(&my_ini_path).unwrap();
        custom_my.push_str("max_connections=350\n");
        std::fs::write(&my_ini_path, custom_my).unwrap();

        ConfigTemplates::ensure_or_patch_my_ini(&paths, 3308).unwrap();
        let patched_my = std::fs::read_to_string(&my_ini_path).unwrap();
        assert!(patched_my.contains("port=3308"));
        assert!(!patched_my.contains("port=3306"));
        assert!(patched_my.contains("max_connections=350"));
    }

    #[test]
    fn cleans_dead_mysqld_pid_but_errors_on_live_mysqld_pid() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("mysqld.pid");
        std::fs::write(&pid_file, "99999\n").unwrap();

        MariaDbManager::clean_stale_pid(dir.path(), |_| false).unwrap();
        assert!(!pid_file.exists());

        std::fs::write(&pid_file, "4242\n").unwrap();
        let err = MariaDbManager::clean_stale_pid(dir.path(), |pid| pid == 4242);
        assert!(err.is_err());
        assert!(pid_file.exists());
    }

    #[test]
    fn rejects_corrupt_or_incomplete_zip_without_polluting_target_dir() {
        let dir = tempfile::tempdir().unwrap();
        let bad_zip = dir.path().join("corrupt.zip");
        std::fs::write(&bad_zip, b"not a zip").unwrap();
        let target = dir.path().join("bin").join("php").join("current");

        assert!(RuntimeBootstrapper::install_from_zip_atomic(
            &bad_zip,
            &target,
            &["php-cgi.exe"]
        )
        .is_err());
        assert!(!target.exists());
    }

    #[test]
    fn flattens_single_wrapper_folder_when_extracting_valid_runtime_zip() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("mariadb.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zip.start_file("mariadb-11.4.4-winx64/bin/mysqld.exe", opts)
                .unwrap();
            zip.write_all(b"MZ-fake-mysqld").unwrap();
            zip.start_file("mariadb-11.4.4-winx64/bin/mysqladmin.exe", opts)
                .unwrap();
            zip.write_all(b"MZ-fake-admin").unwrap();
            zip.finish().unwrap();
        }

        let target = dir.path().join("bin").join("mariadb").join("current");
        RuntimeBootstrapper::install_from_zip_atomic(&zip_path, &target, &["bin/mysqld.exe"])
            .unwrap();
        assert!(target.join("bin/mysqld.exe").is_file());
        assert!(target.join("bin/mysqladmin.exe").is_file());
    }

    #[test]
    fn accepts_mariadbd_exe_as_valid_mariadb_binary_in_zip() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("mariadb11.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zip.start_file("mariadb-11.4.4-winx64/bin/mariadbd.exe", opts)
                .unwrap();
            zip.write_all(b"MZ-fake-mariadbd").unwrap();
            zip.finish().unwrap();
        }

        let target = dir.path().join("bin").join("mariadb").join("current");
        RuntimeBootstrapper::install_from_zip_atomic(
            &zip_path,
            &target,
            &["bin/mysqld.exe", "bin/mariadbd.exe"],
        )
        .unwrap();
        assert!(target.join("bin/mariadbd.exe").is_file());
    }

    #[test]
    fn stores_my_ini_outside_datadir_so_fresh_datadir_stays_empty_for_install_db() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        let ini_path = ConfigTemplates::my_ini_path(&paths);
        assert!(
            !ini_path.starts_with(&paths.data_mariadb),
            "my.ini must not live inside data_mariadb or mariadb-install-db fails on non-empty dir: {ini_path:?}"
        );
    }

    #[tokio::test]
    async fn shutdown_graceful_skips_admin_command_when_mariadb_not_managed() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        paths.ensure_dirs().unwrap();
        let bin_dir = paths.bin_mariadb.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::write(
            bin_dir.join("mariadb-admin.exe"),
            b"not-a-valid-pe-if-spawned",
        )
        .unwrap();

        let hub = Arc::new(crate::log_hub::LogHub::new(32));
        let sup = JobSupervisor::new(hub).unwrap();
        let ran_admin = MariaDbManager
            .shutdown_graceful_checked(&sup, &paths, 3306)
            .await
            .unwrap();
        assert!(
            !ran_admin,
            "shutdown_graceful must NOT run mariadb-admin shutdown when Velox MariaDB is not active"
        );
    }
}
