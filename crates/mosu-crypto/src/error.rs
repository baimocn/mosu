//! Error types for `mosu-crypto`.

use thiserror::Error;

/// Errors returned by SQLCipher specification lookup, key parsing, verification, and decryption.
#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("unknown cipher spec: {0}")]
    UnknownSpec(String),

    #[error("key is empty")]
    EmptyKey,

    #[error("invalid key format: {0}")]
    InvalidKey(String),

    #[error("invalid hex key: {0}")]
    InvalidHex(#[from] hex::FromHexError),

    #[error("invalid raw key length: expected {expected} bytes, got {actual}")]
    InvalidRawKeyLength { expected: usize, actual: usize },

    #[error("invalid page number {0}: page numbers are 1-based")]
    InvalidPageNumber(u32),

    #[error("page buffer too small: expected at least {expected} bytes, got {actual}")]
    PageTooSmall { expected: usize, actual: usize },

    #[error("cipher decryption failed: {0}")]
    Cipher(String),

    #[error("no complete pages found (header or file length mismatch)")]
    EmptyOrTruncated,

    #[error(
        "page {pgno} HMAC verification failed ({mismatched} mismatched, allow_mismatch={allow_mismatch})"
    )]
    HmacMismatch {
        pgno: u32,
        mismatched: usize,
        allow_mismatch: usize,
    },

    #[error("page 1 does not start with SQLite header magic")]
    InvalidSqliteHeader,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
