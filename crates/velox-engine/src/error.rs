use thiserror::Error;

#[derive(Debug, Error)]
pub enum PortError {
    #[error("Proses sistem (PID {0}) dilindungi dan tidak boleh dimatikan")]
    ProtectedProcess(u32),

    #[error("{0}")]
    OsError(String),

    #[error("Tidak menemukan port kosong mulai dari :{0}")]
    NoFreePortFound(u16),
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("{0}")]
    Io(#[from] std::io::Error),

    #[error("Format data tidak valid: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{0}")]
    Supervisor(String),

    #[error("{0}")]
    Port(#[from] PortError),

    #[error("{0}")]
    Runtime(String),

    #[error("{0}")]
    Ipc(String),
}
