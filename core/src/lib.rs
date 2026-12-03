//! Shared core of Tether Link's desktop side. See docs/PROTOCOL.md.
pub mod conf;
pub mod sframe;
pub mod frame;
pub mod hub;
pub mod identity;
pub mod pairing;
pub mod peer;
pub mod signal;
pub mod vlink;
pub mod store;
pub mod tls;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("tls: {0}")]
    Tls(#[from] rustls::Error),
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("certificate: {0}")]
    Cert(#[from] rcgen::Error),
    #[error("protocol: {0}")]
    Protocol(String),
}
pub type Result<T> = std::result::Result<T, Error>;

pub fn proto(msg: impl Into<String>) -> Error {
    Error::Protocol(msg.into())
}
