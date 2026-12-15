pub mod config;
pub mod error;
pub mod fastcgi;
pub mod ipc;
pub mod log_hub;
pub mod port_doctor;
pub mod runtimes;
pub mod supervisor;
pub mod web_server;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use config::{AppSettings, ConfigStore, ThemeMode, VeloxPaths};
use error::EngineError;
use log_hub::{LogHub, ServiceId};
use port_doctor::{PortDoctor, PortStatus};
use runtimes::{
    start_php_fastcgi, DownloadProgress, MariaDbManager, RuntimeBootstrapper, RuntimeKind,
};
use supervisor::{JobSupervisor, ServiceState};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::{watch, Mutex};

pub struct VeloxEngine {
    pub paths: VeloxPaths,
    pub settings: RwLock<AppSettings>,
    pub log_hub: Arc<LogHub>,
    pub supervisor: JobSupervisor,
    pub mariadb: MariaDbManager,
    pub bootstrap_progress_tx: watch::Sender<Option<DownloadProgress>>,
    pub bootstrap_progress_rx: watch::Receiver<Option<DownloadProgress>>,
    lifecycle_lock: Mutex<()>,
    install_lock: Mutex<()>,
    installing_flag: AtomicBool,
    active_mariadb_port: RwLock<Option<u16>>,
}

struct AtomicFlagReset<'a>(&'a AtomicBool);

impl Drop for AtomicFlagReset<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl VeloxEngine {
    pub fn new(paths: VeloxPaths) -> Result<Arc<Self>, EngineError> {
        paths.ensure_dirs()?;
        let settings = ConfigStore::load_or_recover(&paths.config_dir)?;
        let log_hub = Arc::new(LogHub::new(500));
        let supervisor = JobSupervisor::new(log_hub.clone())?;
        let (bootstrap_progress_tx, bootstrap_progress_rx) = watch::channel(None);
        Ok(Arc::new(Self {
            paths,
            settings: RwLock::new(settings),
            log_hub,
            supervisor,
            mariadb: MariaDbManager,
            bootstrap_progress_tx,
            bootstrap_progress_rx,
            lifecycle_lock: Mutex::new(()),
            install_lock: Mutex::new(()),
            installing_flag: AtomicBool::new(false),
            active_mariadb_port: RwLock::new(None),
        }))
    }

    pub fn is_runtime_installed(&self, kind: RuntimeKind) -> bool {
        match kind {
            RuntimeKind::Php => self.paths.bin_php.join("php-cgi.exe").is_file(),
            RuntimeKind::MariaDb => MariaDbManager::resolve_binary(
                &self.paths.bin_mariadb,
                &["mariadbd.exe", "mysqld.exe"],
            )
            .is_some(),
        }
    }

    pub fn is_install_in_progress(&self) -> bool {
        self.installing_flag.load(Ordering::SeqCst)
    }

    pub fn active_mariadb_port(&self) -> Option<u16> {
        self.active_mariadb_port.read().ok().and_then(|g| *g)
    }

    pub async fn install_runtime(&self, kind: RuntimeKind) -> Result<(), EngineError> {
        let _install_guard = self.install_lock.lock().await;
        self.installing_flag.store(true, Ordering::SeqCst);
        let _reset = AtomicFlagReset(&self.installing_flag);

        // Stop the target runtime cleanly before overwriting binaries on disk during reinstall.
        match kind {
            RuntimeKind::Php if self.supervisor.is_service_active(&ServiceId::PhpFastCgi) => {
                let _ = self
                    .supervisor
                    .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
                    .await;
            }
            RuntimeKind::MariaDb if self.supervisor.is_service_active(&ServiceId::MariaDb) => {
                let port = self.effective_mariadb_shutdown_port();
                let _ = self
                    .mariadb
                    .shutdown_graceful(&self.supervisor, &self.paths, port)
                    .await;
                if let Ok(mut active_port) = self.active_mariadb_port.write() {
                    *active_port = None;
                }
            }
            _ => {}
        }

        RuntimeBootstrapper::download_and_install(
            kind,
            &self.paths,
            self.bootstrap_progress_tx.clone(),
        )
        .await
    }

    pub async fn start_core_services(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        let (mariadb_port, php_fcgi_port) = {
            let s = self
                .settings
                .read()
                .map_err(|_| EngineError::Runtime("settings lock poisoned".into()))?;
            (s.mariadb_port, s.php_fcgi_port)
        };

        let mut started_any = false;
        if self.is_runtime_installed(RuntimeKind::MariaDb) {
            self.mariadb
                .start(&self.supervisor, &self.paths, mariadb_port)
                .await?;
            if let Ok(mut active_port) = self.active_mariadb_port.write() {
                *active_port = Some(mariadb_port);
            }
            started_any = true;
        }
        if self.is_runtime_installed(RuntimeKind::Php) {
            start_php_fastcgi(&self.supervisor, &self.paths, php_fcgi_port).await?;
            started_any = true;
        }

        if !started_any {
            return Err(EngineError::Runtime(
                "No portable runtime installed yet. Open Runtimes & Settings to 1-Click Install PHP & MariaDB."
                    .into(),
            ));
        }
        Ok(())
    }

    pub async fn stop_all_services(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        let mariadb_port = self.effective_mariadb_shutdown_port();

        let _ = self
            .supervisor
            .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
            .await;
        let _ = self
            .supervisor
            .stop_service(&ServiceId::Proxy, Duration::from_secs(3))
            .await;
        self.mariadb
            .shutdown_graceful(&self.supervisor, &self.paths, mariadb_port)
            .await?;
        if let Ok(mut active_port) = self.active_mariadb_port.write() {
            *active_port = None;
        }
        Ok(())
    }

    pub async fn shift_mariadb_port(&self) -> Result<u16, EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        let was_running = self.supervisor.is_service_active(&ServiceId::MariaDb);
        if was_running {
            let old_port = self.effective_mariadb_shutdown_port();
            self.mariadb
                .shutdown_graceful(&self.supervisor, &self.paths, old_port)
                .await?;
            if let Ok(mut active_port) = self.active_mariadb_port.write() {
                *active_port = None;
            }
        }

        let next_port = {
            let mut s = self
                .settings
                .write()
                .map_err(|_| EngineError::Runtime("settings lock poisoned".into()))?;
            let candidate_start = s.mariadb_port.saturating_add(1);
            let free = PortDoctor::find_next_free_port(candidate_start)?;
            s.mariadb_port = free;
            ConfigStore::save_atomic(&self.paths.config_dir, &s)?;
            free
        };

        if was_running {
            self.mariadb
                .start(&self.supervisor, &self.paths, next_port)
                .await?;
            if let Ok(mut active_port) = self.active_mariadb_port.write() {
                *active_port = Some(next_port);
            }
        }

        Ok(next_port)
    }

    fn effective_mariadb_shutdown_port(&self) -> u16 {
        self.active_mariadb_port().unwrap_or_else(|| {
            self.settings
                .read()
                .map(|g| g.mariadb_port)
                .unwrap_or(3306)
        })
    }

    pub fn set_theme(&self, theme: ThemeMode) -> Result<(), EngineError> {
        let mut guard = self
            .settings
            .write()
            .map_err(|_| EngineError::Runtime("settings lock poisoned".into()))?;
        guard.theme = theme;
        ConfigStore::save_atomic(&self.paths.config_dir, &guard)
    }

    pub fn watched_port_report(&self) -> Result<Vec<PortStatus>, EngineError> {
        let s = self
            .settings
            .read()
            .map_err(|_| EngineError::Runtime("settings lock poisoned".into()))?
            .clone();
        let watched = [
            (s.http_port, "Velox HTTP Proxy"),
            (s.https_port, "Velox HTTPS Proxy"),
            (s.mariadb_port, "MariaDB Server"),
            (s.php_fcgi_port, "PHP FastCGI Pool"),
            (3000, "Node / Next.js Default"),
            (5173, "Vite Dev Server"),
            (8000, "Laravel Artisan Serve"),
        ];
        Ok(PortDoctor::scan_watched_ports(
            &watched,
            &self.supervisor.managed_pids(),
        )?)
    }

    pub fn service_state(&self, id: &ServiceId) -> ServiceState {
        self.supervisor.state(id)
    }

    pub fn daemon_memory_bytes(&self) -> u64 {
        let me = Pid::from_u32(std::process::id());
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[me]),
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        sys.process(me).map(|p| p.memory()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn engine_shifts_and_persists_mariadb_port_and_checks_runtime_presence() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        let engine = VeloxEngine::new(paths.clone()).unwrap();

        assert!(!engine.is_runtime_installed(RuntimeKind::Php));
        assert!(!engine.is_runtime_installed(RuntimeKind::MariaDb));
        assert_eq!(engine.active_mariadb_port(), None);
        assert!(!engine.is_install_in_progress());

        let new_port = engine.shift_mariadb_port().await.unwrap();
        assert!(new_port >= 3307);

        let reloaded = ConfigStore::load_or_recover(&paths.config_dir).unwrap();
        assert_eq!(reloaded.mariadb_port, new_port);
    }
}
