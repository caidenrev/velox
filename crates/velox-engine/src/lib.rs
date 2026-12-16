pub mod analytics;
pub mod config;
pub mod desktop_actions;
pub mod env_sync;
pub mod error;
pub mod fastcgi;
pub mod ipc;
pub mod log_hub;
pub mod net_trust;
pub mod port_doctor;
pub mod projects;
pub mod runtimes;
pub mod supervisor;
pub mod web_server;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use analytics::{scan_workspace_analytics, HttpTrafficTracker, WorkspaceAnalytics};
use config::{seed_default_www_welcome, AppSettings, ConfigStore, ThemeMode, VeloxPaths};
use error::EngineError;
use log_hub::{LogEntry, LogHub, ServiceId};
use port_doctor::{PortDoctor, PortStatus};
use runtimes::{
    start_php_fastcgi, DownloadProgress, MariaDbManager, RuntimeBootstrapper, RuntimeKind,
};
use supervisor::{JobSupervisor, ServiceState};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::{watch, Mutex};
use web_server::{LocalWebServer, WebServerHandle};

pub struct VeloxEngine {
    pub paths: VeloxPaths,
    pub settings: RwLock<AppSettings>,
    pub log_hub: Arc<LogHub>,
    pub supervisor: JobSupervisor,
    pub mariadb: MariaDbManager,
    pub traffic: Arc<HttpTrafficTracker>,
    pub bootstrap_progress_tx: watch::Sender<Option<DownloadProgress>>,
    pub bootstrap_progress_rx: watch::Receiver<Option<DownloadProgress>>,
    lifecycle_lock: Mutex<()>,
    install_lock: Mutex<()>,
    installing_flag: AtomicBool,
    active_mariadb_port: RwLock<Option<u16>>,
    php_fcgi_addr: Arc<RwLock<Option<SocketAddr>>>,
    web_handle: std::sync::Mutex<Option<WebServerHandle>>,
    cached_analytics: RwLock<WorkspaceAnalytics>,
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
        let effective_www = settings
            .www_dir
            .clone()
            .unwrap_or_else(|| paths.www_dir.clone());
        let _ = std::fs::create_dir_all(&effective_www);
        let _ = seed_default_www_welcome(&effective_www);

        let initial_analytics = scan_workspace_analytics(&effective_www, &paths.data_mariadb);
        let log_hub = Arc::new(LogHub::new(500));
        log_hub.push(LogEntry::now(
            ServiceId::Velox,
            false,
            format!("Folder project (www) siap di \"{}\"", effective_www.display()),
        ));
        log_hub.push(LogEntry::now(
            ServiceId::Velox,
            false,
            "Control Panel siap.".into(),
        ));

        let supervisor = JobSupervisor::new(log_hub.clone())?;
        let (bootstrap_progress_tx, bootstrap_progress_rx) = watch::channel(None);
        Ok(Arc::new(Self {
            paths,
            settings: RwLock::new(settings),
            log_hub,
            supervisor,
            mariadb: MariaDbManager,
            traffic: Arc::new(HttpTrafficTracker::new()),
            bootstrap_progress_tx,
            bootstrap_progress_rx,
            lifecycle_lock: Mutex::new(()),
            install_lock: Mutex::new(()),
            installing_flag: AtomicBool::new(false),
            active_mariadb_port: RwLock::new(None),
            php_fcgi_addr: Arc::new(RwLock::new(None)),
            web_handle: std::sync::Mutex::new(None),
            cached_analytics: RwLock::new(initial_analytics),
        }))
    }

    pub fn effective_www_dir(&self) -> PathBuf {
        self.settings
            .read()
            .ok()
            .and_then(|g| g.www_dir.clone())
            .unwrap_or_else(|| self.paths.www_dir.clone())
    }

    pub fn refresh_analytics(&self) -> WorkspaceAnalytics {
        let www = self.effective_www_dir();
        let fresh = scan_workspace_analytics(&www, &self.paths.data_mariadb);
        if let Ok(mut guard) = self.cached_analytics.write() {
            *guard = fresh.clone();
        }
        fresh
    }

    pub fn analytics_snapshot(&self) -> WorkspaceAnalytics {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if let Ok(guard) = self.cached_analytics.read() {
            if now_ms.saturating_sub(guard.scanned_at_ms) < 15_000 {
                return guard.clone();
            }
        }
        self.refresh_analytics()
    }

    pub async fn set_www_dir(&self, raw_path: &str) -> Result<PathBuf, EngineError> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err(EngineError::Runtime(
                "Path folder www tidak boleh kosong.".into(),
            ));
        }
        let target = PathBuf::from(trimmed);
        std::fs::create_dir_all(&target).map_err(|e| {
            EngineError::Runtime(format!(
                "Tidak bisa membuat/mengakses folder \"{}\": {e}",
                target.display()
            ))
        })?;
        let _ = seed_default_www_welcome(&target);

        let _guard = self.lifecycle_lock.lock().await;
        let was_running = self.is_web_running();
        if was_running {
            let _ = self.stop_web_unlocked().await;
        }

        {
            let mut s = self
                .settings
                .write()
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            s.www_dir = Some(target.clone());
            ConfigStore::save_atomic(&self.paths.config_dir, &s)?;
        }

        self.log_hub.push(LogEntry::now(
            ServiceId::Velox,
            false,
            format!("Root folder www diubah ke \"{}\"", target.display()),
        ));
        let _ = self.refresh_analytics();

        if was_running {
            self.start_web_unlocked().await?;
        }
        Ok(target)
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

    pub fn web_bound_port(&self) -> Option<u16> {
        self.web_handle
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|h| h.bound_addr.port()))
    }

    pub fn is_web_running(&self) -> bool {
        self.web_bound_port().is_some()
    }

    pub async fn install_runtime(&self, kind: RuntimeKind) -> Result<(), EngineError> {
        let _install_guard = self.install_lock.lock().await;
        self.installing_flag.store(true, Ordering::SeqCst);
        let _reset = AtomicFlagReset(&self.installing_flag);

        self.install_single_unlocked(kind).await
    }

    pub async fn install_all_missing_runtimes(&self) -> Result<(), EngineError> {
        let _install_guard = self.install_lock.lock().await;
        self.installing_flag.store(true, Ordering::SeqCst);
        let _reset = AtomicFlagReset(&self.installing_flag);

        if !self.is_runtime_installed(RuntimeKind::Php) {
            self.log_hub.push(LogEntry::now(
                ServiceId::PhpFastCgi,
                false,
                "Mengunduh & memasang PHP 8.3 portable...".into(),
            ));
            self.install_single_unlocked(RuntimeKind::Php).await?;
            self.log_hub.push(LogEntry::now(
                ServiceId::PhpFastCgi,
                false,
                "PHP 8.3 portable berhasil terpasang.".into(),
            ));
        }

        if !self.is_runtime_installed(RuntimeKind::MariaDb) {
            self.log_hub.push(LogEntry::now(
                ServiceId::MariaDb,
                false,
                "Mengunduh & memasang MySQL (MariaDB 11.4) portable...".into(),
            ));
            self.install_single_unlocked(RuntimeKind::MariaDb).await?;
            self.log_hub.push(LogEntry::now(
                ServiceId::MariaDb,
                false,
                "MySQL (MariaDB 11.4) portable berhasil terpasang.".into(),
            ));
        }

        Ok(())
    }

    async fn install_single_unlocked(&self, kind: RuntimeKind) -> Result<(), EngineError> {
        let mut restart_mariadb_after = false;
        {
            let _guard = self.lifecycle_lock.lock().await;
            match kind {
                RuntimeKind::Php => {
                    if let Ok(mut slot) = self.php_fcgi_addr.write() {
                        *slot = None;
                    }
                    if self.supervisor.is_service_active(&ServiceId::PhpFastCgi) {
                        let _ = self
                            .supervisor
                            .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
                            .await;
                    }
                }
                RuntimeKind::MariaDb
                    if self.supervisor.is_service_active(&ServiceId::MariaDb) =>
                {
                    restart_mariadb_after = true;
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
        }

        RuntimeBootstrapper::download_and_install(
            kind,
            &self.paths,
            self.bootstrap_progress_tx.clone(),
        )
        .await?;

        // Hot-attach PHP FastCGI if Web Server is currently live, or resume MariaDB if reinstalled while running.
        let _guard = self.lifecycle_lock.lock().await;
        match kind {
            RuntimeKind::Php if self.is_web_running() => {
                let php_fcgi_port = self
                    .settings
                    .read()
                    .map(|g| g.php_fcgi_port)
                    .unwrap_or(9000);
                start_php_fastcgi(&self.supervisor, &self.paths, php_fcgi_port).await?;
                if let Ok(mut slot) = self.php_fcgi_addr.write() {
                    *slot = Some(SocketAddr::from(([127, 0, 0, 1], php_fcgi_port)));
                }
            }
            RuntimeKind::MariaDb if restart_mariadb_after => {
                self.start_mariadb_unlocked().await?;
            }
            _ => {}
        }

        Ok(())
    }

    pub async fn start_web_server(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        self.start_web_unlocked().await
    }

    pub async fn stop_web_server(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        self.stop_web_unlocked().await
    }

    pub async fn start_mariadb(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        self.start_mariadb_unlocked().await
    }

    pub async fn stop_mariadb(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        self.stop_mariadb_unlocked().await
    }

    pub async fn start_core_services(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;

        let php_ready = self.is_runtime_installed(RuntimeKind::Php);
        let maria_ready = self.is_runtime_installed(RuntimeKind::MariaDb);
        if !php_ready && !maria_ready {
            return Err(EngineError::Runtime(
                "PHP & MySQL belum terpasang. Klik tombol Install PHP & MySQL (1-Klik) untuk memasang otomatis.".into(),
            ));
        }

        self.start_web_unlocked().await?;
        if maria_ready {
            self.start_mariadb_unlocked().await?;
        }
        Ok(())
    }

    pub async fn stop_all_services(&self) -> Result<(), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        let _ = self.stop_web_unlocked().await;
        self.stop_mariadb_unlocked().await?;
        Ok(())
    }

    async fn start_web_unlocked(&self) -> Result<(), EngineError> {
        if self.is_web_running() {
            return Ok(());
        }

        let (http_port, php_fcgi_port) = {
            let s = self
                .settings
                .read()
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            (s.http_port, s.php_fcgi_port)
        };

        // Bind HTTP port first so a port-80 conflict never leaks a background php-cgi.exe process.
        let bind_addr = SocketAddr::from(([127, 0, 0, 1], http_port));
        let www_dir = self.effective_www_dir();
        let _ = std::fs::create_dir_all(&www_dir);
        let handle = LocalWebServer::start(
            bind_addr,
            www_dir,
            self.php_fcgi_addr.clone(),
            self.traffic.clone(),
            self.log_hub.clone(),
        )
        .await
        .map_err(|e| {
            let msg = format!(
                "Gagal menyalakan Web Server di port {http_port} ({e}). Kemungkinan port {http_port} sedang dipakai aplikasi lain—cek tab Netstat untuk klik Shift Port."
            );
            self.log_hub
                .push(LogEntry::now(ServiceId::Proxy, true, msg.clone()));
            EngineError::Runtime(msg)
        })?;

        if self.is_runtime_installed(RuntimeKind::Php) {
            if !self.supervisor.is_service_active(&ServiceId::PhpFastCgi) {
                if let Err(e) =
                    start_php_fastcgi(&self.supervisor, &self.paths, php_fcgi_port).await
                {
                    handle.stop().await;
                    return Err(e);
                }
            }
            if let Ok(mut slot) = self.php_fcgi_addr.write() {
                *slot = Some(SocketAddr::from(([127, 0, 0, 1], php_fcgi_port)));
            }
        } else if let Ok(mut slot) = self.php_fcgi_addr.write() {
            *slot = None;
        }

        if let Ok(mut slot) = self.web_handle.lock() {
            *slot = Some(handle);
        }
        Ok(())
    }

    async fn stop_web_unlocked(&self) -> Result<(), EngineError> {
        if let Ok(mut slot) = self.php_fcgi_addr.write() {
            *slot = None;
        }
        let existing = self.web_handle.lock().ok().and_then(|mut g| g.take());
        if let Some(handle) = existing {
            handle.stop().await;
        }
        let _ = self
            .supervisor
            .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
            .await;
        Ok(())
    }

    async fn start_mariadb_unlocked(&self) -> Result<(), EngineError> {
        if self.supervisor.is_service_active(&ServiceId::MariaDb) {
            return Ok(());
        }
        if !self.is_runtime_installed(RuntimeKind::MariaDb) {
            return Err(EngineError::Runtime(
                "MySQL (MariaDB) belum terpasang. Klik tombol Install untuk memasang otomatis.".into(),
            ));
        }

        let mariadb_port = self
            .settings
            .read()
            .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?
            .mariadb_port;

        let pid = self
            .mariadb
            .start(&self.supervisor, &self.paths, mariadb_port)
            .await?;
        if let Ok(mut active_port) = self.active_mariadb_port.write() {
            *active_port = Some(mariadb_port);
        }
        self.log_hub.push(LogEntry::now(
            ServiceId::MariaDb,
            false,
            format!("MySQL (MariaDB) aktif di port {mariadb_port} (PID {pid})"),
        ));
        Ok(())
    }

    async fn stop_mariadb_unlocked(&self) -> Result<(), EngineError> {
        let was_active = self.supervisor.is_service_active(&ServiceId::MariaDb);
        let mariadb_port = self.effective_mariadb_shutdown_port();
        self.mariadb
            .shutdown_graceful(&self.supervisor, &self.paths, mariadb_port)
            .await?;
        if let Ok(mut active_port) = self.active_mariadb_port.write() {
            *active_port = None;
        }
        if was_active {
            self.log_hub.push(LogEntry::now(
                ServiceId::MariaDb,
                false,
                "MySQL (MariaDB) berhasil dihentikan dengan aman.".into(),
            ));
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
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            let candidate_start = s.mariadb_port.saturating_add(1);
            let free = PortDoctor::find_next_free_port(candidate_start)?;
            s.mariadb_port = free;
            ConfigStore::save_atomic(&self.paths.config_dir, &s)?;
            free
        };

        self.log_hub.push(LogEntry::now(
            ServiceId::MariaDb,
            false,
            format!("Port MySQL digeser otomatis ke :{next_port}"),
        ));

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

    pub async fn shift_http_port(&self) -> Result<u16, EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        let was_running = self.is_web_running();
        if was_running {
            let _ = self.stop_web_unlocked().await;
        }

        let next_port = {
            let mut s = self
                .settings
                .write()
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            let start = if s.http_port < 8080 {
                8080
            } else {
                s.http_port.saturating_add(1)
            };
            let free = PortDoctor::find_next_free_port(start)?;
            s.http_port = free;
            ConfigStore::save_atomic(&self.paths.config_dir, &s)?;
            free
        };

        self.log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            format!("Port Web Server digeser otomatis ke :{next_port}"),
        ));

        if was_running {
            self.start_web_unlocked().await?;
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
            .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
        guard.theme = theme;
        ConfigStore::save_atomic(&self.paths.config_dir, &guard)
    }

    pub fn watched_port_report(&self) -> Result<Vec<PortStatus>, EngineError> {
        let s = self
            .settings
            .read()
            .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?
            .clone();
        let watched = [
            (s.http_port, "Web Server (HTTP)"),
            (s.https_port, "Web Server (HTTPS)"),
            (s.mariadb_port, "MySQL / MariaDB"),
            (s.php_fcgi_port, "PHP Engine"),
            (3000, "Next.js / React"),
            (5173, "Vite Dev Server"),
            (8000, "Laravel Artisan"),
        ];
        let mut managed = self.supervisor.managed_pids();
        if self.is_web_running() {
            managed.insert(std::process::id());
        }
        Ok(PortDoctor::scan_watched_ports(&watched, &managed)?)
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

    #[tokio::test]
    async fn engine_starts_and_stops_web_server_independently() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        let engine = VeloxEngine::new(paths).unwrap();
        let port = engine.shift_http_port().await.unwrap();

        engine.start_web_server().await.unwrap();
        assert!(engine.is_web_running());
        assert_eq!(engine.web_bound_port(), Some(port));

        engine.stop_web_server().await.unwrap();
        assert!(!engine.is_web_running());
    }
}
