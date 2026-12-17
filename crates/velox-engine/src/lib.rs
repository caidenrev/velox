pub mod analytics;
pub mod api_tester;
pub mod config;
pub mod db_studio;
pub mod desktop_actions;
pub mod env_sync;
pub mod error;
pub mod fastcgi;
pub mod ipc;
pub mod log_hub;
pub mod net_trust;
pub mod port_doctor;
pub mod project_creator;
pub mod projects;
pub mod proxy;
pub mod route_scanner;
pub mod runtimes;
pub mod supervisor;
pub mod tunnel;
pub mod web_server;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use analytics::{scan_workspace_analytics, HttpTrafficTracker, WorkspaceAnalytics};
use api_tester::{ApiRequestSpec, ApiResponseSnapshot, ApiRunner, CollectionStore, HistoryEntry, SavedCollection};
use config::{seed_default_www_welcome, AppSettings, ConfigStore, ThemeMode, VeloxPaths};
use env_sync::EnvSync;
use error::EngineError;
use log_hub::{LogEntry, LogHub, ServiceId};
use net_trust::{CertManager, HostsFileEditor};
use port_doctor::{PortDoctor, PortStatus};
use project_creator::{CreateProjectRequest, ProjectCreator};
use projects::{ProjectRecord, ProjectRunState, ProjectStore, StackDetector};
use proxy::SleepWakeController;
use route_scanner::{DiscoveredRoute, RouteScanner};
use runtimes::{
    start_php_fastcgi, start_php_fastcgi_in, DownloadProgress, MariaDbManager, PhpVersionSlot,
    RuntimeBootstrapper, RuntimeKind,
};
use supervisor::{JobSupervisor, ServiceState};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::{watch, Mutex};
use tunnel::{TunnelInfo, TunnelManager};
use web_server::{LocalWebServer, ProxyRouterContext, WebServerHandle};

pub struct VeloxEngine {
    pub paths: VeloxPaths,
    pub settings: RwLock<AppSettings>,
    pub log_hub: Arc<LogHub>,
    pub supervisor: Arc<JobSupervisor>,
    pub mariadb: MariaDbManager,
    pub cert_manager: Arc<CertManager>,
    pub api_runner: ApiRunner,
    pub projects: Arc<RwLock<Vec<ProjectRecord>>>,
    pub sleep_wake: Arc<SleepWakeController>,
    pub traffic: Arc<HttpTrafficTracker>,
    pub tunnels: TunnelManager,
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

        let supervisor = Arc::new(JobSupervisor::new(log_hub.clone())?);
        let cert_manager = CertManager::load_or_init(&paths.certs_dir)?;
        let api_runner = ApiRunner::new(Some(&cert_manager.root_ca_path()))?;
        let loaded_projects = ProjectStore::load_or_recover(&paths.config_dir)?;
        let (bootstrap_progress_tx, bootstrap_progress_rx) = watch::channel(None);
        Ok(Arc::new(Self {
            paths,
            settings: RwLock::new(settings),
            log_hub,
            supervisor,
            mariadb: MariaDbManager,
            cert_manager,
            api_runner,
            projects: Arc::new(RwLock::new(loaded_projects)),
            sleep_wake: Arc::new(SleepWakeController::new()),
            traffic: Arc::new(HttpTrafficTracker::new()),
            tunnels: TunnelManager::new(),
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
            RuntimeKind::Php => self.active_php_dir().join("php-cgi.exe").is_file(),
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
                let (php_fcgi_port, mariadb_port) = self
                    .settings
                    .read()
                    .map(|g| (g.php_fcgi_port, g.mariadb_port))
                    .unwrap_or((9000, 3306));
                start_php_fastcgi(&self.supervisor, &self.paths, php_fcgi_port, mariadb_port)
                    .await?;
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
        self.tunnels.stop_all().await;
        let _ = self.stop_web_unlocked().await;
        let js_projects: Vec<ProjectRecord> = self
            .projects
            .read()
            .map(|g| {
                g.iter()
                    .filter(|p| p.stack.is_js_runtime())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for proj in js_projects {
            let _ = self
                .sleep_wake
                .sleep_or_stop_project(&proj, &self.supervisor, false)
                .await;
        }
        self.stop_mariadb_unlocked().await?;
        Ok(())
    }

    async fn start_web_unlocked(&self) -> Result<(), EngineError> {
        if self.is_web_running() {
            return Ok(());
        }

        let (http_port, https_port, php_fcgi_port, mariadb_port, idle_sleep_minutes) = {
            let s = self
                .settings
                .read()
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            (
                s.http_port,
                s.https_port,
                s.php_fcgi_port,
                s.mariadb_port,
                s.idle_sleep_minutes,
            )
        };

        // Bind HTTP port first so a port-80 conflict never leaks a background php-cgi.exe process.
        let bind_addr = SocketAddr::from(([127, 0, 0, 1], http_port));
        let www_dir = self.effective_www_dir();
        let _ = std::fs::create_dir_all(&www_dir);
        let https_cfg = self
            .cert_manager
            .rustls_server_config()
            .ok()
            .map(|tls| (SocketAddr::from(([127, 0, 0, 1], https_port)), tls));

        let ctx = ProxyRouterContext {
            www_dir,
            php_fcgi_addr: self.php_fcgi_addr.clone(),
            projects: self.projects.clone(),
            sleep_wake: self.sleep_wake.clone(),
            supervisor: self.supervisor.clone(),
            traffic: self.traffic.clone(),
            log_hub: self.log_hub.clone(),
        };

        let handle = LocalWebServer::start(bind_addr, https_cfg, idle_sleep_minutes, ctx)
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
                let php_dir = self.active_php_dir();
                if let Err(e) = start_php_fastcgi_in(
                    &self.supervisor,
                    &self.paths,
                    &php_dir,
                    php_fcgi_port,
                    mariadb_port,
                )
                .await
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

        if self.is_runtime_installed(RuntimeKind::Php) {
            let php_dir = self.active_php_dir();
            if self.supervisor.is_service_active(&ServiceId::PhpFastCgi) {
                let php_fcgi_port = self
                    .settings
                    .read()
                    .map(|g| g.php_fcgi_port)
                    .unwrap_or(9000);
                let _ = self
                    .supervisor
                    .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
                    .await;
                match start_php_fastcgi_in(
                    &self.supervisor,
                    &self.paths,
                    &php_dir,
                    php_fcgi_port,
                    next_port,
                )
                .await
                {
                    Ok(_pid) => {
                        if let Ok(mut guard) = self.php_fcgi_addr.write() {
                            *guard = Some(SocketAddr::from(([127, 0, 0, 1], php_fcgi_port)));
                        }
                    }
                    Err(e) => {
                        if let Ok(mut guard) = self.php_fcgi_addr.write() {
                            *guard = None;
                        }
                        self.log_hub.push(LogEntry::now(
                            ServiceId::PhpFastCgi,
                            true,
                            format!("Gagal restart PHP FastCGI setelah shift port MySQL: {e}"),
                        ));
                    }
                }
            } else if let Err(e) = runtimes::ConfigTemplates::ensure_or_patch_php_ini_for(
                &self.paths,
                &php_dir,
                next_port,
            ) {
                self.log_hub.push(LogEntry::now(
                    ServiceId::PhpFastCgi,
                    true,
                    format!("Gagal memperbarui mysqli.default_port di php.ini: {e}"),
                ));
            }
        }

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

    pub async fn set_mariadb_port(&self, target_port: u16) -> Result<u16, EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        self.set_mariadb_port_unlocked(target_port).await
    }

    async fn set_mariadb_port_unlocked(&self, target_port: u16) -> Result<u16, EngineError> {
        if target_port == 0 {
            return Err(EngineError::Runtime(
                "Port MySQL harus antara 1 sampai 65535.".into(),
            ));
        }

        let current_port = self
            .settings
            .read()
            .map(|g| g.mariadb_port)
            .unwrap_or(3306);
        let was_running = self.supervisor.is_service_active(&ServiceId::MariaDb);

        if target_port != current_port {
            let managed = self.supervisor.managed_pids();
            if let Ok(statuses) =
                PortDoctor::scan_watched_ports(&[(target_port, "MySQL / MariaDB")], &managed)
            {
                if let Some(st) = statuses.first() {
                    if st.conflict {
                        let who = st
                            .owner
                            .as_ref()
                            .map(|o| format!("{} (PID {})", o.process_name, o.pid))
                            .unwrap_or_else(|| "proses lain".into());
                        return Err(EngineError::Runtime(format!(
                            "Port :{target_port} sedang dipakai oleh {who}. Hentikan proses itu dulu (Kill PID) sebelum pindah ke :{target_port}."
                        )));
                    }
                }
            }
        }

        if was_running {
            let old_port = self.effective_mariadb_shutdown_port();
            self.mariadb
                .shutdown_graceful(&self.supervisor, &self.paths, old_port)
                .await?;
            if let Ok(mut active_port) = self.active_mariadb_port.write() {
                *active_port = None;
            }
        }

        {
            let mut s = self
                .settings
                .write()
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            s.mariadb_port = target_port;
            ConfigStore::save_atomic(&self.paths.config_dir, &s)?;
        }

        self.log_hub.push(LogEntry::now(
            ServiceId::MariaDb,
            false,
            format!("Port MySQL diatur ke :{target_port}"),
        ));

        if self.is_runtime_installed(RuntimeKind::Php) {
            let php_dir = self.active_php_dir();
            if self.supervisor.is_service_active(&ServiceId::PhpFastCgi) {
                let php_fcgi_port = self
                    .settings
                    .read()
                    .map(|g| g.php_fcgi_port)
                    .unwrap_or(9000);
                let _ = self
                    .supervisor
                    .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
                    .await;
                match start_php_fastcgi_in(
                    &self.supervisor,
                    &self.paths,
                    &php_dir,
                    php_fcgi_port,
                    target_port,
                )
                .await
                {
                    Ok(_pid) => {
                        if let Ok(mut guard) = self.php_fcgi_addr.write() {
                            *guard = Some(SocketAddr::from(([127, 0, 0, 1], php_fcgi_port)));
                        }
                    }
                    Err(e) => {
                        if let Ok(mut guard) = self.php_fcgi_addr.write() {
                            *guard = None;
                        }
                        self.log_hub.push(LogEntry::now(
                            ServiceId::PhpFastCgi,
                            true,
                            format!("Gagal restart PHP FastCGI setelah ubah port MySQL: {e}"),
                        ));
                    }
                }
            } else if let Err(e) = runtimes::ConfigTemplates::ensure_or_patch_php_ini_for(
                &self.paths,
                &php_dir,
                target_port,
            ) {
                self.log_hub.push(LogEntry::now(
                    ServiceId::PhpFastCgi,
                    true,
                    format!("Gagal memperbarui mysqli.default_port di php.ini: {e}"),
                ));
            }
        }

        if was_running {
            self.mariadb
                .start(&self.supervisor, &self.paths, target_port)
                .await?;
            if let Ok(mut active_port) = self.active_mariadb_port.write() {
                *active_port = Some(target_port);
            }
        }

        Ok(target_port)
    }

    pub async fn set_http_port(&self, target_port: u16) -> Result<u16, EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        self.set_http_port_unlocked(target_port).await
    }

    async fn set_http_port_unlocked(&self, target_port: u16) -> Result<u16, EngineError> {
        if target_port == 0 {
            return Err(EngineError::Runtime(
                "Port Web Server harus antara 1 sampai 65535.".into(),
            ));
        }

        let current_port = self.settings.read().map(|g| g.http_port).unwrap_or(80);
        let was_running = self.is_web_running();

        if target_port != current_port {
            let mut managed = self.supervisor.managed_pids();
            if was_running {
                managed.insert(std::process::id());
            }
            if let Ok(statuses) =
                PortDoctor::scan_watched_ports(&[(target_port, "Web Server (HTTP)")], &managed)
            {
                if let Some(st) = statuses.first() {
                    if st.conflict {
                        let who = st
                            .owner
                            .as_ref()
                            .map(|o| format!("{} (PID {})", o.process_name, o.pid))
                            .unwrap_or_else(|| "proses lain".into());
                        return Err(EngineError::Runtime(format!(
                            "Port :{target_port} sedang dipakai oleh {who}. Hentikan proses itu dulu sebelum pindah ke :{target_port}."
                        )));
                    }
                }
            }
        }

        if was_running {
            let _ = self.stop_web_unlocked().await;
        }

        {
            let mut s = self
                .settings
                .write()
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            s.http_port = target_port;
            ConfigStore::save_atomic(&self.paths.config_dir, &s)?;
        }

        self.log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            format!("Port Web Server diatur ke :{target_port}"),
        ));

        if was_running {
            self.start_web_unlocked().await?;
        }
        Ok(target_port)
    }

    pub fn active_php_version(&self) -> String {
        self.settings
            .read()
            .map(|g| g.active_php_version.clone())
            .unwrap_or_else(|_| "8.3".to_string())
    }

    pub fn active_php_dir(&self) -> PathBuf {
        let ver = self.active_php_version();
        self.paths.php_version_dir(&ver)
    }

    pub fn php_versions(&self) -> Vec<PhpVersionSlot> {
        let active = self.active_php_version();
        RuntimeBootstrapper::list_php_versions(&self.paths, &active)
    }

    pub async fn install_php_version(&self, version: &str) -> Result<(), EngineError> {
        if !runtimes::SUPPORTED_PHP_VERSIONS
            .iter()
            .any(|(v, _)| *v == version)
        {
            return Err(EngineError::Runtime(format!(
                "Versi PHP `{version}` tidak didukung (pilih 8.1, 8.2, 8.3, atau 8.4)."
            )));
        }
        let _install_guard = self.install_lock.lock().await;
        self.installing_flag.store(true, Ordering::SeqCst);
        let _reset = AtomicFlagReset(&self.installing_flag);

        // Stop active PHP FastCGI if overwriting the active PHP directory so rename never hits Access Denied
        if self.paths.php_version_dir(version) == self.active_php_dir()
            && self.supervisor.is_service_active(&ServiceId::PhpFastCgi)
        {
            let _ = self
                .supervisor
                .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
                .await;
        }

        self.log_hub.push(LogEntry::now(
            ServiceId::PhpFastCgi,
            false,
            format!("Mengunduh & memasang PHP {version} portable..."),
        ));

        RuntimeBootstrapper::download_and_install_php_version(
            &self.paths,
            version,
            self.bootstrap_progress_tx.clone(),
        )
        .await?;

        self.log_hub.push(LogEntry::now(
            ServiceId::PhpFastCgi,
            false,
            format!("PHP {version} portable berhasil terpasang."),
        ));
        if let Err(e) = self.switch_php_version(version).await {
            self.log_hub.push(LogEntry::now(
                ServiceId::PhpFastCgi,
                true,
                format!("PHP {version} terpasang, tetapi gagal mengaktifkan otomatis: {e}"),
            ));
            return Err(e);
        }
        Ok(())
    }

    pub async fn switch_php_version(&self, version: &str) -> Result<(), EngineError> {
        if !runtimes::SUPPORTED_PHP_VERSIONS
            .iter()
            .any(|(v, _)| *v == version)
        {
            return Err(EngineError::Runtime(format!(
                "Versi PHP `{version}` tidak didukung (pilih 8.1, 8.2, 8.3, atau 8.4)."
            )));
        }
        let _guard = self.lifecycle_lock.lock().await;
        let target_dir = self.paths.php_version_dir(version);
        if !target_dir.join("php-cgi.exe").is_file() {
            return Err(EngineError::Runtime(format!(
                "PHP {version} belum terpasang. Klik tombol Install PHP {version} dulu."
            )));
        }

        let (php_fcgi_port, mariadb_port) = {
            let mut s = self
                .settings
                .write()
                .map_err(|_| EngineError::Runtime("Gagal membaca pengaturan".into()))?;
            s.active_php_version = version.to_string();
            ConfigStore::save_atomic(&self.paths.config_dir, &s)?;
            (s.php_fcgi_port, s.mariadb_port)
        };

        let was_active = self.supervisor.is_service_active(&ServiceId::PhpFastCgi);
        let web_running = self.is_web_running();
        if was_active {
            let _ = self
                .supervisor
                .stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(3))
                .await;
        }

        if was_active || web_running {
            match start_php_fastcgi_in(
                &self.supervisor,
                &self.paths,
                &target_dir,
                php_fcgi_port,
                mariadb_port,
            )
            .await
            {
                Ok(_pid) => {
                    if let Ok(mut slot) = self.php_fcgi_addr.write() {
                        *slot = Some(SocketAddr::from(([127, 0, 0, 1], php_fcgi_port)));
                    }
                }
                Err(e) => {
                    if let Ok(mut slot) = self.php_fcgi_addr.write() {
                        *slot = None;
                    }
                    return Err(e);
                }
            }
        } else {
            let _ = runtimes::ConfigTemplates::ensure_or_patch_php_ini_for(
                &self.paths,
                &target_dir,
                mariadb_port,
            );
        }

        self.log_hub.push(LogEntry::now(
            ServiceId::PhpFastCgi,
            false,
            format!("Versi PHP aktif diganti ke PHP {version}."),
        ));
        Ok(())
    }

    pub fn is_terminal_running(&self) -> bool {
        self.supervisor
            .is_service_active(&ServiceId::Project("terminal".into()))
    }

    pub async fn run_project_command(
        &self,
        cwd: PathBuf,
        command: String,
    ) -> Result<u32, EngineError> {
        let trimmed = command.trim().to_string();
        if trimmed.is_empty() {
            return Err(EngineError::Runtime(
                "Perintah terminal tidak boleh kosong.".into(),
            ));
        }
        let work_dir = if cwd.is_dir() {
            cwd
        } else {
            self.effective_www_dir()
        };
        let _ = std::fs::create_dir_all(&work_dir);

        let term_id = ServiceId::Project("terminal".into());
        if self.supervisor.is_service_active(&term_id) {
            let _ = self
                .supervisor
                .stop_service(&term_id, Duration::from_secs(2))
                .await;
        }

        let php_dir = self.active_php_dir();
        let maria_bin = self.paths.bin_mariadb.join("bin");
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let mut path_parts = Vec::new();
        if php_dir.is_dir() {
            path_parts.push(php_dir.display().to_string());
        }
        if maria_bin.is_dir() {
            path_parts.push(maria_bin.display().to_string());
        }
        path_parts.push(cur_path);

        self.log_hub.push(LogEntry::now(
            term_id.clone(),
            false,
            format!("$ {}  [{}]", trimmed, work_dir.display()),
        ));

        let mut cmd = tokio::process::Command::new("cmd.exe");
        cmd.current_dir(&work_dir)
            .args(["/C", &trimmed])
            .env("PATH", path_parts.join(";"))
            .env("COMPOSER_NO_INTERACTION", "1")
            .env("CI", "true")
            .env("npm_config_yes", "true");
        self.supervisor.spawn_managed(term_id, cmd).await
    }

    pub async fn stop_project_command(&self) {
        let term_id = ServiceId::Project("terminal".into());
        let _ = self
            .supervisor
            .stop_service(&term_id, Duration::from_secs(2))
            .await;
        self.log_hub.push(LogEntry::now(
            term_id,
            false,
            "Proses terminal dihentikan.".into(),
        ));
    }

    pub fn set_project_dev_command(
        &self,
        project_id: &str,
        command: String,
    ) -> Result<(), EngineError> {
        let trimmed = command.trim().to_string();
        let mut guard = self
            .projects
            .write()
            .map_err(|_| EngineError::Runtime("Gagal mengunci daftar project".into()))?;
        let Some(rec) = guard.iter_mut().find(|p| p.id == project_id) else {
            return Err(EngineError::Runtime("Project tidak ditemukan.".into()));
        };
        rec.dev_command = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        ProjectStore::save_atomic(&self.paths.config_dir, &guard)?;
        Ok(())
    }

    pub async fn create_new_project(
        &self,
        req: CreateProjectRequest,
    ) -> Result<ProjectRecord, EngineError> {
        let www_dir = self.effective_www_dir();
        let php_dir = self.active_php_dir();
        let db_port = self.effective_db_port();

        let (slug, dest) =
            ProjectCreator::create_project(&www_dir, &php_dir, db_port, &req, &self.log_hub).await?;

        let db_name = req
            .db_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| project_creator::default_db_name_for_slug(&slug));

        if req.create_database && self.supervisor.is_service_active(&ServiceId::MariaDb) {
            if let Err(e) = db_studio::DbStudio::create_database(&self.paths, db_port, &db_name).await {
                self.log_hub.push(LogEntry::now(
                    ServiceId::MariaDb,
                    true,
                    format!("Catatan: gagal auto-create DB `{db_name}`: {e}"),
                ));
            }
        }

        let domain = format!("{slug}.test");
        let rec = self.add_project(dest.clone(), Some(domain), Some(db_name), true)?;
        let _ = self.refresh_analytics();

        // Auto-migrate fresh Laravel database when MySQL is active so `sessions` table is ready immediately
        if req.template == project_creator::ProjectTemplate::Laravel
            && req.create_database
            && self.supervisor.is_service_active(&ServiceId::MariaDb)
        {
            let _ = self
                .run_project_command(dest, "php artisan migrate --force".into())
                .await;
        }
        Ok(rec)
    }

    pub async fn start_project_tunnel(&self, project_id: &str) -> Result<TunnelInfo, EngineError> {
        let rec = self
            .projects
            .read()
            .ok()
            .and_then(|list| list.iter().find(|p| p.id == project_id).cloned())
            .ok_or_else(|| EngineError::Runtime("Project tidak ditemukan.".into()))?;

        if rec.stack.is_js_runtime() {
            let port = rec.internal_port.ok_or_else(|| {
                EngineError::Runtime("Project JS ini belum memiliki port internal.".into())
            })?;
            // Ensure JS dev server is awake before tunneling
            self.wake_project(project_id).await?;
            self.tunnels
                .start_tunnel(&self.paths, project_id, port, None, &self.log_hub)
                .await
        } else {
            if !self.is_web_running() {
                return Err(EngineError::Runtime(
                    "Nyalakan Web Server dulu di Control Panel sebelum klik Share Tunnel.".into(),
                ));
            }
            let http_port = self.web_bound_port().unwrap_or_else(|| {
                self.settings
                    .read()
                    .map(|g| g.http_port)
                    .unwrap_or(80)
            });
            self.tunnels
                .start_tunnel(
                    &self.paths,
                    project_id,
                    http_port,
                    Some(&rec.domain),
                    &self.log_hub,
                )
                .await
        }
    }

    pub async fn stop_project_tunnel(&self, project_id: &str) {
        self.tunnels.stop_tunnel(project_id).await;
        self.log_hub.push(LogEntry::now(
            ServiceId::Proxy,
            false,
            format!("Tunnel publik untuk project `{project_id}` dihentikan."),
        ));
    }

    pub async fn reset_default_ports(&self) -> Result<(u16, u16), EngineError> {
        let _guard = self.lifecycle_lock.lock().await;
        let http = self.set_http_port_unlocked(80).await?;
        let db = self.set_mariadb_port_unlocked(3306).await?;
        Ok((http, db))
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

    pub fn list_projects_with_states(&self) -> Vec<(ProjectRecord, ProjectRunState)> {
        let list = self
            .projects
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        let web_on = self.is_web_running();
        list.into_iter()
            .map(|proj| {
                let state = if proj.stack.is_php_runtime() {
                    if web_on {
                        ProjectRunState::Running {
                            pid: std::process::id(),
                            internal_port: self
                                .web_bound_port()
                                .unwrap_or_else(|| self.settings.read().map(|s| s.http_port).unwrap_or(80)),
                        }
                    } else {
                        ProjectRunState::Stopped
                    }
                } else {
                    self.sleep_wake
                        .project_state_with_supervisor(&proj, Some(&self.supervisor))
                };
                (proj, state)
            })
            .collect()
    }

    pub fn add_project(
        &self,
        path: PathBuf,
        custom_domain: Option<String>,
        db_name: Option<String>,
        sync_env: bool,
    ) -> Result<ProjectRecord, EngineError> {
        let detected = StackDetector::detect(&path)?;
        let domain = custom_domain
            .as_deref()
            .filter(|d| !d.trim().is_empty())
            .map(ProjectRecord::normalize_domain)
            .unwrap_or(detected.suggested_domain);

        let record = {
            let mut guard = self
                .projects
                .write()
                .map_err(|_| EngineError::Runtime("Gagal mengunci daftar project".into()))?;
            if guard.iter().any(|p| p.domain == domain) {
                return Err(EngineError::Runtime(format!(
                    "Domain {domain} sudah terdaftar. Gunakan nama domain lain."
                )));
            }
            let slug = ProjectRecord::slugify(&detected.name);
            let id = ProjectStore::unique_id(&guard, &slug);
            let internal_port = if detected.needs_internal_port {
                Some(ProjectStore::allocate_internal_port(&guard))
            } else {
                None
            };
            let rec = ProjectRecord {
                id,
                name: detected.name,
                domain,
                root_path: path,
                docroot: detected.docroot,
                stack: detected.stack,
                internal_port,
                dev_command: detected.dev_command,
                db_name: db_name.filter(|s| !s.trim().is_empty()),
                auto_sleep: detected.needs_internal_port,
            };
            guard.push(rec.clone());
            ProjectStore::save_atomic(&self.paths.config_dir, &guard)?;
            rec
        };

        if sync_env {
            let maria_port = self
                .settings
                .read()
                .map(|s| s.mariadb_port)
                .unwrap_or(3306);
            if let Err(e) = EnvSync::sync_project_env(&record, maria_port) {
                self.log_hub.push(LogEntry::now(
                    ServiceId::Project(record.id.clone()),
                    true,
                    format!("Gagal auto-sync .env untuk {}: {e}", record.domain),
                ));
            }
        }

        self.log_hub.push(LogEntry::now(
            ServiceId::Velox,
            false,
            format!(
                "Project {} ({}) ditambahkan -> https://{}",
                record.name,
                record.stack.display_label(),
                record.domain
            ),
        ));
        Ok(record)
    }

    pub fn scan_and_import_www_projects(&self) -> Result<usize, EngineError> {
        let www = self.effective_www_dir();
        let mut added = 0usize;
        if let Ok(entries) = std::fs::read_dir(&www) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let already_registered = self
                    .projects
                    .read()
                    .ok()
                    .is_some_and(|list| list.iter().any(|p| p.root_path == path));
                if !already_registered && self.add_project(path, None, None, false).is_ok() {
                    added += 1;
                }
            }
        }
        Ok(added)
    }

    pub async fn remove_project(&self, id: &str) -> Result<(), EngineError> {
        let removed = {
            let mut guard = self
                .projects
                .write()
                .map_err(|_| EngineError::Runtime("Gagal mengunci daftar project".into()))?;
            let pos = guard
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| EngineError::Runtime("Project tidak ditemukan.".into()))?;
            let rec = guard.remove(pos);
            ProjectStore::save_atomic(&self.paths.config_dir, &guard)?;
            rec
        };

        let _ = self
            .sleep_wake
            .sleep_or_stop_project(&removed, &self.supervisor, false)
            .await;
        self.log_hub.push(LogEntry::now(
            ServiceId::Velox,
            false,
            format!("Project {} ({}) dihapus dari daftar.", removed.name, removed.domain),
        ));
        Ok(())
    }

    pub async fn wake_project(&self, id: &str) -> Result<(), EngineError> {
        let proj = self.find_project(id)?;
        if proj.stack.is_php_runtime() {
            return self.start_web_server().await;
        }
        self.sleep_wake
            .wake_project(&proj, Some(&self.supervisor), Some(&self.log_hub))
            .await
    }

    pub async fn sleep_project(&self, id: &str) -> Result<(), EngineError> {
        let proj = self.find_project(id)?;
        self.sleep_wake
            .sleep_or_stop_project(&proj, &self.supervisor, true)
            .await
    }

    pub async fn stop_project(&self, id: &str) -> Result<(), EngineError> {
        let proj = self.find_project(id)?;
        self.sleep_wake
            .sleep_or_stop_project(&proj, &self.supervisor, false)
            .await
    }

    pub fn sync_project_env(&self, id: &str) -> Result<PathBuf, EngineError> {
        let proj = self.find_project(id)?;
        let maria_port = self
            .settings
            .read()
            .map(|s| s.mariadb_port)
            .unwrap_or(3306);
        let env_path = EnvSync::sync_project_env(&proj, maria_port)?;
        self.log_hub.push(LogEntry::now(
            ServiceId::Project(proj.id.clone()),
            false,
            format!(".env disinkronkan untuk {} (port MySQL :{maria_port})", proj.domain),
        ));
        Ok(env_path)
    }

    pub fn is_hosts_synced(&self) -> bool {
        let domains: Vec<String> = self
            .projects
            .read()
            .map(|g| g.iter().map(|p| p.domain.clone()).collect())
            .unwrap_or_default();
        if domains.is_empty() {
            return true;
        }
        let Ok(hosts_bytes) = std::fs::read(HostsFileEditor::windows_hosts_path()) else {
            return false;
        };
        let hosts_text = String::from_utf8_lossy(&hosts_bytes);
        HostsFileEditor::contains_all_domains(&hosts_text, &domains)
    }

    fn find_project(&self, id: &str) -> Result<ProjectRecord, EngineError> {
        self.projects
            .read()
            .ok()
            .and_then(|list| list.iter().find(|p| p.id == id).cloned())
            .ok_or_else(|| EngineError::Runtime("Project tidak ditemukan.".into()))
    }

    pub async fn scan_project_routes(&self, id: &str) -> Result<Vec<DiscoveredRoute>, EngineError> {
        let proj = self.find_project(id)?;
        RouteScanner::discover_for_project(&proj, &self.paths).await
    }

    pub async fn execute_api_request(
        &self,
        spec: ApiRequestSpec,
    ) -> Result<ApiResponseSnapshot, EngineError> {
        let resp = self.api_runner.execute(&spec).await?;
        let _ = CollectionStore::record_history(
            &self.paths.collections_dir,
            spec,
            resp.status_code,
            resp.elapsed_ms,
        );
        Ok(resp)
    }

    pub fn list_api_collections(&self) -> Result<Vec<SavedCollection>, EngineError> {
        CollectionStore::load_all(&self.paths.collections_dir)
    }

    pub fn save_api_collection_item(
        &self,
        collection_name: &str,
        request: ApiRequestSpec,
    ) -> Result<Vec<SavedCollection>, EngineError> {
        CollectionStore::save_request(&self.paths.collections_dir, collection_name, request)
    }

    pub fn delete_api_collection_item(
        &self,
        collection_name: &str,
        request_id: &str,
    ) -> Result<Vec<SavedCollection>, EngineError> {
        CollectionStore::delete_request(&self.paths.collections_dir, collection_name, request_id)
    }

    pub fn list_api_history(&self) -> Result<Vec<HistoryEntry>, EngineError> {
        CollectionStore::load_history(&self.paths.collections_dir)
    }

    pub fn effective_db_port(&self) -> u16 {
        self.active_mariadb_port().unwrap_or_else(|| {
            self.settings
                .read()
                .map(|g| g.mariadb_port)
                .unwrap_or(3306)
        })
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
