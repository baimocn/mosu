//! Cross-platform QQ NT database discovery, inspection, key verification, and decryption.
//!
//! Aligned with `core/qqnt.py`. All cryptographic primitives delegate to `mosu_crypto::QQ_NT`.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use mosu_crypto::{QQ_NT, VerifyReport, decrypt_file, parse_key, verify_key};
use mosu_model::{MosuError, Result};
use serde::{Deserialize, Serialize};

use crate::wrapper::sniff;

/// Canonical QQ NT message database filename.
pub const DB_NAME: &str = "nt_msg.db";

/// Default HMAC mismatch tolerance when unlocking a QQ NT database.
pub const DEFAULT_ALLOW_MISMATCH: usize = 2;

/// Metadata summary returned by [`info`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbInfo {
    pub path: PathBuf,
    pub bytes: u64,
    pub header_len: usize,
    pub salt: String,
    pub marker: String,
    pub rand: String,
    pub spec_name: String,
    pub page_size: usize,
    pub reserve: usize,
    pub kdf_iter: u32,
    pub kdf_hash: String,
    pub mac_hash: String,
}

/// Summary returned by [`unlock`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockReport {
    pub out: PathBuf,
    pub pages: usize,
    pub mismatched: usize,
    pub bytes: u64,
    pub spec: String,
    pub header_len: usize,
    pub salt: String,
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(PathBuf::from))
    }
    #[cfg(not(target_os = "windows"))]
    {
        env::var_os("HOME").map(PathBuf::from)
    }
}

/// Returns existing platform-default candidate directories where QQ NT stores its data.
///
/// Only lists directories that currently exist on disk; never creates directories.
#[must_use]
pub fn default_db_dirs() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let home = home_dir();

    #[cfg(target_os = "windows")]
    {
        let base = env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join("AppData").join("Roaming")));
        if let Some(base) = base {
            candidates.push(base.join("Tencent").join("QQNT"));
            candidates.push(base.join("QQ"));
            candidates.push(base.join("Tencent").join("QQ"));
        }
        if let Some(h) = home.as_ref() {
            candidates.push(h.join("Documents").join("Tencent Files"));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(h) = home.as_ref() {
            candidates.push(h.join("Library/Application Support/QQ"));
            candidates.push(
                h.join("Library/Containers/com.tencent.qq/Data/Library/Application Support/QQ"),
            );
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(h) = home.as_ref() {
            candidates.push(h.join(".config/QQ"));
            candidates.push(h.join(".local/share/QQ"));
            candidates.push(h.join("Documents/Tencent Files"));
        }
        candidates.push(PathBuf::from("/opt/QQ/resources/app"));
    }

    candidates.into_iter().filter(|p| p.exists()).collect()
}

fn collect_nt_msg_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_nt_msg_files(&path, out);
        } else if ft.is_file() && entry.file_name() == DB_NAME {
            out.push(path);
        }
    }
}

/// Recursively locates `nt_msg.db` files under `root` (or [`default_db_dirs`] if `None`),
/// deduplicated and sorted descending by file size.
#[must_use]
pub fn locate(root: Option<&Path>) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = match root {
        Some(r) => vec![r.to_path_buf()],
        None => default_db_dirs(),
    };

    let mut raw_hits = Vec::new();
    for r in roots {
        if r.is_file() && r.file_name().and_then(|n| n.to_str()) == Some(DB_NAME) {
            raw_hits.push(r);
        } else if r.is_dir() {
            collect_nt_msg_files(&r, &mut raw_hits);
        }
    }

    let mut seen = HashSet::new();
    let mut hits: Vec<PathBuf> = raw_hits
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect();

    hits.sort_by(|a, b| {
        let sa = fs::metadata(a).map(|m| m.len()).unwrap_or(0);
        let sb = fs::metadata(b).map(|m| m.len()).unwrap_or(0);
        sb.cmp(&sa).then_with(|| a.cmp(b))
    });
    hits
}

/// Inspects a QQ NT database without decrypting it.
pub fn info(path: impl AsRef<Path>) -> Result<DbInfo> {
    let p = path.as_ref();
    let header = sniff(p)?;
    let bytes = fs::metadata(p)?.len();
    Ok(DbInfo {
        path: p.to_path_buf(),
        bytes,
        header_len: header.header_len,
        salt: header.salt_hex(),
        marker: header.marker,
        rand: header.rand,
        spec_name: QQ_NT.name().to_owned(),
        page_size: QQ_NT.page_size(),
        reserve: QQ_NT.reserve(),
        kdf_iter: QQ_NT.kdf_iter(),
        kdf_hash: QQ_NT.kdf_hash().as_str().to_owned(),
        mac_hash: QQ_NT.mac_hash().as_str().to_owned(),
    })
}

/// Verifies `key_text` against page 1 of a QQ NT database using [`mosu_crypto::QQ_NT`].
///
/// Rejects non-QQ NT files with [`MosuError::Crypto`].
pub fn verify(path: impl AsRef<Path>, key_text: &str) -> Result<VerifyReport> {
    let p = path.as_ref();
    sniff(p)?;
    let key = parse_key(key_text).map_err(|e| MosuError::Crypto(e.to_string()))?;
    verify_key(p, &key, &QQ_NT).map_err(|e| MosuError::Crypto(e.to_string()))
}

fn is_same_path(src: &Path, dst: &Path) -> bool {
    if src == dst {
        return true;
    }
    if let (Ok(cs), Ok(cd)) = (fs::canonicalize(src), fs::canonicalize(dst)) {
        return cs == cd;
    }
    if let (Ok(cs), Some(parent), Some(name)) =
        (fs::canonicalize(src), dst.parent(), dst.file_name())
        && let Ok(cp) = fs::canonicalize(parent)
    {
        return cs == cp.join(name);
    }
    false
}

/// Decrypts an encrypted QQ NT database to `out_path` as a standard plaintext SQLite file.
///
/// Refuses to overwrite the source file in place. Atomic write and `.part` cleanup are handled
/// by [`mosu_crypto::decrypt_file`].
pub fn unlock(
    path: impl AsRef<Path>,
    key_text: &str,
    out_path: impl AsRef<Path>,
    allow_mismatch: usize,
) -> Result<UnlockReport> {
    let src = path.as_ref();
    let dst = out_path.as_ref();

    let header = sniff(src)?;
    if is_same_path(src, dst) {
        return Err(MosuError::InvalidArgument(
            "输出路径不能与输入相同——解密产物必须是独立文件".to_owned(),
        ));
    }
    if let Some(parent) = dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let key = parse_key(key_text).map_err(|e| MosuError::Crypto(e.to_string()))?;
    let stats = decrypt_file(src, dst, &key, &QQ_NT, allow_mismatch)
        .map_err(|e| MosuError::Crypto(e.to_string()))?;

    Ok(UnlockReport {
        out: dst.to_path_buf(),
        pages: stats.pages,
        mismatched: stats.mismatched,
        bytes: stats.bytes,
        spec: stats.spec.to_owned(),
        header_len: header.header_len,
        salt: header.salt_hex(),
    })
}
