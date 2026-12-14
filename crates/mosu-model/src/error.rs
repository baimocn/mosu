//! Unified error types and result alias for `mosu`.

use thiserror::Error;

/// Unified error type shared across `mosu` crates.
#[derive(Debug, Error)]
pub enum MosuError {
    /// Underlying filesystem or I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    /// Database open, query, or schema error.
    #[error("database error: {0}")]
    Database(String),

    /// Decryption, key derivation, or HMAC verification failure.
    #[error("crypto error: {0}")]
    Crypto(String),

    /// Message payload, XML, protobuf, or record parsing failure.
    #[error("parse error: {0}")]
    Parse(String),

    /// Requested account, session, message, or media item was not found.
    #[error("not found: {0}")]
    NotFound(String),

    /// Invalid query parameter or configuration value.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Operation not supported by the target data source.
    #[error("unsupported operation: {0}")]
    Unsupported(String),

    /// Catch-all error with contextual description.
    #[error("{0}")]
    Other(String),
}

/// Convenience result alias using [`MosuError`].
pub type Result<T> = std::result::Result<T, MosuError>;
