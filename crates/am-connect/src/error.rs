//! Errors of Connect.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConnectError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("cryptography: {0}")]
    Crypto(&'static str),
}

pub type Result<T> = std::result::Result<T, ConnectError>;
