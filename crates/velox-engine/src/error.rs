use thiserror::Error;

#[derive(Debug, Error)]
pub enum PortError {
    #[error("Refusing to terminate protected or self process PID {0}")]
    ProtectedProcess(u32),

    #[error("OS port query/control error: {0}")]
    OsError(String),

    #[error("No free TCP port found starting from {0}")]
    NoFreePortFound(u16),
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Process supervisor error: {0}")]
    Supervisor(String),

    #[error("Port Doctor error: {0}")]
    Port(#[from] PortError),

    #[error("Runtime bootstrap error: {0}")]
    Runtime(String),

    #[error("IPC error: {0}")]
    Ipc(String),
}
