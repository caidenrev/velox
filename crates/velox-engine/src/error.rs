use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Process supervisor error: {0}")]
    Supervisor(String),

    #[error("Runtime bootstrap error: {0}")]
    Runtime(String),

    #[error("IPC error: {0}")]
    Ipc(String),
}
