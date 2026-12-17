use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::analytics::{HttpTrafficStats, WorkspaceAnalytics};
use crate::api_tester::{ApiRequestSpec, ApiResponseSnapshot, HistoryEntry, SavedCollection};
use crate::config::{AppSettings, ThemeMode};
use crate::db_studio::{
    render_erd_to_standalone_svg, CreateColumnDraft, DatabaseEntry, DbStudio, ErdSchema,
    RawSqlOutcome, TablePage, TableSummary,
};
use crate::desktop_actions::{
    open_config_in_editor, open_directory, open_local_url, open_mysql_terminal,
    open_velox_terminal, open_web_browser, resolve_directory_target, ConfigTarget, DirectoryTarget,
};
use crate::error::EngineError;
use crate::log_hub::{LogEntry, ServiceId};
use crate::net_trust::HostsFileEditor;
use crate::port_doctor::{PortDoctor, PortStatus};
use crate::project_creator::CreateProjectRequest;
use crate::projects::{ProjectRecord, ProjectRunState};
use crate::route_scanner::DiscoveredRoute;
use crate::runtimes::{DownloadProgress, PhpVersionSlot, RuntimeKind};
use crate::supervisor::ServiceState;
use crate::tunnel::TunnelInfo;
use crate::VeloxEngine;

const MAX_IPC_REQUEST_BYTES: u64 = 2 * 1024 * 1024;
const MAX_IPC_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub settings: AppSettings,
    pub data_root: PathBuf,
    pub www_dir: PathBuf,
    pub web_running: bool,
    pub web_bound_port: Option<u16>,
    pub daemon_pid: u32,
    pub php_installed: bool,
    pub mariadb_installed: bool,
    pub php_state: ServiceState,
    pub mariadb_state: ServiceState,
    pub proxy_state: ServiceState,
    pub daemon_memory_bytes: u64,
    pub ports: Vec<PortStatus>,
    pub download_progress: Option<DownloadProgress>,
    pub recent_logs: Vec<LogEntry>,
    pub analytics: WorkspaceAnalytics,
    pub http_traffic: HttpTrafficStats,
    pub projects: Vec<(ProjectRecord, ProjectRunState)>,
    pub hosts_synced: bool,
    pub php_versions: Vec<PhpVersionSlot>,
    pub active_tunnels: HashMap<String, TunnelInfo>,
    pub terminal_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    GetSnapshot,
    SetTheme(ThemeMode),
    StartCoreServices,
    StopAllServices,
    StartWebServer,
    StopWebServer,
    StartMariaDb,
    StopMariaDb,
    KillPortPid(u32),
    ShiftMariaDbPort,
    ShiftHttpPort,
    SetMariaDbPort(u16),
    SetHttpPort(u16),
    ResetDefaultPorts,
    InstallRuntime(RuntimeKind),
    InstallAllRuntimes,
    OpenWebBrowser,
    OpenLocalUrl(String),
    OpenWwwFolder,
    OpenDirectory(DirectoryTarget),
    OpenTerminal,
    OpenMySqlTerminal,
    OpenConfigFile(ConfigTarget),
    SetWwwDir(String),
    RefreshAnalytics,
    AddProject {
        path: PathBuf,
        domain: Option<String>,
        db_name: Option<String>,
        sync_env: bool,
    },
    ScanWwwProjects,
    RemoveProject(String),
    WakeProject(String),
    SleepProject(String),
    StopProject(String),
    SyncProjectEnv(String),
    RunElevatedNetSetup,
    ScanProjectRoutes(String),
    ExecuteApiRequest(ApiRequestSpec),
    ListApiCollections,
    SaveApiCollectionItem {
        collection: String,
        request: ApiRequestSpec,
    },
    DeleteApiCollectionItem {
        collection: String,
        request_id: String,
    },
    ListApiHistory,
    DbListDatabases,
    DbCreateDatabase(String),
    DbDropDatabase(String),
    DbListTables(String),
    DbCreateTable {
        database: String,
        table: String,
        columns: Vec<CreateColumnDraft>,
    },
    DbDropTable {
        database: String,
        table: String,
    },
    DbFetchTablePage {
        database: String,
        table: String,
        page: u32,
        page_size: u32,
        sort_col: Option<(String, bool)>,
    },
    DbInsertRow {
        database: String,
        table: String,
        values: Vec<(String, Option<String>)>,
    },
    DbUpdateRow {
        database: String,
        table: String,
        edits: Vec<(String, Option<String>)>,
        pk_matches: Vec<(String, String)>,
    },
    DbDeleteRow {
        database: String,
        table: String,
        pk_matches: Vec<(String, String)>,
    },
    DbExecuteRawSql {
        database: Option<String>,
        sql: String,
    },
    DbGetErdSchema(String),
    DbExportErdSvg {
        database: String,
        dest_path: PathBuf,
    },
    DbImportSqlDump {
        database: String,
        sql_path: PathBuf,
    },
    DbExportSqlDump {
        database: String,
        dest_path: PathBuf,
    },
    CreateNewProject(CreateProjectRequest),
    RunProjectCommand {
        cwd: PathBuf,
        command: String,
    },
    StopProjectCommand,
    SetProjectDevCommand {
        project_id: String,
        command: String,
    },
    StartProjectTunnel(String),
    StopProjectTunnel(String),
    InstallPhpVersion(String),
    SwitchPhpVersion(String),
    RecentLogs(Option<ServiceId>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcResponse {
    Snapshot(EngineSnapshot),
    Logs(Vec<LogEntry>),
    PortShifted(u16),
    Routes(Vec<DiscoveredRoute>),
    ApiResponse(ApiResponseSnapshot),
    ApiCollections(Vec<SavedCollection>),
    ApiHistory(Vec<HistoryEntry>),
    Databases(Vec<DatabaseEntry>),
    Tables(Vec<TableSummary>),
    TablePage(TablePage),
    SqlOutcome(RawSqlOutcome),
    ErdSchema(ErdSchema),
    ExportedPath(PathBuf),
    TunnelStarted(TunnelInfo),
    Ack,
    Error(String),
}

#[derive(Debug, Serialize, Deserialize)]
struct WireEnvelope {
    token: String,
    request: IpcRequest,
}

pub struct IpcServer {
    port: u16,
    accept_task: JoinHandle<()>,
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.accept_task.abort();
    }
}

impl IpcServer {
    pub async fn bind_loopback(
        engine: Arc<VeloxEngine>,
        session_file: &Path,
    ) -> Result<Self, EngineError> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let token = generate_session_token()?;

        if let Some(parent) = session_file.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_file = session_file.with_extension("json.tmp");
        let info = SessionInfo {
            port,
            token: token.clone(),
        };
        {
            let mut f = File::create(&tmp_file)?;
            f.write_all(&serde_json::to_vec_pretty(&info)?)?;
            f.sync_all()?;
        }
        fs::rename(&tmp_file, session_file)?;

        let expected_token = Arc::new(token);
        let accept_task = tokio::spawn(async move {
            loop {
                let Ok((stream, _addr)) = listener.accept().await else {
                    break;
                };
                let eng = engine.clone();
                let tok = expected_token.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, eng, &tok).await;
                });
            }
        });

        Ok(Self { port, accept_task })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

fn generate_session_token() -> Result<String, EngineError> {
    let mut raw = [0u8; 32];
    getrandom::getrandom(&mut raw)
        .map_err(|e| EngineError::Ipc(format!("OS CSPRNG token generation failed: {e}")))?;
    let mut hex = String::with_capacity(64);
    for b in raw {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn capture_snapshot(engine: &VeloxEngine) -> EngineSnapshot {
    let settings = engine
        .settings
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let ports = engine.watched_port_report().unwrap_or_default();
    let download_progress = engine.bootstrap_progress_rx.borrow().clone();
    let mut recent_logs = engine.log_hub.recent(None);
    if recent_logs.len() > 120 {
        recent_logs = recent_logs.split_off(recent_logs.len() - 120);
    }
    let web_bound_port = engine.web_bound_port();
    let analytics = engine.analytics_snapshot();
    let http_traffic = engine.traffic.snapshot();
    let projects = engine.list_projects_with_states();
    let hosts_synced = engine.is_hosts_synced();

    EngineSnapshot {
        settings,
        data_root: engine.paths.root.clone(),
        www_dir: engine.effective_www_dir(),
        web_running: web_bound_port.is_some(),
        web_bound_port,
        daemon_pid: std::process::id(),
        php_installed: engine.is_runtime_installed(RuntimeKind::Php),
        mariadb_installed: engine.is_runtime_installed(RuntimeKind::MariaDb),
        php_state: engine.service_state(&ServiceId::PhpFastCgi),
        mariadb_state: engine.service_state(&ServiceId::MariaDb),
        proxy_state: engine.service_state(&ServiceId::Proxy),
        daemon_memory_bytes: engine.daemon_memory_bytes(),
        ports,
        download_progress,
        recent_logs,
        analytics,
        http_traffic,
        projects,
        hosts_synced,
        php_versions: engine.php_versions(),
        active_tunnels: engine.tunnels.active_tunnels(),
        terminal_running: engine.is_terminal_running(),
    }
}

async fn capture_snapshot_async(engine: Arc<VeloxEngine>) -> EngineSnapshot {
    let fallback_root = engine.paths.root.clone();
    let fallback_www = engine.effective_www_dir();
    tokio::task::spawn_blocking(move || capture_snapshot(&engine))
        .await
        .unwrap_or_else(|_| EngineSnapshot {
            settings: AppSettings::default(),
            data_root: fallback_root,
            www_dir: fallback_www,
            web_running: false,
            web_bound_port: None,
            daemon_pid: std::process::id(),
            php_installed: false,
            mariadb_installed: false,
            php_state: ServiceState::Stopped,
            mariadb_state: ServiceState::Stopped,
            proxy_state: ServiceState::Stopped,
            daemon_memory_bytes: 0,
            ports: Vec::new(),
            download_progress: None,
            recent_logs: Vec::new(),
            analytics: WorkspaceAnalytics::default(),
            http_traffic: HttpTrafficStats::default(),
            projects: Vec::new(),
            hosts_synced: true,
            php_versions: Vec::new(),
            active_tunnels: HashMap::new(),
            terminal_running: false,
        })
}

async fn handle_connection(
    stream: TcpStream,
    engine: Arc<VeloxEngine>,
    expected_token: &str,
) -> Result<(), EngineError> {
    let (reader, mut writer) = stream.into_split();
    let mut limited = BufReader::new(reader.take(MAX_IPC_REQUEST_BYTES));
    let mut line = String::new();
    let read_bytes = limited.read_line(&mut line).await?;
    if read_bytes == 0 {
        return Ok(());
    }

    let response = match serde_json::from_str::<WireEnvelope>(line.trim_end()) {
        Err(e) => IpcResponse::Error(format!("malformed IPC request: {e}")),
        Ok(env) if !constant_time_eq(env.token.as_bytes(), expected_token.as_bytes()) => {
            IpcResponse::Error("unauthorized IPC session token".into())
        }
        Ok(env) => dispatch_request(engine, env.request).await,
    };

    let mut encoded = serde_json::to_vec(&response)?;
    encoded.push(b'\n');
    writer.write_all(&encoded).await?;
    writer.flush().await?;
    Ok(())
}

async fn dispatch_request(engine: Arc<VeloxEngine>, request: IpcRequest) -> IpcResponse {
    match request {
        IpcRequest::GetSnapshot => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
        IpcRequest::SetTheme(mode) => match engine.set_theme(mode) {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StartCoreServices => match engine.start_core_services().await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StopAllServices => match engine.stop_all_services().await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StartWebServer => match engine.start_web_server().await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StopWebServer => match engine.stop_web_server().await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StartMariaDb => match engine.start_mariadb().await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StopMariaDb => match engine.stop_mariadb().await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::KillPortPid(pid) => {
            let self_pid = std::process::id();
            let kill_res =
                tokio::task::spawn_blocking(move || PortDoctor::kill_process(pid, self_pid)).await;
            match kill_res {
                Ok(Ok(())) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
                Ok(Err(e)) => IpcResponse::Error(e.to_string()),
                Err(e) => IpcResponse::Error(format!("Gagal menghentikan proses: {e}")),
            }
        }
        IpcRequest::ShiftMariaDbPort => match engine.shift_mariadb_port().await {
            Ok(port) => IpcResponse::PortShifted(port),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::ShiftHttpPort => match engine.shift_http_port().await {
            Ok(port) => IpcResponse::PortShifted(port),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::SetMariaDbPort(port) => match engine.set_mariadb_port(port).await {
            Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::SetHttpPort(port) => match engine.set_http_port(port).await {
            Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::ResetDefaultPorts => match engine.reset_default_ports().await {
            Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::InstallRuntime(kind) => {
            if engine.is_install_in_progress() {
                return IpcResponse::Error(
                    "Proses instalasi runtime lain sedang berjalan, tunggu sebentar...".into(),
                );
            }
            let eng = engine.clone();
            tokio::spawn(async move {
                let _ = eng.install_runtime(kind).await;
            });
            IpcResponse::Ack
        }
        IpcRequest::InstallAllRuntimes => {
            if engine.is_install_in_progress() {
                return IpcResponse::Error(
                    "Proses instalasi runtime sedang berjalan, tunggu sebentar...".into(),
                );
            }
            let eng = engine.clone();
            tokio::spawn(async move {
                let _ = eng.install_all_missing_runtimes().await;
            });
            IpcResponse::Ack
        }
        IpcRequest::OpenWebBrowser => {
            let port = engine
                .web_bound_port()
                .unwrap_or_else(|| engine.settings.read().map(|s| s.http_port).unwrap_or(80));
            match open_web_browser(port) {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::OpenLocalUrl(url) => match open_local_url(&url) {
            Ok(()) => IpcResponse::Ack,
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::OpenWwwFolder => {
            let www = engine.effective_www_dir();
            match open_directory(&www) {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::OpenDirectory(target) => {
            let www = engine.effective_www_dir();
            let mut active_paths = engine.paths.clone();
            active_paths.bin_php = engine.active_php_dir();
            let dir = resolve_directory_target(&active_paths, &www, target);
            match open_directory(&dir) {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::OpenTerminal => {
            let www = engine.effective_www_dir();
            let mut active_paths = engine.paths.clone();
            active_paths.bin_php = engine.active_php_dir();
            match open_velox_terminal(&active_paths, &www) {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::OpenMySqlTerminal => {
            let www = engine.effective_www_dir();
            let maria_port = engine
                .active_mariadb_port()
                .or_else(|| engine.settings.read().ok().map(|s| s.mariadb_port))
                .unwrap_or(3306);
            let mut active_paths = engine.paths.clone();
            active_paths.bin_php = engine.active_php_dir();
            match open_mysql_terminal(&active_paths, &www, maria_port) {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::OpenConfigFile(target) => {
            let maria_port = engine
                .settings
                .read()
                .map(|s| s.mariadb_port)
                .unwrap_or(3306);
            let mut active_paths = engine.paths.clone();
            active_paths.bin_php = engine.active_php_dir();
            match open_config_in_editor(&active_paths, maria_port, target) {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::SetWwwDir(path_str) => match engine.set_www_dir(&path_str).await {
            Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::RefreshAnalytics => {
            let eng = engine.clone();
            let _ = tokio::task::spawn_blocking(move || eng.refresh_analytics()).await;
            IpcResponse::Snapshot(capture_snapshot_async(engine).await)
        }
        IpcRequest::AddProject {
            path,
            domain,
            db_name,
            sync_env,
        } => match engine.add_project(path, domain, db_name, sync_env) {
            Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::ScanWwwProjects => match engine.scan_and_import_www_projects() {
            Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::RemoveProject(id) => {
            engine.stop_project_tunnel(&id).await;
            match engine.remove_project(&id).await {
                Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::WakeProject(id) => match engine.wake_project(&id).await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::SleepProject(id) => match engine.sleep_project(&id).await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StopProject(id) => match engine.stop_project(&id).await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::SyncProjectEnv(id) => match engine.sync_project_env(&id) {
            Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::RunElevatedNetSetup => match HostsFileEditor::launch_elevated_net_setup(
            &engine.paths.config_dir,
            &engine.paths.certs_dir,
        ) {
            Ok(()) => IpcResponse::Ack,
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::ScanProjectRoutes(id) => match engine.scan_project_routes(&id).await {
            Ok(routes) => IpcResponse::Routes(routes),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::ExecuteApiRequest(spec) => match engine.execute_api_request(spec).await {
            Ok(resp) => IpcResponse::ApiResponse(resp),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::ListApiCollections => match engine.list_api_collections() {
            Ok(cols) => IpcResponse::ApiCollections(cols),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::SaveApiCollectionItem {
            collection,
            request,
        } => match engine.save_api_collection_item(&collection, request) {
            Ok(cols) => IpcResponse::ApiCollections(cols),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::DeleteApiCollectionItem {
            collection,
            request_id,
        } => match engine.delete_api_collection_item(&collection, &request_id) {
            Ok(cols) => IpcResponse::ApiCollections(cols),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::ListApiHistory => match engine.list_api_history() {
            Ok(hist) => IpcResponse::ApiHistory(hist),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::DbListDatabases => {
            let port = engine.effective_db_port();
            match DbStudio::list_databases(&engine.paths, port).await {
                Ok(list) => IpcResponse::Databases(list),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbCreateDatabase(name) => {
            let port = engine.effective_db_port();
            match DbStudio::create_database(&engine.paths, port, &name).await {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbDropDatabase(name) => {
            let port = engine.effective_db_port();
            match DbStudio::drop_database(&engine.paths, port, &name).await {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbListTables(db) => {
            let port = engine.effective_db_port();
            match DbStudio::list_tables(&engine.paths, port, &db).await {
                Ok(tables) => IpcResponse::Tables(tables),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbCreateTable {
            database,
            table,
            columns,
        } => {
            let port = engine.effective_db_port();
            match DbStudio::create_table(&engine.paths, port, &database, &table, &columns).await {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbDropTable { database, table } => {
            let port = engine.effective_db_port();
            match DbStudio::drop_table(&engine.paths, port, &database, &table).await {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbFetchTablePage {
            database,
            table,
            page,
            page_size,
            sort_col,
        } => {
            let port = engine.effective_db_port();
            let sort_ref = sort_col.as_ref().map(|(c, a)| (c.as_str(), *a));
            match DbStudio::fetch_rows_paginated(
                &engine.paths,
                port,
                &database,
                &table,
                page,
                page_size,
                sort_ref,
            )
            .await
            {
                Ok(tp) => IpcResponse::TablePage(tp),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbInsertRow {
            database,
            table,
            values,
        } => {
            let port = engine.effective_db_port();
            match DbStudio::insert_row(&engine.paths, port, &database, &table, &values).await {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbUpdateRow {
            database,
            table,
            edits,
            pk_matches,
        } => {
            let port = engine.effective_db_port();
            match DbStudio::update_row(&engine.paths, port, &database, &table, &edits, &pk_matches)
                .await
            {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbDeleteRow {
            database,
            table,
            pk_matches,
        } => {
            let port = engine.effective_db_port();
            match DbStudio::delete_row(&engine.paths, port, &database, &table, &pk_matches).await {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbExecuteRawSql { database, sql } => {
            let port = engine.effective_db_port();
            match DbStudio::execute_raw_sql(&engine.paths, port, database.as_deref(), &sql).await {
                Ok(out) => IpcResponse::SqlOutcome(out),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbGetErdSchema(db) => {
            let port = engine.effective_db_port();
            match DbStudio::build_erd_schema(&engine.paths, port, &db).await {
                Ok(schema) => IpcResponse::ErdSchema(schema),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbExportErdSvg {
            database,
            dest_path,
        } => {
            let port = engine.effective_db_port();
            match DbStudio::build_erd_schema(&engine.paths, port, &database).await {
                Ok(schema) => {
                    let svg = render_erd_to_standalone_svg(&schema);
                    if let Some(parent) = dest_path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    match fs::write(&dest_path, svg.as_bytes()) {
                        Ok(()) => IpcResponse::ExportedPath(dest_path),
                        Err(e) => IpcResponse::Error(e.to_string()),
                    }
                }
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbImportSqlDump { database, sql_path } => {
            let port = engine.effective_db_port();
            match DbStudio::import_sql_file(&engine.paths, port, &database, &sql_path).await {
                Ok(()) => IpcResponse::Ack,
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::DbExportSqlDump {
            database,
            dest_path,
        } => {
            let port = engine.effective_db_port();
            match DbStudio::export_sql_file(&engine.paths, port, &database, &dest_path).await {
                Ok(p) => IpcResponse::ExportedPath(p),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::CreateNewProject(req) => {
            if let Err(e) = crate::project_creator::validate_project_slug(&req.name) {
                return IpcResponse::Error(e.to_string());
            }
            let eng = engine.clone();
            tokio::spawn(async move {
                if let Err(e) = eng.create_new_project(req).await {
                    eng.log_hub.push(LogEntry::now(
                        ServiceId::Project("terminal".into()),
                        true,
                        format!("Pembuatan project gagal: {e}"),
                    ));
                }
            });
            IpcResponse::Ack
        }
        IpcRequest::RunProjectCommand { cwd, command } => {
            match engine.run_project_command(cwd, command).await {
                Ok(_) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
                Err(e) => IpcResponse::Error(e.to_string()),
            }
        }
        IpcRequest::StopProjectCommand => {
            engine.stop_project_command().await;
            IpcResponse::Snapshot(capture_snapshot_async(engine).await)
        }
        IpcRequest::SetProjectDevCommand {
            project_id,
            command,
        } => match engine.set_project_dev_command(&project_id, command) {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StartProjectTunnel(id) => match engine.start_project_tunnel(&id).await {
            Ok(info) => IpcResponse::TunnelStarted(info),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::StopProjectTunnel(id) => {
            engine.stop_project_tunnel(&id).await;
            IpcResponse::Snapshot(capture_snapshot_async(engine).await)
        }
        IpcRequest::InstallPhpVersion(ver) => {
            if engine.is_install_in_progress() {
                return IpcResponse::Error(
                    "Proses instalasi runtime lain sedang berjalan, tunggu sebentar...".into(),
                );
            }
            let eng = engine.clone();
            tokio::spawn(async move {
                let _ = eng.install_php_version(&ver).await;
            });
            IpcResponse::Ack
        }
        IpcRequest::SwitchPhpVersion(ver) => match engine.switch_php_version(&ver).await {
            Ok(()) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::RecentLogs(filter) => {
            IpcResponse::Logs(engine.log_hub.recent(filter.as_ref()))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcClient {
    port: u16,
    token: String,
}

impl IpcClient {
    pub fn new(port: u16, token: String) -> Self {
        Self { port, token }
    }

    pub fn from_session_file(session_file: &Path) -> Result<Self, EngineError> {
        let raw = fs::read(session_file)?;
        let info: SessionInfo = serde_json::from_slice(&raw)?;
        Ok(Self {
            port: info.port,
            token: info.token,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub async fn call(&self, request: IpcRequest) -> Result<IpcResponse, EngineError> {
        let timeout_secs = match &request {
            IpcRequest::CreateNewProject(_) => 360,
            _ => 200,
        };
        tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), async {
            let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await?;
            let env = WireEnvelope {
                token: self.token.clone(),
                request,
            };
            let mut payload = serde_json::to_vec(&env)?;
            payload.push(b'\n');
            stream.write_all(&payload).await?;
            stream.flush().await?;

            let mut reader = BufReader::new(stream.take(MAX_IPC_RESPONSE_BYTES));
            let mut resp_line = String::new();
            reader.read_line(&mut resp_line).await?;
            if resp_line.is_empty() {
                return Err(EngineError::Ipc(
                    "Koneksi ke service Velox terputus".into(),
                ));
            }

            let resp: IpcResponse = serde_json::from_str(resp_line.trim_end())?;
            if let IpcResponse::Error(msg) = resp {
                return Err(EngineError::Ipc(msg));
            }
            Ok(resp)
        })
        .await
        .map_err(|_| {
            EngineError::Ipc("Permintaan ke service Velox melebihi batas waktu (timeout).".into())
        })?
    }

    pub async fn get_snapshot(&self) -> Result<EngineSnapshot, EngineError> {
        match self.call(IpcRequest::GetSnapshot).await? {
            IpcResponse::Snapshot(s) => Ok(s),
            other => Err(EngineError::Ipc(format!("unexpected response: {other:?}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::VeloxPaths;

    #[tokio::test]
    async fn ipc_roundtrips_snapshot_and_rejects_bad_token() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        let engine = VeloxEngine::new(paths.clone()).unwrap();
        let session_file = paths.config_dir.join("session.json");

        let _server = IpcServer::bind_loopback(engine, &session_file)
            .await
            .unwrap();
        let client = IpcClient::from_session_file(&session_file).unwrap();

        let snap = client.get_snapshot().await.unwrap();
        assert_eq!(snap.settings.mariadb_port, 3306);
        assert!(!snap.recent_logs.is_empty());

        let updated = client
            .call(IpcRequest::SetTheme(ThemeMode::Dark))
            .await
            .unwrap();
        assert!(matches!(
            updated,
            IpcResponse::Snapshot(s) if s.settings.theme == ThemeMode::Dark
        ));

        let bad_client = IpcClient::new(client.port(), "wrong-token".into());
        assert!(bad_client.get_snapshot().await.is_err());
    }

    #[tokio::test]
    async fn adds_lists_and_removes_project_over_ipc() {
        let tmp = tempfile::tempdir().unwrap();
        let proj_dir = tmp.path().join("toko-kampus");
        fs::create_dir_all(proj_dir.join("public")).unwrap();
        fs::write(proj_dir.join("artisan"), "<?php").unwrap();
        fs::write(proj_dir.join("public/index.php"), "<?php").unwrap();

        let paths = VeloxPaths::resolve(tmp.path(), tmp.path());
        let engine = VeloxEngine::new(paths.clone()).unwrap();
        let session_file = paths.config_dir.join("session.json");
        let _server = IpcServer::bind_loopback(engine, &session_file)
            .await
            .unwrap();
        let client = IpcClient::from_session_file(&session_file).unwrap();

        let added = client
            .call(IpcRequest::AddProject {
                path: proj_dir.clone(),
                domain: Some("kampus.test".into()),
                db_name: Some("kampus_db".into()),
                sync_env: true,
            })
            .await
            .unwrap();
        let IpcResponse::Snapshot(snap) = added else {
            panic!("expected snapshot");
        };
        assert_eq!(snap.projects.len(), 1);
        assert_eq!(snap.projects[0].0.domain, "kampus.test");
        let proj_id = snap.projects[0].0.id.clone();

        let removed = client
            .call(IpcRequest::RemoveProject(proj_id))
            .await
            .unwrap();
        let IpcResponse::Snapshot(after) = removed else {
            panic!("expected snapshot");
        };
        assert!(after.projects.is_empty());
    }
}
