//! Cross-platform QQ NT database discovery, inspection, key verification, and decryption.
//!
//! Aligned with `core/qqnt.py`. All cryptographic primitives delegate to `mosu_crypto::QQ_NT`.

use std::collections::HashSet;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use mosu_crypto::{
    QQ_NT, VerifyReport, WAL_FRAME_HEADER_SIZE, WAL_HEADER_SIZE, clone_file_cow, decrypt_file,
    decrypt_file_incremental, decrypt_wal, first_page, parse_key, verify_key,
};
use mosu_model::{MosuError, Result};
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::wrapper::sniff;

/// Canonical QQ NT message database filename.
pub const DB_NAME: &str = "nt_msg.db";

/// Default HMAC mismatch tolerance when unlocking a QQ NT database.
pub const DEFAULT_ALLOW_MISMATCH: usize = 2;

/// Fixed passphrase QQ NT bakes into the client for the global `login.db`.
pub const QQNT_LOGIN_DB_KEY: &str = "BD156D6710D54D8782F4";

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
    /// Number of plaintext WAL frames folded into the output.
    pub wal_frames: usize,
    /// Present when a non-empty `-wal` sidecar existed but could not be replayed.
    pub wal_warning: Option<String>,
}

/// Cached QQ account identity read from the fixed-key global `login.db`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginAccount {
    pub uin: String,
    pub uid: String,
    pub nick: String,
    /// Cached local avatar path from `login_table.1011`.
    pub avatar: Option<String>,
    /// QQ instance directory name (`nt_qq_<hash>`) parsed from the avatar path.
    pub instance: Option<String>,
}

fn value_to_string(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Null => String::new(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) => f.to_string(),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

fn instance_from_avatar_path(path: &str) -> Option<String> {
    let start = path.find("nt_qq_")?;
    let rest = &path[start..];
    let end = rest.find(['/', '\\']).unwrap_or(rest.len());
    let instance = &rest[..end];
    (!instance.is_empty()).then(|| instance.to_owned())
}

/// Finds the global `login.db` that corresponds to an account `nt_msg.db`.
///
/// Layouts handled:
/// - Linux: `~/.config/QQ/nt_qq_<hash>/nt_db/nt_msg.db` -> `~/.config/QQ/global/nt_db/login.db`
/// - Windows: `.../QQNT/nt_qq_<hash>/nt_db/nt_msg.db` -> `.../QQNT/global/nt_db/login.db`
#[must_use]
pub fn find_login_db_for_account(db_path: impl AsRef<Path>) -> Option<PathBuf> {
    let db_path = db_path.as_ref();
    let account_root = db_path.parent()?.parent()?;
    let qq_root = account_root.parent()?;
    let candidate = qq_root.join("global").join("nt_db").join("login.db");
    candidate.is_file().then_some(candidate)
}

/// Decrypts the global `login.db` (including its WAL) and returns cached account identities.
///
/// This is disk-only: the passphrase is QQ's fixed public pre-login key and the
/// source database is never modified.
pub fn login_accounts(login_db: impl AsRef<Path>) -> Result<Vec<LoginAccount>> {
    let src = login_db.as_ref();
    if !src.is_file() {
        return Err(MosuError::NotFound(format!(
            "QQ NT login.db 不存在: {}",
            src.display()
        )));
    }
    let temp = TempDir::new()?;
    let plain = temp.path().join("login_plain.db");
    unlock(src, QQNT_LOGIN_DB_KEY, &plain, DEFAULT_ALLOW_MISMATCH)?;

    let conn = Connection::open_with_flags(&plain, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| MosuError::Database(format!("打开解密后的 login.db 失败: {e}")))?;
    let mut stmt = conn
        .prepare(r#"SELECT "1000", "1001", "1007", "1011" FROM login_table"#)
        .map_err(|e| MosuError::Database(format!("查询 login_table 失败: {e}")))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| MosuError::Database(format!("读取 login_table 失败: {e}")))?;
    let mut accounts = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| MosuError::Database(format!("遍历 login_table 失败: {e}")))?
    {
        let column = |idx| {
            row.get_ref(idx)
                .map_err(|e| MosuError::Database(format!("读取 login_table 列失败: {e}")))
        };
        let uin = value_to_string(column(0)?);
        let uid = value_to_string(column(1)?);
        let nick = value_to_string(column(2)?);
        let avatar = value_to_string(column(3)?);
        if uid.is_empty() {
            continue;
        }
        accounts.push(LoginAccount {
            uin,
            uid,
            nick,
            instance: instance_from_avatar_path(&avatar),
            avatar: (!avatar.is_empty()).then_some(avatar),
        });
    }
    Ok(accounts)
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

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

#[cfg(unix)]
fn set_private_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_private_permissions(_path: &Path) {}

/// Cleans the transient plaintext `.part`, `-wal`, and `-shm` files on failure.
struct UnlockPartGuard {
    db: PathBuf,
    armed: bool,
}

impl UnlockPartGuard {
    fn new(db: PathBuf) -> Self {
        Self { db, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }

    fn cleanup(&self) {
        for path in [
            self.db.clone(),
            sidecar_path(&self.db, "-wal"),
            sidecar_path(&self.db, "-shm"),
        ] {
            let _ = fs::remove_file(path);
        }
    }
}

impl Drop for UnlockPartGuard {
    fn drop(&mut self) {
        if self.armed {
            self.cleanup();
        }
    }
}

fn normalize_rollback_header(path: &Path) -> Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    file.seek(SeekFrom::Start(18))?;
    let mut versions = [0u8; 2];
    file.read_exact(&mut versions)?;
    // SQLite writes 2/2 for WAL mode. A decrypted checkpoint with no sidecar
    // is self-contained, so mark it as rollback-journal mode. Leave synthetic
    // or already-normalized headers untouched.
    if versions == [2, 2] {
        file.seek(SeekFrom::Start(18))?;
        file.write_all(&[1, 1])?;
        file.sync_all()?;
    }
    Ok(())
}

fn replay_plain_wal(db_path: &Path, plain_wal: &[u8]) -> Result<()> {
    let wal_path = sidecar_path(db_path, "-wal");
    fs::write(&wal_path, plain_wal)?;
    set_private_permissions(&wal_path);

    let conn =
        rusqlite::Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|e| MosuError::Database(format!("打开 WAL 回放临时库失败: {e}")))?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|e| MosuError::Database(format!("回放 QQ NT WAL 失败: {e}")))?;
    let mode: String = conn
        .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
        .map_err(|e| MosuError::Database(format!("切换临时库日志模式失败: {e}")))?;
    drop(conn);
    if !mode.eq_ignore_ascii_case("delete") {
        return Err(MosuError::Database(format!(
            "WAL 回放后未能切换到 DELETE 日志模式（当前 {mode}）"
        )));
    }

    for path in [wal_path, sidecar_path(db_path, "-shm")] {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

fn install_part(part_path: &Path, out_path: &Path) -> Result<()> {
    set_private_permissions(part_path);
    match fs::rename(part_path, out_path) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            // Windows does not atomically replace an existing target. The part
            // file is already complete and flushed, so only replace at this point.
            if out_path.exists() {
                fs::remove_file(out_path)?;
                fs::rename(part_path, out_path)?;
                Ok(())
            } else {
                Err(first_error.into())
            }
        }
    }
}

/// Incrementally decrypts an encrypted QQ NT database into `out_path` using a persistent
/// base plaintext cache + page-level MAC diff + zero-copy COW WAL replay.
///
/// - When both `.db` and `-wal` `(len, mtime)` match the cached snapshot, returns immediately
///   in <1 ms without reading or decrypting any pages.
/// - When only `-wal` changed, skips touching the main `.db` (e.g. 497 MB `nt_msg.db`),
///   COW-clones the cached base (`FICLONE`, <1 ms on Btrfs/XFS), and only decrypts + replays
///   the WAL sidecar.
/// - When the main `.db` was passively checkpointed, uses [`mosu_crypto::decrypt_file_incremental`]
///   so only the handful of dirty 4 KB pages are verified and decrypted.
pub fn unlock_cached(
    path: impl AsRef<Path>,
    key_text: &str,
    out_path: impl AsRef<Path>,
    allow_mismatch: usize,
) -> Result<UnlockReport> {
    use std::time::UNIX_EPOCH;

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
    // Always verify the caller-provided key (fast via in-memory derived key cache).
    let report = verify_key(src, &key, &QQ_NT).map_err(|e| MosuError::Crypto(e.to_string()))?;
    if !report.valid {
        return Err(MosuError::Crypto(
            report
                .error
                .unwrap_or_else(|| "QQ NT 数据库密钥校验失败".to_owned()),
        ));
    }

    let db_meta = fs::metadata(src)?;
    let db_mtime_ns = db_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    let db_sig = format!("{}:{db_mtime_ns}", db_meta.len());

    let wal_path = sidecar_path(src, "-wal");
    let (wal_len, wal_mtime_ns) = match fs::metadata(&wal_path) {
        Ok(m) if m.len() > WAL_HEADER_SIZE as u64 => {
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0u128, |d| d.as_nanos());
            (m.len(), mt)
        }
        _ => (0, 0),
    };
    let full_sig = format!("{db_sig}|{wal_len}:{wal_mtime_ns}");
    let full_meta_path = sidecar_path(dst, ".sig");

    if dst.is_file()
        && fs::read_to_string(&full_meta_path)
            .map(|s| s.trim() == full_sig)
            .unwrap_or(false)
    {
        let bytes = fs::metadata(dst)?.len();
        return Ok(UnlockReport {
            out: dst.to_path_buf(),
            pages: usize::try_from(bytes / QQ_NT.page_size() as u64).unwrap_or(0),
            mismatched: 0,
            bytes,
            spec: QQ_NT.name().to_owned(),
            header_len: header.header_len,
            salt: header.salt_hex(),
            wal_frames: 0,
            wal_warning: None,
        });
    }

    // Read WAL snapshot BEFORE updating base so committed live frames remain consistent.
    let encrypted_wal = if wal_len > 0 {
        match fs::read(&wal_path) {
            Ok(bytes) if bytes.len() > WAL_HEADER_SIZE => Some(bytes),
            Ok(_) => None,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(MosuError::Crypto(format!(
                    "读取 QQ NT WAL 失败 {}: {error}",
                    wal_path.display()
                )));
            }
        }
    } else {
        None
    };

    let base_path = sidecar_path(dst, ".base");
    let base_meta_path = sidecar_path(dst, ".base.sig");
    let base_hit = base_path.is_file()
        && fs::read_to_string(&base_meta_path)
            .map(|s| s.trim() == db_sig)
            .unwrap_or(false);

    let mut mismatched = 0usize;
    let mut base_pages = 0usize;
    if !base_hit {
        let stats = decrypt_file_incremental(src, &base_path, &key, &QQ_NT, allow_mismatch)
            .map_err(|e| MosuError::Crypto(e.to_string()))?;
        mismatched = stats.mismatched;
        base_pages = stats.total_pages;
        let _ = fs::write(&base_meta_path, &db_sig);
    }

    let part_path = sidecar_path(dst, ".part");
    let mut guard = UnlockPartGuard::new(part_path.clone());
    guard.cleanup();

    // Zero-copy COW clone on Btrfs/XFS (<1ms for 497 MB), fallback copy elsewhere.
    let _ = clone_file_cow(&base_path, &part_path)?;

    let mut wal_frames = 0usize;
    let mut wal_warning = None;
    if let Some(wal_bytes) = encrypted_wal {
        let page1 = first_page(src, &QQ_NT).map_err(|e| MosuError::Crypto(e.to_string()))?;
        match decrypt_wal(&wal_bytes, &page1, &key, &QQ_NT) {
            Ok(Some(plain_wal)) => {
                wal_frames = (plain_wal.len().saturating_sub(WAL_HEADER_SIZE))
                    / (WAL_FRAME_HEADER_SIZE + QQ_NT.page_size());
                if wal_frames > 0 {
                    replay_plain_wal(&part_path, &plain_wal)?;
                } else {
                    normalize_rollback_header(&part_path)?;
                }
            }
            Ok(None) => {
                normalize_rollback_header(&part_path)?;
                wal_warning = Some("WAL 头部或帧校验未通过，已使用主库最后一次检查点".to_owned());
            }
            Err(error) => {
                normalize_rollback_header(&part_path)?;
                wal_warning = Some(format!("WAL 无法回放（{error}），已使用主库最后一次检查点"));
            }
        }
    } else {
        normalize_rollback_header(&part_path)?;
    }

    let bytes = fs::metadata(&part_path)?.len();
    install_part(&part_path, dst)?;
    guard.disarm();
    let _ = fs::write(&full_meta_path, &full_sig);

    Ok(UnlockReport {
        out: dst.to_path_buf(),
        pages: usize::try_from(bytes / QQ_NT.page_size() as u64).unwrap_or(base_pages),
        mismatched,
        bytes,
        spec: QQ_NT.name().to_owned(),
        header_len: header.header_len,
        salt: header.salt_hex(),
        wal_frames,
        wal_warning,
    })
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
    let part_path = sidecar_path(dst, ".part");
    let mut guard = UnlockPartGuard::new(part_path.clone());
    guard.cleanup();

    // Decrypt the database stream into a same-directory part file. The original
    // file is never opened for writing.
    let stats = decrypt_file(src, &part_path, &key, &QQ_NT, allow_mismatch)
        .map_err(|e| MosuError::Crypto(e.to_string()))?;

    let wal_path = sidecar_path(src, "-wal");
    let encrypted_wal = match fs::read(&wal_path) {
        Ok(bytes) if bytes.len() > WAL_HEADER_SIZE => Some(bytes),
        Ok(_) => None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(MosuError::Crypto(format!(
                "读取 QQ NT WAL 失败 {}: {error}",
                wal_path.display()
            )));
        }
    };

    let mut wal_frames = 0usize;
    let mut wal_warning = None;
    if let Some(wal_bytes) = encrypted_wal {
        let page1 = first_page(src, &QQ_NT).map_err(|e| MosuError::Crypto(e.to_string()))?;
        match decrypt_wal(&wal_bytes, &page1, &key, &QQ_NT) {
            Ok(Some(plain_wal)) => {
                wal_frames = (plain_wal.len().saturating_sub(WAL_HEADER_SIZE))
                    / (WAL_FRAME_HEADER_SIZE + QQ_NT.page_size());
                if wal_frames > 0 {
                    replay_plain_wal(&part_path, &plain_wal)?;
                } else {
                    normalize_rollback_header(&part_path)?;
                }
            }
            Ok(None) => {
                normalize_rollback_header(&part_path)?;
                wal_warning = Some("WAL 头部或帧校验未通过，已使用主库最后一次检查点".to_owned());
            }
            Err(error) => {
                normalize_rollback_header(&part_path)?;
                wal_warning = Some(format!("WAL 无法回放（{error}），已使用主库最后一次检查点"));
            }
        }
    } else {
        // A WAL-mode SQLite header without a sidecar would make read-only
        // consumers attempt to create -shm/-wal. The plaintext output is now a
        // self-contained checkpoint, so mark it as rollback-journal mode.
        normalize_rollback_header(&part_path)?;
    }

    let bytes = fs::metadata(&part_path)?.len();
    install_part(&part_path, dst)?;
    guard.disarm();

    Ok(UnlockReport {
        out: dst.to_path_buf(),
        pages: usize::try_from(bytes / QQ_NT.page_size() as u64).unwrap_or(stats.pages),
        mismatched: stats.mismatched,
        bytes,
        spec: stats.spec.to_owned(),
        header_len: header.header_len,
        salt: header.salt_hex(),
        wal_frames,
        wal_warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opt-in real-data gate: set `MOSU_QQ_LOGIN_DB` to the actual global
    /// `~/.config/QQ/global/nt_db/login.db` before running tests.
    #[test]
    fn real_login_db_wal_and_account_mapping_when_configured() {
        let Some(login_db) = std::env::var_os("MOSU_QQ_LOGIN_DB").map(PathBuf::from) else {
            eprintln!("skip: MOSU_QQ_LOGIN_DB is not set");
            return;
        };
        if !login_db.is_file() {
            eprintln!("skip: {} does not exist", login_db.display());
            return;
        }

        let temp = TempDir::new().unwrap();
        let plain = temp.path().join("login_plain.db");
        let report = unlock(&login_db, QQNT_LOGIN_DB_KEY, &plain, DEFAULT_ALLOW_MISMATCH)
            .expect("real login.db unlock");
        assert_eq!(report.mismatched, 0);
        assert_eq!(report.wal_warning, None);
        let wal_path = sidecar_path(&login_db, "-wal");
        if fs::metadata(&wal_path).is_ok_and(|meta| meta.len() > WAL_HEADER_SIZE as u64) {
            assert!(
                report.wal_frames > 0,
                "real login.db has a non-empty WAL but no frames were replayed"
            );
        }

        let conn = Connection::open_with_flags(&plain, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open decrypted login.db");
        let integrity: String = conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .expect("integrity_check");
        assert_eq!(integrity, "ok");

        let accounts = login_accounts(&login_db).expect("read real login accounts");
        assert!(!accounts.is_empty());
        assert!(accounts.iter().all(|account| {
            !account.uin.is_empty() && !account.uid.is_empty() && !account.nick.is_empty()
        }));
        assert!(
            accounts.iter().any(|account| account
                .instance
                .as_deref()
                .is_some_and(|s| s.starts_with("nt_qq_"))),
            "at least one account should map to an nt_qq_* instance"
        );
    }
}
