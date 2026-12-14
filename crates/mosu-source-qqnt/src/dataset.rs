//! Read-only, zero-interference QQ NT `ChatDataSource` and `MediaResolver` implementation.
//!
//! Supports opening an already-decrypted `nt_msg_plain.db` directly or decrypting an encrypted
//! `nt_msg.db` on demand into a separate cache directory without modifying the original QQ NT files.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use mosu_model::{
    Account, ChatDataSource, Contact, MediaKind, MediaRef, MediaResolver, Message, MessageKind,
    MessageQuery, MosuError, ResolvedMedia, Result, Session, SessionKind, SourceKind,
};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OpenFlags, Row, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::locate::{
    DEFAULT_ALLOW_MISMATCH, LoginAccount, find_login_db_for_account, login_accounts, unlock,
};
use crate::protobuf::parse_message_blob;
use crate::wrapper::{is_qqnt, sniff};

/// Configuration for opening a [`QqNtDataSource`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QqNtConfig {
    /// Path to either an encrypted `nt_msg.db` or a decrypted plaintext SQLite database.
    pub db_path: PathBuf,
    /// Optional passphrase or raw hex key used when `db_path` is an encrypted QQ NT database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Cache directory where on-demand decrypted plaintext databases are stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_dir: Option<PathBuf>,
    /// Optional root directory containing QQ NT media files (`Pic`, `Ptt`, `File`, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_root: Option<PathBuf>,
    /// Optional current user UID/UIN used to infer `is_self` when not present in a table column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_uid: Option<String>,
    /// Maximum tolerated HMAC mismatches when unlocking an encrypted database.
    #[serde(default = "default_allow_mismatch")]
    pub allow_mismatch: usize,
}

const fn default_allow_mismatch() -> usize {
    DEFAULT_ALLOW_MISMATCH
}

impl QqNtConfig {
    /// Creates a configuration targeting `db_path` with default options.
    #[must_use]
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
            key: None,
            cache_dir: None,
            media_root: None,
            self_uid: None,
            allow_mismatch: DEFAULT_ALLOW_MISMATCH,
        }
    }

    #[must_use]
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    #[must_use]
    pub fn with_cache_dir(mut self, cache_dir: impl Into<PathBuf>) -> Self {
        self.cache_dir = Some(cache_dir.into());
        self
    }

    #[must_use]
    pub fn with_media_root(mut self, media_root: impl Into<PathBuf>) -> Self {
        self.media_root = Some(media_root.into());
        self
    }

    #[must_use]
    pub fn with_self_uid(mut self, self_uid: impl Into<String>) -> Self {
        self.self_uid = Some(self_uid.into());
        self
    }

    #[must_use]
    pub const fn with_allow_mismatch(mut self, allow_mismatch: usize) -> Self {
        self.allow_mismatch = allow_mismatch;
        self
    }
}

#[derive(Debug, Clone)]
struct MessageTableSchema {
    table: String,
    session_kind: SessionKind,
    id_col: Option<String>,
    session_col: Option<String>,
    session_key_col: Option<String>,
    sender_uid_col: Option<String>,
    sender_uin_col: Option<String>,
    sender_name_col: Option<String>,
    sender_name_fallback_col: Option<String>,
    time_col: Option<String>,
    type_col: Option<String>,
    content_col: Option<String>,
    direction_col: Option<String>,
    is_self_col: Option<String>,
}

#[derive(Debug, Clone)]
struct RecentTableSchema {
    table: String,
    id_col: String,
    title_col: Option<String>,
    chat_type_col: Option<String>,
    last_time_col: Option<String>,
    preview_col: Option<String>,
    unread_col: Option<String>,
    pinned_col: Option<String>,
    muted_col: Option<String>,
    avatar_col: Option<String>,
}

#[derive(Debug, Clone)]
struct ProfileTableSchema {
    table: String,
    id_col: String,
    nick_col: Option<String>,
    remark_col: Option<String>,
    alias_col: Option<String>,
    avatar_col: Option<String>,
    is_group_col: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct DetectedSchema {
    c2c_table: Option<MessageTableSchema>,
    group_table: Option<MessageTableSchema>,
    generic_msg_table: Option<MessageTableSchema>,
    recent_table: Option<RecentTableSchema>,
    profile_table: Option<ProfileTableSchema>,
}

#[derive(Debug, Clone, Default)]
struct ExternalMetadata {
    contacts: HashMap<String, Contact>,
    group_titles: HashMap<String, String>,
    group_member_names: HashMap<(String, String), String>,
}

fn decrypt_sibling_plain(
    db_path: &Path,
    key: &str,
    cache_dir: &Path,
    allow_mismatch: usize,
) -> Result<Option<PathBuf>> {
    if !db_path.is_file() {
        return Ok(None);
    }
    if !is_qqnt(db_path) {
        return Ok(Some(db_path.to_path_buf()));
    }
    let header = sniff(db_path)?;
    let stem = db_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("qqnt");
    let cached = cache_dir.join(format!("{stem}_{}_plain.db", &header.salt_hex()[..8]));
    unlock(db_path, key, &cached, allow_mismatch)?;
    Ok(Some(cached))
}

fn load_external_metadata(
    config: &QqNtConfig,
    key: &str,
    cache_dir: &Path,
) -> Result<ExternalMetadata> {
    let Some(account_db_dir) = config.db_path.parent() else {
        return Ok(ExternalMetadata::default());
    };
    let mut metadata = ExternalMetadata::default();

    let profile_path = account_db_dir.join("profile_info.db");
    if let Some(plain) = decrypt_sibling_plain(
        &profile_path,
        key,
        cache_dir,
        config.allow_mismatch,
    )? {
        let conn = Connection::open_with_flags(
            &plain,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| MosuError::Database(format!("打开 profile_info.db 失败: {e}")))?;
        let sql = r#"SELECT "1000","1002","20002","20009","1001","20004" FROM profile_info_v6"#;
        if let Ok(mut stmt) = conn.prepare(sql)
            && let Ok(mut rows) = stmt.query([])
        {
            while let Ok(Some(row)) = rows.next() {
                let uid = col_to_string(row, 0)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                if uid.is_empty() {
                    continue;
                }
                let uin = col_to_string(row, 1)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
                let nickname = col_to_string(row, 2).unwrap_or_default();
                let remark = col_to_string(row, 3).filter(|s| !s.trim().is_empty());
                let qid = col_to_string(row, 4).filter(|s| !s.trim().is_empty());
                let avatar = col_to_string(row, 5).filter(|s| !s.trim().is_empty());
                let contact = Contact {
                    id: uid.clone(),
                    source: SourceKind::QqNt,
                    nickname,
                    remark,
                    alias: qid.or(uin.clone()),
                    avatar,
                    is_group: false,
                };
                metadata.contacts.insert(uid, contact.clone());
                if let Some(uin) = uin
                    && !uin.is_empty()
                {
                    metadata.contacts.insert(uin, contact);
                }
            }
        }
    }

    let group_path = account_db_dir.join("group_info.db");
    if let Some(plain) = decrypt_sibling_plain(
        &group_path,
        key,
        cache_dir,
        config.allow_mismatch,
    )? {
        let conn = Connection::open_with_flags(
            &plain,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| MosuError::Database(format!("打开 group_info.db 失败: {e}")))?;

        for table in ["group_detail_info_ver1", "group_list"] {
            let sql = format!(
                r#"SELECT "60001","60007","60026" FROM {}"#,
                quote_ident(table)
            );
            if let Ok(mut stmt) = conn.prepare(&sql)
                && let Ok(mut rows) = stmt.query([])
            {
                while let Ok(Some(row)) = rows.next() {
                    let Some(group_id) = col_to_string(row, 0)
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let name = col_to_string(row, 1).unwrap_or_default();
                    let remark = col_to_string(row, 2).unwrap_or_default();
                    let title = if !remark.trim().is_empty() {
                        remark.trim().to_owned()
                    } else if !name.trim().is_empty() {
                        name.trim().to_owned()
                    } else {
                        continue;
                    };
                    metadata.group_titles.entry(group_id).or_insert(title);
                }
            }
        }

        let sql = r#"SELECT "60001","1000","64003","20002" FROM group_member3"#;
        if let Ok(mut stmt) = conn.prepare(sql)
            && let Ok(mut rows) = stmt.query([])
        {
            while let Ok(Some(row)) = rows.next() {
                let group_id = col_to_string(row, 0)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
                let uid = col_to_string(row, 1)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
                let (Some(group_id), Some(uid)) = (group_id, uid) else {
                    continue;
                };
                let card = col_to_string(row, 2).unwrap_or_default();
                let nick = col_to_string(row, 3).unwrap_or_default();
                let display = if !card.trim().is_empty() {
                    card.trim().to_owned()
                } else if !nick.trim().is_empty() {
                    nick.trim().to_owned()
                } else {
                    continue;
                };
                metadata
                    .group_member_names
                    .insert((group_id, uid), display);
            }
        }
    }

    Ok(metadata)
}

fn message_select_cols(tbl: &MessageTableSchema) -> [Option<&str>; 11] {
    [
        tbl.id_col.as_deref(),
        tbl.session_col.as_deref(),
        tbl.sender_uid_col.as_deref(),
        tbl.sender_uin_col.as_deref(),
        tbl.sender_name_col.as_deref(),
        tbl.sender_name_fallback_col.as_deref(),
        tbl.time_col.as_deref(),
        tbl.type_col.as_deref(),
        tbl.content_col.as_deref(),
        tbl.direction_col.as_deref(),
        tbl.is_self_col.as_deref(),
    ]
}

fn looks_like_bare_nt_uid(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with("u_") && trimmed.len() >= 20 && !trimmed.chars().any(char::is_whitespace)
}

fn sanitize_system_content(content: &str) -> String {
    let cleaned = content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !looks_like_bare_nt_uid(line))
        .collect::<Vec<_>>()
        .join("\n");
    if cleaned.is_empty()
        || cleaned.contains("<gtip")
        || cleaned.contains("<?xml")
        || cleaned.contains("<msg ")
    {
        "[系统消息]".to_owned()
    } else {
        cleaned
    }
}

fn json_display_text(value: &serde_json::Value, depth: usize) -> Option<String> {
    if depth > 4 {
        return None;
    }
    if let Some(object) = value.as_object() {
        for key in ["prompt", "title", "desc", "summary", "wording", "text"] {
            if let Some(text) = object.get(key).and_then(|value| value.as_str()) {
                let text = text.trim();
                if !text.is_empty() && !looks_like_bare_nt_uid(text) {
                    return Some(text.to_owned());
                }
            }
        }
        for child in object.values() {
            if let Some(text) = json_display_text(child, depth + 1) {
                return Some(text);
            }
        }
        Some("[卡片消息]".to_owned())
    } else if let Some(array) = value.as_array() {
        array
            .iter()
            .find_map(|child| json_display_text(child, depth + 1))
    } else {
        None
    }
}

fn json_summary_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r#""(?:prompt|title|desc|summary|wording|text)"\s*:\s*"((?:\\.|[^"\\])*)""#,
        )
        .expect("valid JSON display regex")
    })
}

fn summarize_json_content(content: &str) -> Option<String> {
    let trimmed = content.trim();
    let looks_like_json_object = trimmed.starts_with('{')
        || (trimmed.starts_with('[')
            && trimmed
                .get(1..)
                .map(str::trim_start)
                .is_some_and(|rest| rest.starts_with('{') || rest.starts_with('[') || rest.starts_with('"')));
    if !looks_like_json_object {
        return None;
    }
    if let Some(summary) = serde_json::from_str::<serde_json::Value>(trimmed)
        .ok()
        .and_then(|value| json_display_text(&value, 0))
    {
        return Some(summary);
    }
    // Some QQ Ark payloads contain an unescaped newline in `extra`, so strict
    // JSON parsing fails even though prompt/desc are readable.
    for capture in json_summary_regex().captures_iter(trimmed) {
        let raw = capture.get(1)?.as_str();
        let decoded = serde_json::from_str::<String>(&format!("\"{raw}\""))
            .unwrap_or_else(|_| raw.to_owned());
        let decoded = decoded.trim();
        if !decoded.is_empty() {
            return Some(decoded.to_owned());
        }
    }
    Some("[卡片消息]".to_owned())
}

fn sanitize_emoticon_content(content: &str) -> String {
    let mut lines = content
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && *line != "nt_1"
                && !line.chars().all(|ch| ch.is_ascii_digit())
                && !(line.len() >= 24
                    && line
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'_' | b'-' | b'=')))
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return "[表情]".to_owned();
    }
    if !lines[0].starts_with("[表情]") {
        lines.insert(0, "[表情]");
    }
    lines.join("\n")
}

fn sanitize_bare_uid_lines(content: &str) -> String {
    content
        .lines()
        .map(str::trim_end)
        .filter(|line| {
            let trimmed = line.trim();
            let without_quote = trimmed.trim_start_matches('>').trim();
            !trimmed.is_empty() && !looks_like_bare_nt_uid(without_quote)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn placeholder_for_kind(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Voice => "[语音]",
        MessageKind::Video => "[视频]",
        MessageKind::File => "[文件]",
        MessageKind::Emoticon => "[表情]",
        MessageKind::Image => "[图片]",
        MessageKind::System => "[系统消息]",
        MessageKind::Forward => "[聊天记录]",
        MessageKind::Quote => "[引用消息]",
        MessageKind::Text | MessageKind::Unknown => "[消息]",
    }
}

fn message_from_row(
    row: &Row<'_>,
    tbl: &MessageTableSchema,
    seq: u64,
    contacts: &HashMap<String, Contact>,
    group_member_names: &HashMap<(String, String), String>,
    self_uid: Option<&str>,
) -> Result<Message> {
    let id = col_to_string(row, 0)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}_{}", tbl.table, seq));
    let sender_uin = col_to_string(row, 3)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let sender_id = col_to_string(row, 2)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| sender_uin.clone())
        .unwrap_or_default();
    let session_id = col_to_string(row, 1)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| sender_id.clone());

    let raw_ts = col_to_i64(row, 6).unwrap_or(0);
    let timestamp_ms = normalize_timestamp_ms(raw_ts);
    let raw_type = col_to_i64(row, 7).unwrap_or(0) as i32;
    let direction = col_to_i64(row, 9);
    let is_system = direction == Some(3);

    let is_self = if tbl.is_self_col.is_some() {
        col_to_bool(row, 10)
    } else if direction.is_some() {
        // Real NTQQ direction (40013): 0=received, 1/2=self, 3=system.
        matches!(direction, Some(1 | 2))
    } else if let Some(self_uid) = self_uid {
        !sender_id.is_empty() && sender_id == self_uid
    } else {
        false
    };

    let mut sender_name = col_to_string(row, 4)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            col_to_string(row, 5)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            contacts
                .get(&sender_id)
                .map(|c| c.display_name().to_owned())
        })
        .or_else(|| {
            sender_uin
                .as_deref()
                .and_then(|uin| contacts.get(uin))
                .map(|c| c.display_name().to_owned())
        })
        .or_else(|| {
            if tbl.session_kind == SessionKind::Group && !sender_id.is_empty() {
                group_member_names
                    .get(&(session_id.clone(), sender_id.clone()))
                    .cloned()
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            if is_system {
                "系统消息".to_owned()
            } else if is_self {
                "我".to_owned()
            } else if !sender_id.is_empty() && sender_id != "0" {
                sender_id.clone()
            } else {
                "QQ用户".to_owned()
            }
        });
    if is_system && sender_name.is_empty() {
        sender_name = "系统消息".to_owned();
    }

    let (mut content, media, kind_hint) = extract_content_col(row, 8);
    if let Some(summary) = summarize_json_content(&content) {
        content = summary;
    }
    let mut kind = if is_system {
        MessageKind::System
    } else {
        map_message_kind(raw_type, kind_hint)
    };
    if raw_type == 11 && content.starts_with("[聊天记录]") {
        kind = MessageKind::Forward;
    }
    let bare_sender_name = sender_name.trim().is_empty()
        || sender_name == sender_id
        || looks_like_bare_nt_uid(&sender_name);
    if kind == MessageKind::System {
        if bare_sender_name {
            sender_name = "系统消息".to_owned();
        }
        content = sanitize_system_content(&content);
    } else if bare_sender_name {
        sender_name = if tbl.session_kind == SessionKind::Group {
            "群成员".to_owned()
        } else {
            "QQ用户".to_owned()
        };
    }
    if kind == MessageKind::Emoticon {
        content = sanitize_emoticon_content(&content);
    } else {
        content = sanitize_bare_uid_lines(&content);
    }
    if content.trim().is_empty() {
        content = placeholder_for_kind(kind).to_owned();
    }

    Ok(Message {
        id,
        session_id,
        source: SourceKind::QqNt,
        kind,
        timestamp_ms,
        is_self,
        sender_id,
        sender_name,
        content,
        media,
        raw_type,
    })
}

/// Read-only QQ NT data source implementing [`ChatDataSource`] and [`MediaResolver`].
pub struct QqNtDataSource {
    config: QqNtConfig,
    login_account: Option<LoginAccount>,
    external_contacts: HashMap<String, Contact>,
    group_titles: HashMap<String, String>,
    group_member_names: HashMap<(String, String), String>,
    plain_db_path: PathBuf,
    conn: Mutex<Connection>,
    schema: DetectedSchema,
    /// `(table, session_id)` -> indexed local session key(s) from `40027`.
    session_keys: Mutex<HashMap<(String, String), Vec<String>>>,
    /// Lazily built `token -> local media file` index under `nt_data`.
    media_index: Mutex<Option<HashMap<String, PathBuf>>>,
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn source_modified_at(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok().and_then(|meta| meta.modified().ok())
}

fn default_cache_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".mosu").join("qqnt-cache")
}

impl QqNtDataSource {
    /// Opens a QQ NT database (plaintext or encrypted with on-demand unlock to cache).
    pub fn open(mut config: QqNtConfig) -> Result<Self> {
        if !config.db_path.exists() {
            return Err(MosuError::NotFound(format!(
                "QQ NT 数据库不存在: {}",
                config.db_path.display()
            )));
        }

        // `global/nt_db/login.db` uses a fixed public key and is safe to read
        // from disk. It lets us map the instance directory to the QQ account
        // without touching the running client.
        let login_account = find_login_db_for_account(&config.db_path)
            .and_then(|login_db| login_accounts(login_db).ok())
            .and_then(|accounts| {
                let instance = config.db_path.ancestors().find_map(|path| {
                    let name = path.file_name()?.to_str()?;
                    name.starts_with("nt_qq_").then_some(name)
                });
                instance
                    .and_then(|instance| {
                        accounts
                            .iter()
                            .find(|account| account.instance.as_deref() == Some(instance))
                            .cloned()
                    })
                    .or_else(|| (accounts.len() == 1).then(|| accounts[0].clone()))
            });
        if config.self_uid.is_none() {
            config.self_uid = login_account.as_ref().map(|account| account.uid.clone());
        }
        if config.media_root.is_none()
            && let Some(account_root) = config.db_path.parent().and_then(Path::parent)
        {
            config.media_root = Some(account_root.join("nt_data"));
        }

        let cache_dir = config
            .cache_dir
            .clone()
            .unwrap_or_else(default_cache_dir);
        let cache_existed = cache_dir.exists();
        fs::create_dir_all(&cache_dir)?;
        #[cfg(unix)]
        if !cache_existed {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&cache_dir, fs::Permissions::from_mode(0o700));
        }

        let plain_db_path = if is_qqnt(&config.db_path) {
            let key = config.key.as_deref().ok_or_else(|| {
                MosuError::Crypto(
                    "检测到加密 QQ NT 数据库，但未提供解密密钥。QQ NT 主库密钥只存在于已登录 QQ 进程内存或需在线换取，无法从 key_meta 离线推导；请通过 --key、qqnt_key 或 MOSU_QQNT_KEY 提供（mosu 保持纯磁盘只读）"
                        .to_owned(),
                )
            })?;
            let header = sniff(&config.db_path)?;
            let stem = config
                .db_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("nt_msg");
            let salt_prefix = &header.salt_hex()[..8];
            let cached = cache_dir.join(format!("{stem}_{salt_prefix}_plain.db"));

            // Always verify the caller-provided key. A stale plaintext cache
            // must never make a wrong key look successful.
            let report = crate::locate::verify(&config.db_path, key)?;
            if !report.valid {
                return Err(MosuError::Crypto(
                    report
                        .error
                        .unwrap_or_else(|| "QQ NT 数据库密钥校验失败".to_owned()),
                ));
            }

            let db_mtime = source_modified_at(&config.db_path);
            let wal_mtime = source_modified_at(&sidecar_path(&config.db_path, "-wal"));
            let cached_mtime = source_modified_at(&cached);
            let source_mtime = match (db_mtime, wal_mtime) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            let needs_unlock = match (source_mtime, cached_mtime) {
                (Some(src_t), Some(dst_t)) => src_t > dst_t,
                (Some(_), None) => true,
                _ => !cached.exists(),
            };

            if needs_unlock {
                unlock(&config.db_path, key, &cached, config.allow_mismatch)?;
            }
            cached
        } else {
            config.db_path.clone()
        };

        let external_metadata = load_external_metadata(
            &config,
            config.key.as_deref().unwrap_or_default(),
            &cache_dir,
        )
        .unwrap_or_default();

        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&plain_db_path, flags)
            .map_err(|e| MosuError::Database(format!("只读打开 SQLite 失败: {e}")))?;
        conn.execute_batch("PRAGMA query_only = ON;")
            .map_err(|e| MosuError::Database(format!("设置只读模式失败: {e}")))?;

        let schema = detect_schema(&conn)?;

        Ok(Self {
            config,
            login_account,
            external_contacts: external_metadata.contacts,
            group_titles: external_metadata.group_titles,
            group_member_names: external_metadata.group_member_names,
            plain_db_path,
            conn: Mutex::new(conn),
            schema,
            session_keys: Mutex::new(HashMap::new()),
            media_index: Mutex::new(None),
        })
    }

    /// Returns the path of the plaintext SQLite database currently opened in read-only mode.
    #[must_use]
    pub fn plain_db_path(&self) -> &Path {
        &self.plain_db_path
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| MosuError::Database("SQLite 连接锁已被污染".to_owned()))
    }

    fn load_profile_map(&self, conn: &Connection) -> Result<HashMap<String, Contact>> {
        let mut map = self.external_contacts.clone();
        let Some(prof) = &self.schema.profile_table else {
            return Ok(map);
        };

        let select_cols = [
            Some(prof.id_col.as_str()),
            prof.nick_col.as_deref(),
            prof.remark_col.as_deref(),
            prof.alias_col.as_deref(),
            prof.avatar_col.as_deref(),
            prof.is_group_col.as_deref(),
        ];
        let sql = build_select_sql(&prof.table, &select_cols);
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| MosuError::Database(format!("查询联系人表失败: {e}")))?;
        let mut rows = stmt
            .query([])
            .map_err(|e| MosuError::Database(format!("读取联系人行失败: {e}")))?;

        while let Some(row) = rows
            .next()
            .map_err(|e| MosuError::Database(format!("遍历联系人行失败: {e}")))?
        {
            let id = col_to_string(row, 0).unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let nickname = col_to_string(row, 1).unwrap_or_default();
            let remark = col_to_string(row, 2).filter(|s| !s.is_empty());
            let alias = col_to_string(row, 3).filter(|s| !s.is_empty());
            let avatar = col_to_string(row, 4).filter(|s| !s.is_empty());
            let is_group = col_to_bool(row, 5);

            map.insert(
                id.clone(),
                Contact {
                    id,
                    source: SourceKind::QqNt,
                    nickname,
                    remark,
                    alias,
                    avatar,
                    is_group,
                },
            );
        }

        Ok(map)
    }

    fn read_messages_from_table(
        &self,
        conn: &Connection,
        tbl: &MessageTableSchema,
        contacts: &HashMap<String, Contact>,
    ) -> Result<Vec<Message>> {
        let select_cols = message_select_cols(tbl);
        let sql = build_select_sql(&tbl.table, &select_cols);
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| MosuError::Database(format!("查询消息表 {} 失败: {e}", tbl.table)))?;
        let mut rows = stmt
            .query([])
            .map_err(|e| MosuError::Database(format!("执行消息查询 {} 失败: {e}", tbl.table)))?;

        let mut out = Vec::new();
        let mut seq = 0u64;
        while let Some(row) = rows
            .next()
            .map_err(|e| MosuError::Database(format!("遍历消息表 {} 失败: {e}", tbl.table)))?
        {
            seq += 1;
            out.push(message_from_row(
                row,
                tbl,
                seq,
                contacts,
                &self.group_member_names,
                self.config.self_uid.as_deref(),
            )?);
        }
        Ok(out)
    }

    fn read_messages_for_indexed_session(
        &self,
        conn: &Connection,
        tbl: &MessageTableSchema,
        contacts: &HashMap<String, Contact>,
        session_id: &str,
        session_keys: &[String],
        query: &MessageQuery,
    ) -> Result<Vec<Message>> {
        let session_col = tbl.session_col.as_deref().ok_or_else(|| {
            MosuError::Database(format!("消息表 {} 缺少会话 ID 列", tbl.table))
        })?;
        let mut where_parts = Vec::new();
        let mut params = Vec::new();

        if let (Some(key_col), false) = (tbl.session_key_col.as_deref(), session_keys.is_empty()) {
            let placeholders = vec!["?"; session_keys.len()].join(", ");
            where_parts.push(format!(
                "{} IN ({placeholders})",
                quote_ident(key_col)
            ));
            for key in session_keys {
                params.push(Value::Text(key.clone()));
            }
            // Keep the semantic session-id predicate as a guard in case the
            // cached local key map is stale.
            where_parts.push(format!("{} = ?", quote_ident(session_col)));
            params.push(Value::Text(session_id.to_owned()));
        } else {
            where_parts.push(format!("{} = ?", quote_ident(session_col)));
            params.push(Value::Text(session_id.to_owned()));
        }

        if let Some(time_col) = tbl.time_col.as_deref() {
            let to_db_ts = |ts_ms: i64| {
                if time_col == "40050" {
                    ts_ms.div_euclid(1_000)
                } else {
                    ts_ms
                }
            };
            if let Some(start) = query.start_ts_ms {
                where_parts.push(format!("{} >= ?", quote_ident(time_col)));
                params.push(Value::Integer(to_db_ts(start)));
            }
            if let Some(end) = query.end_ts_ms {
                where_parts.push(format!("{} <= ?", quote_ident(time_col)));
                params.push(Value::Integer(to_db_ts(end)));
            }
        }

        let mut sql = format!(
            "SELECT {} FROM {} WHERE {}",
            message_select_cols(tbl)
                .iter()
                .map(|col| col.map_or_else(|| "NULL".to_owned(), quote_ident))
                .collect::<Vec<_>>()
                .join(", "),
            quote_ident(&tbl.table),
            where_parts.join(" AND ")
        );
        let order = match (tbl.time_col.as_deref(), tbl.id_col.as_deref()) {
            (Some(time), Some(id)) => Some(format!("{}, {}", quote_ident(time), quote_ident(id))),
            (Some(time), None) => Some(quote_ident(time)),
            (None, Some(id)) => Some(quote_ident(id)),
            (None, None) => None,
        };
        if let Some(order) = order {
            sql.push_str(" ORDER BY ");
            sql.push_str(&order);
        }
        if query.limit > 0 {
            sql.push_str(" LIMIT ? OFFSET ?");
            params.push(Value::Integer(usize_to_i64(query.limit)));
            params.push(Value::Integer(usize_to_i64(query.offset)));
        }

        let mut stmt = conn.prepare(&sql).map_err(|e| {
            MosuError::Database(format!("定向查询消息表 {} 失败: {e}", tbl.table))
        })?;
        let mut rows = stmt
            .query(params_from_iter(params.iter()))
            .map_err(|e| MosuError::Database(format!("执行定向消息查询失败: {e}")))?;
        let mut out = Vec::new();
        let mut seq = 0u64;
        while let Some(row) = rows.next().map_err(|e| {
            MosuError::Database(format!("遍历定向消息查询失败: {e}"))
        })? {
            seq += 1;
            let message = message_from_row(
                row,
                tbl,
                seq,
                contacts,
                &self.group_member_names,
                self.config.self_uid.as_deref(),
            )?;
            if query.kinds.is_empty() || query.kinds.contains(&message.kind) {
                out.push(message);
            }
        }
        Ok(out)
    }

    fn find_media_by_token(&self, token: &str) -> Option<PathBuf> {
        let token = token.trim().to_ascii_lowercase();
        if token.is_empty() {
            return None;
        }
        let mut guard = self.media_index.lock().ok()?;
        if guard.is_none() {
            let root = self.config.media_root.as_deref()?;
            *guard = Some(build_media_index(root));
        }
        guard.as_ref()?.get(&token).cloned()
    }

    fn resolve_media_inner(&self, media: &MediaRef) -> Result<ResolvedMedia> {
        if let Some(raw_path) = media.local_path.as_deref().filter(|s| !s.is_empty()) {
            let direct = PathBuf::from(raw_path);
            let candidate = if direct.is_file() {
                Some(direct)
            } else {
                self.config
                    .media_root
                    .as_ref()
                    .map(|root| root.join(raw_path))
                    .filter(|p| p.is_file())
            };

            if let Some(path) = candidate {
                let bytes = fs::read(&path)?;
                let mime_type = guess_mime(&path, &bytes, media.kind);
                return Ok(ResolvedMedia {
                    kind: media.kind,
                    local_path: Some(path.to_string_lossy().into_owned()),
                    mime_type,
                    bytes,
                });
            }
        }

        let token = media
            .md5
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .or_else(|| {
                media.local_path.as_deref().and_then(|raw| {
                    let stem = Path::new(raw)
                        .file_stem()
                        .and_then(|s| s.to_str())?
                        .to_ascii_lowercase();
                    if stem.len() == 32 && stem.bytes().all(|b| b.is_ascii_hexdigit()) {
                        Some(stem)
                    } else {
                        stem.split('_').next().map(str::to_owned)
                    }
                })
            });
        if let Some(token) = token
            && let Some(found) = self.find_media_by_token(&token)
        {
            let bytes = fs::read(&found)?;
            let mime_type = guess_mime(&found, &bytes, media.kind);
            return Ok(ResolvedMedia {
                kind: media.kind,
                local_path: Some(found.to_string_lossy().into_owned()),
                mime_type,
                bytes,
            });
        }

        Err(MosuError::NotFound("未找到对应的 QQ NT 媒体文件".to_owned()))
    }
}

impl MediaResolver for QqNtDataSource {
    fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
        self.resolve_media_inner(media)
    }
}

impl ChatDataSource for QqNtDataSource {
    fn source_kind(&self) -> SourceKind {
        SourceKind::QqNt
    }

    fn list_sessions(&self) -> Result<Vec<Session>> {
        let conn = self.lock_conn()?;
        let contacts = self.load_profile_map(&conn)?;

        let mut sessions: HashMap<String, Session> = HashMap::new();

        // 1. Seed from recent_contact_v3_table (if present)
        if let Some(recent) = &self.schema.recent_table {
            let select_cols = [
                Some(recent.id_col.as_str()),
                recent.title_col.as_deref(),
                recent.chat_type_col.as_deref(),
                recent.last_time_col.as_deref(),
                recent.preview_col.as_deref(),
                recent.unread_col.as_deref(),
                recent.pinned_col.as_deref(),
                recent.muted_col.as_deref(),
                recent.avatar_col.as_deref(),
            ];
            let sql = build_select_sql(&recent.table, &select_cols);
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| MosuError::Database(format!("查询最近会话表失败: {e}")))?;
            let mut rows = stmt
                .query([])
                .map_err(|e| MosuError::Database(format!("读取最近会话失败: {e}")))?;

            while let Some(row) = rows
                .next()
                .map_err(|e| MosuError::Database(format!("遍历最近会话失败: {e}")))?
            {
                let id = col_to_string(row, 0).unwrap_or_default();
                if id.is_empty() {
                    continue;
                }
                let chat_type = col_to_i64(row, 2).unwrap_or(1);
                let kind = match chat_type {
                    2 => SessionKind::Group,
                    103 | 104 => SessionKind::Official,
                    100 | 101 => SessionKind::System,
                    _ => SessionKind::Direct,
                };
                let title = if kind == SessionKind::Group {
                    // recent_contact 的 40093/40095 是最后发送者昵称，
                    // 不是群名。优先使用解密后的 group_info.db 群名/备注。
                    self.group_titles
                        .get(&id)
                        .cloned()
                        .or_else(|| contacts.get(&id).map(|c| c.display_name().to_owned()))
                        .unwrap_or_else(|| id.clone())
                } else {
                    col_to_string(row, 1)
                        .filter(|s| !s.is_empty())
                        .or_else(|| contacts.get(&id).map(|c| c.display_name().to_owned()))
                        .unwrap_or_else(|| id.clone())
                };
                let last_message_ts_ms = col_to_i64(row, 3)
                    .filter(|&v| v > 0)
                    .map(normalize_timestamp_ms);
                let last_message_preview = col_to_string(row, 4).filter(|s| !s.is_empty());
                let unread_count = col_to_i64(row, 5).unwrap_or(0).max(0) as u64;
                let is_pinned = col_to_bool(row, 6);
                let is_muted = col_to_bool(row, 7);
                let avatar = col_to_string(row, 8).filter(|s| !s.is_empty());

                sessions.insert(
                    id.clone(),
                    Session {
                        id,
                        source: SourceKind::QqNt,
                        kind,
                        title,
                        last_message_ts_ms,
                        last_message_preview,
                        message_count: 0,
                        unread_count,
                        is_pinned,
                        is_muted,
                        avatar,
                    },
                );
            }
        }

        // 2. Aggregate statistics and discover sessions from message tables
        let msg_tables: Vec<&MessageTableSchema> = [
            self.schema.c2c_table.as_ref(),
            self.schema.group_table.as_ref(),
            self.schema.generic_msg_table.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect();

        for tbl in msg_tables {
            let Some(session_col) = tbl.session_col.as_deref() else {
                continue;
            };
            let session_col = quote_ident(session_col);
            let key_expr = tbl
                .session_key_col
                .as_deref()
                .map(|col| format!("GROUP_CONCAT(DISTINCT {})", quote_ident(col)))
                .unwrap_or_else(|| "NULL".to_string());
            let max_expr = tbl
                .time_col
                .as_deref()
                .map(|col| format!("MAX({})", quote_ident(col)))
                .unwrap_or_else(|| "NULL".to_string());
            let table = quote_ident(&tbl.table);
            let sql = format!(
                "SELECT {session_col}, {key_expr}, COUNT(*), {max_expr}                  FROM {table}                  WHERE {session_col} IS NOT NULL AND {session_col} != ''                  GROUP BY {session_col}"
            );
            let mut stmt = conn.prepare(&sql).map_err(|e| {
                MosuError::Database(format!("聚合消息表 {} 会话失败: {e}", tbl.table))
            })?;
            let mut rows = stmt.query([]).map_err(|e| {
                MosuError::Database(format!("读取消息表 {} 会话聚合失败: {e}", tbl.table))
            })?;
            while let Some(row) = rows.next().map_err(|e| {
                MosuError::Database(format!("遍历消息表 {} 会话聚合失败: {e}", tbl.table))
            })? {
                let session_id = col_to_string(row, 0)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                if session_id.is_empty() {
                    continue;
                }
                if let Some(keys) = col_to_string(row, 1)
                    && let Ok(mut cache) = self.session_keys.lock()
                {
                    let cached = cache
                        .entry((tbl.table.clone(), session_id.clone()))
                        .or_default();
                    for key in keys.split(',').map(str::trim).filter(|key| !key.is_empty()) {
                        if !cached.iter().any(|existing| existing == key) {
                            cached.push(key.to_owned());
                        }
                    }
                }
                let message_count = col_to_i64(row, 2).unwrap_or(0).max(0) as u64;
                let last_ts_ms = col_to_i64(row, 3)
                    .filter(|&ts| ts > 0)
                    .map(normalize_timestamp_ms);
                let entry = sessions.entry(session_id.clone()).or_insert_with(|| {
                    let title = contacts
                        .get(&session_id)
                        .map(|c| c.display_name().to_owned())
                        .unwrap_or_else(|| session_id.clone());
                    let avatar = contacts.get(&session_id).and_then(|c| c.avatar.clone());
                    Session {
                        id: session_id.clone(),
                        source: SourceKind::QqNt,
                        kind: tbl.session_kind,
                        title,
                        last_message_ts_ms: None,
                        last_message_preview: None,
                        message_count: 0,
                        unread_count: 0,
                        is_pinned: false,
                        is_muted: false,
                        avatar,
                    }
                });
                entry.message_count = entry.message_count.saturating_add(message_count);
                if tbl.session_kind == SessionKind::Group {
                    entry.kind = SessionKind::Group;
                }
                if let Some(last_ts_ms) = last_ts_ms
                    && entry
                        .last_message_ts_ms
                        .is_none_or(|previous| last_ts_ms >= previous)
                {
                    entry.last_message_ts_ms = Some(last_ts_ms);
                }
            }
        }

        let mut list: Vec<Session> = sessions.into_values().collect();
        list.sort_by(|a, b| {
            b.is_pinned
                .cmp(&a.is_pinned)
                .then_with(|| b.last_message_ts_ms.cmp(&a.last_message_ts_ms))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(list)
    }

    fn list_contacts(&self) -> Result<Vec<Contact>> {
        let conn = self.lock_conn()?;
        let mut contacts = self.load_profile_map(&conn)?;

        // Supplement with senders discovered in message tables. Aggregate in
        // SQL instead of materializing every message just to learn identities.
        let msg_tables: Vec<&MessageTableSchema> = [
            self.schema.c2c_table.as_ref(),
            self.schema.group_table.as_ref(),
            self.schema.generic_msg_table.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect();

        for tbl in &msg_tables {
            let uid_col = tbl.sender_uid_col.as_deref();
            let uin_col = tbl.sender_uin_col.as_deref();
            let (Some(uid_col), Some(session_col)) = (uid_col, tbl.session_col.as_deref()) else {
                continue;
            };
            let name_expr = tbl
                .sender_name_col
                .as_deref()
                .map(|col| format!("MIN(NULLIF(TRIM({}), ''))", quote_ident(col)))
                .unwrap_or_else(|| "NULL".to_string());
            let fallback_expr = tbl
                .sender_name_fallback_col
                .as_deref()
                .map(|col| format!("MIN(NULLIF(TRIM({}), ''))", quote_ident(col)))
                .unwrap_or_else(|| "NULL".to_string());
            let uin_expr = uin_col
                .map(quote_ident)
                .unwrap_or_else(|| "NULL".to_string());
            let sql = format!(
                "SELECT {uid}, {uin}, {name_expr}, {fallback_expr}                  FROM {table}                  WHERE {uid} IS NOT NULL AND TRIM({uid}) != ''                  GROUP BY {uid}, {uin}",
                uid = quote_ident(uid_col),
                uin = uin_expr,
                table = quote_ident(&tbl.table),
            );
            let mut stmt = conn.prepare(&sql).map_err(|e| {
                MosuError::Database(format!("聚合消息表 {} 发送者失败: {e}", tbl.table))
            })?;
            let mut rows = stmt.query([]).map_err(|e| {
                MosuError::Database(format!("读取消息表 {} 发送者失败: {e}", tbl.table))
            })?;
            while let Some(row) = rows.next().map_err(|e| {
                MosuError::Database(format!("遍历消息表 {} 发送者失败: {e}", tbl.table))
            })? {
                let sender_uid = col_to_string(row, 0)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                let sender_uin = col_to_string(row, 1)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                let sender_id = if sender_uid.is_empty() {
                    sender_uin.clone()
                } else {
                    sender_uid
                };
                if sender_id.is_empty() {
                    continue;
                }
                let nickname = col_to_string(row, 2)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        col_to_string(row, 3)
                            .map(|s| s.trim().to_owned())
                            .filter(|s| !s.is_empty())
                    })
                    .unwrap_or_else(|| sender_id.clone());
                contacts.entry(sender_id.clone()).or_insert(Contact {
                    id: sender_id,
                    source: SourceKind::QqNt,
                    nickname,
                    remark: None,
                    alias: None,
                    avatar: None,
                    is_group: false,
                });
            }

            if tbl.session_kind == SessionKind::Group {
                let sql = format!(
                    "SELECT DISTINCT {} FROM {} WHERE {} IS NOT NULL AND TRIM({}) != ''",
                    quote_ident(session_col),
                    quote_ident(&tbl.table),
                    quote_ident(session_col),
                    quote_ident(session_col)
                );
                let mut stmt = conn.prepare(&sql).map_err(|e| {
                    MosuError::Database(format!("读取群会话列表失败: {e}"))
                })?;
                let session_ids = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|e| MosuError::Database(format!("查询群会话失败: {e}")))?;
                for session_id in session_ids.flatten() {
                    let nickname = self
                        .group_titles
                        .get(&session_id)
                        .cloned()
                        .unwrap_or_else(|| session_id.clone());
                    contacts.entry(session_id.clone()).or_insert(Contact {
                        id: session_id.clone(),
                        source: SourceKind::QqNt,
                        nickname,
                        remark: None,
                        alias: None,
                        avatar: None,
                        is_group: true,
                    });
                }
            }
        }

        let mut list: Vec<Contact> = contacts.into_values().collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(list)
    }

    fn query_messages(&self, query: &MessageQuery) -> Result<Vec<Message>> {
        if let Some(source) = query.source
            && source != SourceKind::QqNt
        {
            return Ok(Vec::new());
        }

        let conn = self.lock_conn()?;
        let contacts = self.load_profile_map(&conn)?;

        let msg_tables: Vec<&MessageTableSchema> = [
            self.schema.c2c_table.as_ref(),
            self.schema.group_table.as_ref(),
            self.schema.generic_msg_table.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect();

        if let Some(session_id) = query.session_id.as_deref() {
            let cache = self
                .session_keys
                .lock()
                .map_err(|_| MosuError::Database("QQ 会话索引缓存锁已污染".to_owned()))?;
            let indexed_tables: Vec<(&MessageTableSchema, Vec<String>)> = msg_tables
                .iter()
                .filter_map(|tbl| {
                    let keys = cache
                        .get(&(tbl.table.clone(), session_id.to_owned()))?
                        .clone();
                    (!keys.is_empty()).then_some((*tbl, keys))
                })
                .collect();
            drop(cache);
            if indexed_tables.len() == 1 {
                let (tbl, keys) = &indexed_tables[0];
                return self.read_messages_for_indexed_session(
                    &conn,
                    tbl,
                    &contacts,
                    session_id,
                    keys,
                    query,
                );
            }
        }

        let mut all = Vec::new();
        for tbl in msg_tables {
            let mut msgs = self.read_messages_from_table(&conn, tbl, &contacts)?;
            all.append(&mut msgs);
        }

        all.retain(|m| {
            if let Some(ref sid) = query.session_id
                && m.session_id != *sid
            {
                return false;
            }
            if let Some(start) = query.start_ts_ms
                && m.timestamp_ms < start
            {
                return false;
            }
            if let Some(end) = query.end_ts_ms
                && m.timestamp_ms > end
            {
                return false;
            }
            query.kinds.is_empty() || query.kinds.contains(&m.kind)
        });

        all.sort_by(|a, b| {
            a.timestamp_ms
                .cmp(&b.timestamp_ms)
                .then_with(|| a.id.cmp(&b.id))
        });

        let iter = all.into_iter().skip(query.offset);
        if query.limit > 0 {
            Ok(iter.take(query.limit).collect())
        } else {
            Ok(iter.collect())
        }
    }

    fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
        self.resolve_media_inner(media)
    }

    fn account(&self) -> Result<Option<Account>> {
        let uid = self
            .config
            .self_uid
            .clone()
            .or_else(|| self.login_account.as_ref().map(|account| account.uid.clone()));
        let Some(uid) = uid else {
            return Ok(None);
        };
        let conn = self.lock_conn()?;
        let contacts = self.load_profile_map(&conn)?;
        let login = self.login_account.as_ref().filter(|account| account.uid == uid);
        let display_name = login
            .map(|account| account.nick.trim())
            .filter(|nick| !nick.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                contacts
                    .get(&uid)
                    .map(|c| c.display_name().to_owned())
            })
            .unwrap_or_else(|| uid.clone());
        let alias = login
            .map(|account| account.uin.trim())
            .filter(|uin| !uin.is_empty())
            .map(str::to_owned)
            .or_else(|| contacts.get(&uid).and_then(|c| c.alias.clone()));
        let avatar = login
            .and_then(|account| account.avatar.clone())
            .or_else(|| contacts.get(&uid).and_then(|c| c.avatar.clone()));
        Ok(Some(Account {
            id: uid,
            source: SourceKind::QqNt,
            display_name,
            alias,
            avatar,
            data_dir: self
                .config
                .db_path
                .parent()
                .map(|p| p.to_string_lossy().into_owned()),
        }))
    }
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn build_select_sql(table: &str, cols: &[Option<&str>]) -> String {
    let parts: Vec<String> = cols
        .iter()
        .map(|opt| match opt {
            Some(col) => quote_ident(col),
            None => "NULL".to_owned(),
        })
        .collect();
    format!("SELECT {} FROM {}", parts.join(", "), quote_ident(table))
}

fn list_tables(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .map_err(|e| MosuError::Database(format!("读取 sqlite_master 失败: {e}")))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| MosuError::Database(format!("执行 sqlite_master 查询失败: {e}")))?;
    let mut names = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| MosuError::Database(format!("遍历表列表失败: {e}")))?
    {
        if let Ok(name) = row.get::<_, String>(0) {
            names.push(name);
        }
    }
    Ok(names)
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let sql = format!("PRAGMA table_info({})", quote_ident(table));
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| MosuError::Database(format!("读取表 {table} 列信息失败: {e}")))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| MosuError::Database(format!("执行 PRAGMA table_info({table}) 失败: {e}")))?;
    let mut cols = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| MosuError::Database(format!("遍历表 {table} 列失败: {e}")))?
    {
        if let Ok(name) = row.get::<_, String>(1) {
            cols.push(name);
        }
    }
    Ok(cols)
}

fn pick_table<'a>(tables: &'a [String], candidates: &[&str]) -> Option<&'a str> {
    for cand in candidates {
        if let Some(found) = tables.iter().find(|t| t.eq_ignore_ascii_case(cand)) {
            return Some(found.as_str());
        }
    }
    None
}

fn pick_col(cols: &[String], candidates: &[&str]) -> Option<String> {
    for cand in candidates {
        if let Some(found) = cols.iter().find(|c| c.eq_ignore_ascii_case(cand)) {
            return Some(found.clone());
        }
    }
    None
}

fn probe_message_table(
    conn: &Connection,
    table: &str,
    session_kind: SessionKind,
) -> Result<MessageTableSchema> {
    let cols = table_columns(conn, table)?;
    let session_candidates: &[&str] = match session_kind {
        SessionKind::Group => &[
            "40021",
            "40030",
            "group_uin",
            "group_code",
            "group_id",
            "peer_uid",
            "session_id",
            "chat_id",
        ],
        _ => &[
            "40021",
            "40030",
            "peer_uid",
            "peer_uin",
            "peer",
            "session_id",
            "chat_id",
            "40020",
            "sender_uid",
        ],
    };
    let sender_name_candidates: &[&str] = match session_kind {
        // Real QQ NT group rows store the group card in 40090 and the default
        // nickname in 40093. Prefer the card, then fall back to nickname.
        SessionKind::Group => &[
            "40090",
            "40093",
            "send_member_name",
            "send_nick_name",
            "sender_name",
            "nick_name",
            "nickname",
        ],
        _ => &[
            "40093",
            "send_nick_name",
            "sender_name",
            "nick_name",
            "nickname",
            "40090",
        ],
    };
    let sender_name_fallback_candidates: &[&str] = match session_kind {
        SessionKind::Group => &["40093", "send_nick_name", "sender_name", "nickname"],
        _ => &["send_nick_name", "sender_name", "nickname", "40090"],
    };

    Ok(MessageTableSchema {
        table: table.to_owned(),
        session_kind,
        id_col: pick_col(&cols, &["40001", "msg_id", "id", "msg_seq", "40003"]),
        session_col: pick_col(&cols, session_candidates),
        session_key_col: pick_col(&cols, &["40027", "session_key"]),
        sender_uid_col: pick_col(
            &cols,
            &[
                "40020",
                "sender_uid",
                "sender_id",
                "sender",
                "from_uid",
            ],
        ),
        sender_uin_col: pick_col(&cols, &["40033", "sender_uin"]),
        sender_name_col: pick_col(&cols, sender_name_candidates),
        sender_name_fallback_col: pick_col(&cols, sender_name_fallback_candidates),
        // 40050 is the real Unix-second send time in both c2c_msg_table and
        // group_msg_table. Do not put 40051 here: recent_contact uses it for a
        // protobuf preview, not a timestamp.
        time_col: pick_col(
            &cols,
            &[
                "40050",
                "msg_time_ms",
                "timestamp_ms",
                "msg_time",
                "timestamp",
                "time",
                "create_time",
            ],
        ),
        type_col: pick_col(&cols, &["40011", "msg_type", "type", "raw_type"]),
        content_col: pick_col(
            &cols,
            &[
                "40800",
                "msg_content",
                "content",
                "body",
                "elements",
                "payload",
            ],
        ),
        direction_col: pick_col(&cols, &["40013", "direction", "msg_direction"]),
        // 40093 is a nickname in real tables, never a boolean is_self column.
        is_self_col: pick_col(&cols, &["is_self", "is_send", "from_self"]),
    })
}

fn detect_schema(conn: &Connection) -> Result<DetectedSchema> {
    let tables = list_tables(conn)?;
    let mut schema = DetectedSchema::default();

    if let Some(t) = pick_table(&tables, &["c2c_msg_table"]) {
        schema.c2c_table = Some(probe_message_table(conn, t, SessionKind::Direct)?);
    }
    if let Some(t) = pick_table(&tables, &["group_msg_table"]) {
        schema.group_table = Some(probe_message_table(conn, t, SessionKind::Group)?);
    }
    if schema.c2c_table.is_none()
        && schema.group_table.is_none()
        && let Some(t) = pick_table(&tables, &["messages", "msg_table", "chat_messages"])
    {
        schema.generic_msg_table = Some(probe_message_table(conn, t, SessionKind::Direct)?);
    }

    if let Some(t) = pick_table(
        &tables,
        &[
            "recent_contact_v3_table",
            "recent_contact_table",
            "sessions",
        ],
    ) {
        let cols = table_columns(conn, t)?;
        if let Some(id_col) = pick_col(
            &cols,
            &["40021", "peer_uid", "peer_uin", "session_id", "id"],
        ) {
            schema.recent_table = Some(RecentTableSchema {
                table: t.to_owned(),
                id_col,
                title_col: pick_col(
                    &cols,
                    &[
                        "40095",
                        "40093",
                        "40090",
                        "remark",
                        "peer_name",
                        "nick_name",
                        "nickname",
                        "title",
                    ],
                ),
                chat_type_col: pick_col(&cols, &["40010", "chat_type", "kind"]),
                last_time_col: pick_col(
                    &cols,
                    &[
                        "40050",
                        "last_msg_time",
                        "msg_time",
                        "last_message_ts_ms",
                        "timestamp",
                    ],
                ),
                preview_col: pick_col(
                    &cols,
                    &["msg_preview", "last_message_preview", "content", "preview"],
                ),
                unread_col: pick_col(&cols, &["unread_cnt", "unread_count"]),
                pinned_col: pick_col(&cols, &["is_top", "is_pinned", "top_flag"]),
                muted_col: pick_col(&cols, &["is_muted", "msg_disturb"]),
                avatar_col: pick_col(&cols, &["avatar", "avatar_url"]),
            });
        }
    }

    if let Some(t) = pick_table(
        &tables,
        &["profile_info", "friend_list", "contacts", "buddy_table"],
    ) {
        let cols = table_columns(conn, t)?;
        if let Some(id_col) = pick_col(&cols, &["1000", "uid", "uin", "id", "peer_uid"]) {
            schema.profile_table = Some(ProfileTableSchema {
                table: t.to_owned(),
                id_col,
                nick_col: pick_col(&cols, &["20002", "nick", "nickname", "nick_name", "name"]),
                remark_col: pick_col(&cols, &["20009", "remark", "remark_name"]),
                alias_col: pick_col(&cols, &["qid", "alias", "uin"]),
                avatar_col: pick_col(&cols, &["avatar", "avatar_url"]),
                is_group_col: pick_col(&cols, &["is_group"]),
            });
        }
    }

    Ok(schema)
}

fn col_to_string(row: &Row<'_>, idx: usize) -> Option<String> {
    match row.get_ref(idx).ok()? {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) => Some(f.to_string()),
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => std::str::from_utf8(bytes).ok().map(str::to_owned),
    }
}

fn col_to_i64(row: &Row<'_>, idx: usize) -> Option<i64> {
    match row.get_ref(idx).ok()? {
        ValueRef::Integer(i) => Some(i),
        ValueRef::Real(f) => Some(f as i64),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse::<i64>().ok(),
        ValueRef::Null | ValueRef::Blob(_) => None,
    }
}

fn col_to_bool(row: &Row<'_>, idx: usize) -> bool {
    match row.get_ref(idx).ok() {
        Some(ValueRef::Integer(i)) => i != 0,
        Some(ValueRef::Text(bytes)) => {
            matches!(
                std::str::from_utf8(bytes).unwrap_or("").trim(),
                "1" | "true" | "TRUE" | "yes"
            )
        }
        _ => false,
    }
}

fn extract_content_col(row: &Row<'_>, idx: usize) -> (String, Option<MediaRef>, Option<MessageKind>) {
    match row.get_ref(idx).ok() {
        Some(ValueRef::Blob(bytes)) => {
            let parsed = parse_message_blob(bytes);
            (parsed.text, parsed.media, parsed.kind_hint)
        }
        Some(ValueRef::Text(bytes)) => {
            let text = String::from_utf8_lossy(bytes).into_owned();
            let kind_hint = if text.is_empty() {
                None
            } else {
                Some(MessageKind::Text)
            };
            (text, None, kind_hint)
        }
        Some(ValueRef::Integer(i)) => (i.to_string(), None, Some(MessageKind::Text)),
        Some(ValueRef::Real(f)) => (f.to_string(), None, Some(MessageKind::Text)),
        Some(ValueRef::Null) | None => (String::new(), None, None),
    }
}

fn usize_to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

const fn normalize_timestamp_ms(ts: i64) -> i64 {
    if ts == 0 {
        return 0;
    }
    if ts.abs() < 10_000_000_000 {
        ts.saturating_mul(1_000)
    } else {
        ts
    }
}

fn map_message_kind(raw_type: i32, kind_hint: Option<MessageKind>) -> MessageKind {
    if let Some(hint) = kind_hint
        && hint != MessageKind::Text
    {
        return hint;
    }
    match raw_type {
        1 | 2 | 11 => kind_hint.unwrap_or(MessageKind::Text),
        3 => kind_hint.unwrap_or(MessageKind::File),
        5 => MessageKind::System,
        6 => kind_hint.unwrap_or(MessageKind::Voice),
        7 => kind_hint.unwrap_or(MessageKind::Video),
        8 => MessageKind::Forward,
        9 => MessageKind::Quote,
        _ => kind_hint.unwrap_or(MessageKind::Unknown),
    }
}

fn media_preference(path: &Path) -> u8 {
    let text = path.to_string_lossy();
    let lower = text.to_ascii_lowercase();
    if lower.contains("/thumb/") || lower.contains("_720") || lower.contains("_198") {
        3
    } else if lower.contains("/ori/") || lower.contains("_0.") {
        2
    } else {
        1
    }
}

fn media_token_from_file(name: &str) -> Option<String> {
    let stem = name
        .rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_ascii_lowercase();
    if stem.len() == 32 && stem.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(stem);
    }
    let token = stem.split('_').next()?;
    (token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())).then(|| token.to_owned())
}

fn collect_media_index(dir: &Path, out: &mut HashMap<String, (u8, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_media_index(&path, out);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(token) = media_token_from_file(name) else {
            continue;
        };
        let score = media_preference(&path);
        match out.get(&token) {
            Some((previous_score, _)) if *previous_score > score => {}
            _ => {
                out.insert(token, (score, path));
            }
        }
    }
}

fn build_media_index(root: &Path) -> HashMap<String, PathBuf> {
    let mut scored = HashMap::new();
    for name in ["Pic", "Emoji", "Ptt", "Video", "File", "dataline"] {
        let candidate = root.join(name);
        if candidate.is_dir() {
            collect_media_index(&candidate, &mut scored);
        }
    }
    scored
        .into_iter()
        .map(|(token, (_score, path))| (token, path))
        .collect()
}

fn guess_mime(path: &Path, bytes: &[u8], kind: MediaKind) -> Option<String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png".to_owned());
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg".to_owned());
    }
    if bytes.starts_with(b"GIF8") {
        return Some("image/gif".to_owned());
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp".to_owned());
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf".to_owned());
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("jpg" | "jpeg") => Some("image/jpeg".to_owned()),
        Some("png") => Some("image/png".to_owned()),
        Some("gif") => Some("image/gif".to_owned()),
        Some("webp") => Some("image/webp".to_owned()),
        Some("mp4") => Some("video/mp4".to_owned()),
        Some("amr") => Some("audio/amr".to_owned()),
        Some("wav") => Some("audio/wav".to_owned()),
        Some("mp3") => Some("audio/mpeg".to_owned()),
        Some("pdf") => Some("application/pdf".to_owned()),
        _ => match kind {
            MediaKind::Image | MediaKind::Thumbnail => Some("application/octet-stream".to_owned()),
            MediaKind::Voice => Some("audio/octet-stream".to_owned()),
            MediaKind::Video => Some("video/octet-stream".to_owned()),
            _ => Some("application/octet-stream".to_owned()),
        },
    }
}
