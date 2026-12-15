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
        required_exe: &str,
    ) -> Result<(), EngineError> {
        let parent = target_dir.parent().ok_or_else(|| {
            EngineError::Runtime(format!("invalid target runtime directory {target_dir:?}"))
        })?;
        fs::create_dir_all(parent)?;

        let staging_outer = parent.join(".velox-extract-staging");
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
            let expected_bin = effective_root.join(required_exe);
            if !expected_bin.is_file() {
                return Err(EngineError::Runtime(format!(
                    "extracted archive missing required binary {required_exe}"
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

        let backup_dir = parent.join(".velox-prev-runtime");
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
        let (url, target_dir, required_exe, slug) = match kind {
            RuntimeKind::Php => (
                std::env::var("VELOX_PHP_ZIP_URL")
                    .unwrap_or_else(|_| DEFAULT_PHP_WIN64_ZIP_URL.to_string()),
                paths.bin_php.clone(),
                "php-cgi.exe",
                "php",
            ),
            RuntimeKind::MariaDb => (
                std::env::var("VELOX_MARIADB_ZIP_URL")
                    .unwrap_or_else(|_| DEFAULT_MARIADB_WIN64_ZIP_URL.to_string()),
                paths.bin_mariadb.clone(),
                "bin/mysqld.exe",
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
                Self::install_from_zip_atomic(&zip_for_extract, &target_dir, required_exe)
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

    pub fn render_php_ini(paths: &VeloxPaths) -> String {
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
        let mysqld = Self::resolve_binary(&paths.bin_mariadb, &["mysqld.exe", "mariadbd.exe"])
            .ok_or_else(|| {
                EngineError::Runtime("MariaDB binary (mysqld.exe) is not installed yet".into())
            })?;

        fs::create_dir_all(&paths.data_mariadb)?;
        Self::clean_stale_pid(&paths.data_mariadb, is_live_mysqld_process)?;

        let my_ini_path = paths.data_mariadb.join("my.ini");
        let my_ini_body = ConfigTemplates::render_my_ini(paths, port);
        {
            let mut f = File::create(&my_ini_path)?;
            f.write_all(my_ini_body.as_bytes())?;
            f.sync_all()?;
        }

        if !paths.data_mariadb.join("mysql").is_dir() {
            initialize_mariadb_datadir(paths, &mysqld, &my_ini_path).await?;
        }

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
        if let Some(admin_exe) =
            Self::resolve_binary(&paths.bin_mariadb, &["mariadb-admin.exe", "mysqladmin.exe"])
        {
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
                let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
            }
        }

        let result = supervisor
            .stop_service(&ServiceId::MariaDb, Duration::from_secs(10))
            .await;
        let _ = Self::clean_stale_pid(&paths.data_mariadb, is_live_mysqld_process);
        result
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
) -> Result<(), EngineError> {
    if let Some(install_db) = MariaDbManager::resolve_binary(
        &paths.bin_mariadb,
        &["mariadb-install-db.exe", "mysql_install_db.exe"],
    ) {
        let status = Command::new(install_db)
            .creation_flags(CREATE_NO_WINDOW)
            .arg(format!("--datadir={}", paths.data_mariadb.display()))
            .status()
            .await?;
        if status.success() {
            return Ok(());
        }
    }

    let status = Command::new(mysqld)
        .creation_flags(CREATE_NO_WINDOW)
        .arg(format!("--defaults-file={}", my_ini_path.display()))
        .arg("--initialize-insecure")
        .status()
        .await?;

    if !status.success() {
        return Err(EngineError::Runtime(format!(
            "MariaDB data directory initialization failed with {status}"
        )));
    }
    Ok(())
}

pub async fn start_php_fastcgi(
    supervisor: &JobSupervisor,
    paths: &VeloxPaths,
    port: u16,
) -> Result<u32, EngineError> {
    let php_cgi = paths.bin_php.join("php-cgi.exe");
    if !php_cgi.is_file() {
        return Err(EngineError::Runtime(
            "PHP binary (php-cgi.exe) is not installed yet".into(),
        ));
    }

    fs::create_dir_all(&paths.logs_dir)?;
    let php_ini_path = paths.bin_php.join("php.ini");
    let php_ini_body = ConfigTemplates::render_php_ini(paths);
    {
        let mut f = File::create(&php_ini_path)?;
        f.write_all(php_ini_body.as_bytes())?;
        f.sync_all()?;
    }

    let mut cmd = Command::new(php_cgi);
    cmd.env("PHP_FCGI_MAX_REQUESTS", "0")
        .arg("-b")
        .arg(format!("127.0.0.1:{port}"))
        .arg("-c")
        .arg(&php_ini_path);

    supervisor
        .log_info(
            ServiceId::PhpFastCgi,
            format!("Starting PHP FastCGI on 127.0.0.1:{port}"),
        );
    supervisor.spawn_managed(ServiceId::PhpFastCgi, cmd).await
}

trait SupervisorLogExt {
    fn log_info(&self, id: ServiceId, msg: String);
}

impl SupervisorLogExt for JobSupervisor {
    fn log_info(&self, id: ServiceId, msg: String) {
        self.push_log(LogEntry::now(id, false, msg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

        let php_ini = ConfigTemplates::render_php_ini(&paths);
        assert!(php_ini.contains("extension_dir = \""));
        assert!(!php_ini.contains('\\'));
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

        assert!(
            RuntimeBootstrapper::install_from_zip_atomic(&bad_zip, &target, "php-cgi.exe").is_err()
        );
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
        RuntimeBootstrapper::install_from_zip_atomic(&zip_path, &target, "bin/mysqld.exe")
            .unwrap();
        assert!(target.join("bin/mysqld.exe").is_file());
        assert!(target.join("bin/mysqladmin.exe").is_file());
    }
}
