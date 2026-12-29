//! QQ NT 1024-byte proprietary database wrapper identification.
//!
//! Aligned with `core/qqnt_wrapper.py`:
//! - Offset `0x000`: `SQLite header 3\0` (instead of standard `SQLite format 3\0`)
//! - Offset `0x020`: `QQ_NT DB` marker + metadata (and optional 8-char mobile `rand`)
//! - Offset `0x400` (`HEADER_LEN = 1024`): start of SQLCipher stream; its first 16 bytes are the real salt.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use mosu_model::{MosuError, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// Length of the QQ NT proprietary header preceding the SQLCipher stream.
pub const HEADER_LEN: usize = 1024;

/// Standard SQLite 3 database header magic.
pub const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// QQ NT modified header magic.
pub const QQ_MAGIC: &[u8; 16] = b"SQLite header 3\0";

/// QQ NT marker tag inside the 1024-byte header.
pub const QQ_TAG: &[u8] = b"QQ_NT DB";

/// Parsed metadata from a QQ NT database header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QQHeader {
    pub header_len: usize,
    pub salt: [u8; 16],
    /// Readable marker extracted from the header (e.g. `HMAC_SHA1`).
    pub marker: String,
    /// Optional 8-character mobile random string appearing after `QQ_NT DB`.
    pub rand: String,
}

impl QQHeader {
    /// Returns `true` when the header length matches [`HEADER_LEN`] and the 16-byte salt is populated.
    #[must_use]
    pub const fn ok(&self) -> bool {
        self.header_len == HEADER_LEN && self.salt.len() == 16
    }

    /// Lowercase hexadecimal representation of the 16-byte database salt.
    #[must_use]
    pub fn salt_hex(&self) -> String {
        hex::encode(self.salt)
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn marker_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(HMAC_SHA\d+)").expect("valid marker regex"))
}

fn rand_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"QQ_NT DB\s+([A-Za-z0-9]{8})").expect("valid rand regex"))
}

/// Identifies a QQ NT database file and extracts its 1024-byte wrapper metadata and 16-byte salt.
///
/// Never mutates the file. Returns [`MosuError::Crypto`] when the file is missing, truncated,
/// or does not match the QQ NT wrapper signature.
pub fn sniff(path: impl AsRef<Path>) -> Result<QQHeader> {
    let p = path.as_ref();
    if !p.exists() {
        return Err(MosuError::Crypto(format!(
            "QQ NT 文件不存在: {}",
            p.display()
        )));
    }

    let meta = std::fs::metadata(p)
        .map_err(|e| MosuError::Crypto(format!("无法读取文件元信息 {}: {e}", p.display())))?;
    let size = meta.len();
    if size <= HEADER_LEN as u64 {
        return Err(MosuError::Crypto(format!(
            "文件太短（{size} 字节），不足一个 QQ NT 头"
        )));
    }

    let mut file = File::open(p)
        .map_err(|e| MosuError::Crypto(format!("无法打开文件 {}: {e}", p.display())))?;
    let mut buf = [0u8; HEADER_LEN + 16];
    let mut read_total = 0usize;
    while read_total < buf.len() {
        let n = file
            .read(&mut buf[read_total..])
            .map_err(|e| MosuError::Crypto(format!("读取文件头失败 {}: {e}", p.display())))?;
        if n == 0 {
            break;
        }
        read_total += n;
    }

    if read_total < HEADER_LEN {
        return Err(MosuError::Crypto(format!(
            "文件太短（{read_total} 字节），不足一个 QQ NT 头"
        )));
    }

    let head = &buf[..HEADER_LEN];
    if !(head.starts_with(QQ_MAGIC) || head.starts_with(SQLITE_MAGIC)) {
        return Err(MosuError::Crypto(
            "文件头既不是 'SQLite header 3' 也不是 'SQLite format 3'".to_owned(),
        ));
    }
    if !contains_subslice(head, QQ_TAG) && head.starts_with(SQLITE_MAGIC) {
        return Err(MosuError::Crypto(
            "像是普通 SQLite/微信库，没有 'QQ_NT DB' 标记".to_owned(),
        ));
    }
    if read_total < HEADER_LEN + 16 {
        return Err(MosuError::Crypto(
            "取不到 salt（文件可能被截断）".to_owned(),
        ));
    }

    let mut salt = [0u8; 16];
    salt.copy_from_slice(&buf[HEADER_LEN..HEADER_LEN + 16]);

    // Decode header bytes as Latin-1 so every byte maps 1:1 to a Unicode scalar without loss.
    let text: String = head.iter().map(|&b| char::from(b)).collect();
    let marker = marker_regex()
        .captures(&text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
        .unwrap_or_default();
    let rand = rand_regex()
        .captures(&text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
        .unwrap_or_default();

    Ok(QQHeader {
        header_len: HEADER_LEN,
        salt,
        marker,
        rand,
    })
}

/// Returns `true` if `path` is a valid QQ NT encrypted database file.
#[must_use]
pub fn is_qqnt(path: impl AsRef<Path>) -> bool {
    sniff(path).is_ok()
}
