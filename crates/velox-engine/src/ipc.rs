use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::config::{AppSettings, ThemeMode};
use crate::error::EngineError;
use crate::log_hub::{LogEntry, ServiceId};
use crate::port_doctor::{PortDoctor, PortStatus};
use crate::runtimes::{DownloadProgress, RuntimeKind};
use crate::supervisor::ServiceState;
use crate::VeloxEngine;

const MAX_IPC_FRAME_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub settings: AppSettings,
    pub php_installed: bool,
    pub mariadb_installed: bool,
    pub php_state: ServiceState,
    pub mariadb_state: ServiceState,
    pub proxy_state: ServiceState,
    pub daemon_memory_bytes: u64,
    pub ports: Vec<PortStatus>,
    pub download_progress: Option<DownloadProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    GetSnapshot,
    SetTheme(ThemeMode),
    StartCoreServices,
    StopAllServices,
    KillPortPid(u32),
    ShiftMariaDbPort,
    InstallRuntime(RuntimeKind),
    RecentLogs(Option<ServiceId>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcResponse {
    Snapshot(EngineSnapshot),
    Logs(Vec<LogEntry>),
    PortShifted(u16),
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

    EngineSnapshot {
        settings,
        php_installed: engine.is_runtime_installed(RuntimeKind::Php),
        mariadb_installed: engine.is_runtime_installed(RuntimeKind::MariaDb),
        php_state: engine.service_state(&ServiceId::PhpFastCgi),
        mariadb_state: engine.service_state(&ServiceId::MariaDb),
        proxy_state: engine.service_state(&ServiceId::Proxy),
        daemon_memory_bytes: engine.daemon_memory_bytes(),
        ports,
        download_progress,
    }
}

async fn capture_snapshot_async(engine: Arc<VeloxEngine>) -> EngineSnapshot {
    tokio::task::spawn_blocking(move || capture_snapshot(&engine))
        .await
        .unwrap_or_else(|_| EngineSnapshot {
            settings: AppSettings::default(),
            php_installed: false,
            mariadb_installed: false,
            php_state: ServiceState::Stopped,
            mariadb_state: ServiceState::Stopped,
            proxy_state: ServiceState::Stopped,
            daemon_memory_bytes: 0,
            ports: Vec::new(),
            download_progress: None,
        })
}

async fn handle_connection(
    stream: TcpStream,
    engine: Arc<VeloxEngine>,
    expected_token: &str,
) -> Result<(), EngineError> {
    let (reader, mut writer) = stream.into_split();
    let mut limited = BufReader::new(reader.take(MAX_IPC_FRAME_BYTES));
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
        IpcRequest::KillPortPid(pid) => {
            let self_pid = std::process::id();
            let kill_res =
                tokio::task::spawn_blocking(move || PortDoctor::kill_process(pid, self_pid)).await;
            match kill_res {
                Ok(Ok(())) => IpcResponse::Snapshot(capture_snapshot_async(engine).await),
                Ok(Err(e)) => IpcResponse::Error(e.to_string()),
                Err(e) => IpcResponse::Error(format!("kill task panicked: {e}")),
            }
        }
        IpcRequest::ShiftMariaDbPort => match engine.shift_mariadb_port().await {
            Ok(port) => IpcResponse::PortShifted(port),
            Err(e) => IpcResponse::Error(e.to_string()),
        },
        IpcRequest::InstallRuntime(kind) => {
            if engine.is_install_in_progress() {
                return IpcResponse::Error(
                    "Another runtime installation is already in progress".into(),
                );
            }
            let eng = engine.clone();
            tokio::spawn(async move {
                let _ = eng.install_runtime(kind).await;
            });
            IpcResponse::Ack
        }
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
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await?;
        let env = WireEnvelope {
            token: self.token.clone(),
            request,
        };
        let mut payload = serde_json::to_vec(&env)?;
        payload.push(b'\n');
        stream.write_all(&payload).await?;
        stream.flush().await?;

        let mut reader = BufReader::new(stream.take(MAX_IPC_FRAME_BYTES));
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).await?;
        if resp_line.is_empty() {
            return Err(EngineError::Ipc(
                "daemon closed IPC connection without response".into(),
            ));
        }

        let resp: IpcResponse = serde_json::from_str(resp_line.trim_end())?;
        if let IpcResponse::Error(msg) = resp {
            return Err(EngineError::Ipc(msg));
        }
        Ok(resp)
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
}
