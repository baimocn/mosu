//! Read-only, zero-interference QQ NT `ChatDataSource` and `MediaResolver` implementation.
//!
//! Supports opening an already-decrypted `nt_msg_plain.db` directly or decrypting an encrypted
//! `nt_msg.db` on demand into a separate cache directory without modifying the original QQ NT files.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use mosu_model::{
    Account, ChatDataSource, Contact, MediaKind, MediaRef, MediaResolver, Message, MessageKind,
    MessageQuery, MosuError, ResolvedMedia, Result, Session, SessionKind, SourceKind,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row};
use serde::{Deserialize, Serialize};

use crate::locate::{DEFAULT_ALLOW_MISMATCH, unlock};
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
    sender_id_col: Option<String>,
    sender_name_col: Option<String>,
    time_col: Option<String>,
    type_col: Option<String>,
    content_col: Option<String>,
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

/// Read-only QQ NT data source implementing [`ChatDataSource`] and [`MediaResolver`].
pub struct QqNtDataSource {
    config: QqNtConfig,
    plain_db_path: PathBuf,
    conn: Mutex<Connection>,
    schema: DetectedSchema,
}

impl QqNtDataSource {
    /// Opens a QQ NT database (plaintext or encrypted with on-demand unlock to cache).
    pub fn open(config: QqNtConfig) -> Result<Self> {
        if !config.db_path.exists() {
            return Err(MosuError::NotFound(format!(
                "QQ NT 数据库不存在: {}",
                config.db_path.display()
            )));
        }

        let plain_db_path = if is_qqnt(&config.db_path) {
            let key = config.key.as_deref().ok_or_else(|| {
                MosuError::Crypto("检测到加密 QQ NT 数据库，但未提供解密密钥".to_owned())
            })?;
            let header = sniff(&config.db_path)?;
            let cache_dir = config
                .cache_dir
                .clone()
                .unwrap_or_else(|| std::env::temp_dir().join("mosu-qqnt-cache"));
            fs::create_dir_all(&cache_dir)?;

            let stem = config
                .db_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("nt_msg");
            let salt_prefix = &header.salt_hex()[..8];
            let cached = cache_dir.join(format!("{stem}_{salt_prefix}_plain.db"));

            let needs_unlock = match (fs::metadata(&config.db_path), fs::metadata(&cached)) {
                (Ok(src_m), Ok(dst_m)) => match (src_m.modified(), dst_m.modified()) {
                    (Ok(src_t), Ok(dst_t)) => src_t > dst_t,
                    _ => false,
                },
                _ => true,
            };

            if needs_unlock {
                let report = crate::locate::verify(&config.db_path, key)?;
                if !report.valid {
                    return Err(MosuError::Crypto(
                        report
                            .error
                            .unwrap_or_else(|| "QQ NT 数据库密钥校验失败".to_owned()),
                    ));
                }
                unlock(&config.db_path, key, &cached, config.allow_mismatch)?;
            }
            cached
        } else {
            config.db_path.clone()
        };

        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&plain_db_path, flags)
            .map_err(|e| MosuError::Database(format!("只读打开 SQLite 失败: {e}")))?;
        conn.execute_batch("PRAGMA query_only = ON;")
            .map_err(|e| MosuError::Database(format!("设置只读模式失败: {e}")))?;

        let schema = detect_schema(&conn)?;

        Ok(Self {
            config,
            plain_db_path,
            conn: Mutex::new(conn),
            schema,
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
        let mut map = HashMap::new();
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
        let select_cols = [
            tbl.id_col.as_deref(),
            tbl.session_col.as_deref(),
            tbl.sender_id_col.as_deref(),
            tbl.sender_name_col.as_deref(),
            tbl.time_col.as_deref(),
            tbl.type_col.as_deref(),
            tbl.content_col.as_deref(),
            tbl.is_self_col.as_deref(),
        ];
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
            let id = col_to_string(row, 0)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("{}_{}", tbl.table, seq));
            let sender_id = col_to_string(row, 2).unwrap_or_default();
            let session_id = col_to_string(row, 1)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| sender_id.clone());

            let raw_ts = col_to_i64(row, 4).unwrap_or(0);
            let timestamp_ms = normalize_timestamp_ms(raw_ts);
            let raw_type = col_to_i64(row, 5).unwrap_or(0) as i32;

            let is_self = if tbl.is_self_col.is_some() {
                col_to_bool(row, 7)
            } else if let Some(self_uid) = self.config.self_uid.as_deref() {
                !sender_id.is_empty() && sender_id == self_uid
            } else {
                false
            };

            let sender_name = col_to_string(row, 3)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    contacts
                        .get(&sender_id)
                        .map(|c| c.display_name().to_owned())
                })
                .unwrap_or_else(|| sender_id.clone());

            let (content, media, kind_hint) = extract_content_col(row, 6);
            let kind = map_message_kind(raw_type, kind_hint);

            out.push(Message {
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
            });
        }

        Ok(out)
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

        if let (Some(md5), Some(root)) = (
            media.md5.as_deref().filter(|s| !s.is_empty()),
            self.config.media_root.as_deref(),
        ) && let Some(found) = find_file_by_token(root, &md5.to_ascii_lowercase())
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
                let title = col_to_string(row, 1)
                    .filter(|s| !s.is_empty())
                    .or_else(|| contacts.get(&id).map(|c| c.display_name().to_owned()))
                    .unwrap_or_else(|| id.clone());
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
            let msgs = self.read_messages_from_table(&conn, tbl, &contacts)?;
            for msg in msgs {
                if msg.session_id.is_empty() {
                    continue;
                }
                let entry = sessions.entry(msg.session_id.clone()).or_insert_with(|| {
                    let title = contacts
                        .get(&msg.session_id)
                        .map(|c| c.display_name().to_owned())
                        .unwrap_or_else(|| msg.session_id.clone());
                    let avatar = contacts
                        .get(&msg.session_id)
                        .and_then(|c| c.avatar.clone());
                    Session {
                        id: msg.session_id.clone(),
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

                entry.message_count += 1;
                if tbl.session_kind == SessionKind::Group {
                    entry.kind = SessionKind::Group;
                }
                if entry
                    .last_message_ts_ms
                    .is_none_or(|prev| msg.timestamp_ms >= prev)
                {
                    entry.last_message_ts_ms = Some(msg.timestamp_ms);
                    if !msg.content.is_empty() {
                        entry.last_message_preview = Some(msg.content);
                    }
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

        // Supplement with peers/senders discovered in message tables when not already in profile_info.
        let msg_tables: Vec<&MessageTableSchema> = [
            self.schema.c2c_table.as_ref(),
            self.schema.group_table.as_ref(),
            self.schema.generic_msg_table.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect();

        for tbl in msg_tables {
            let msgs = self.read_messages_from_table(&conn, tbl, &contacts)?;
            for msg in msgs {
                if !msg.sender_id.is_empty() {
                    contacts
                        .entry(msg.sender_id.clone())
                        .or_insert_with(|| Contact {
                            id: msg.sender_id.clone(),
                            source: SourceKind::QqNt,
                            nickname: msg.sender_name.clone(),
                            remark: None,
                            alias: None,
                            avatar: None,
                            is_group: false,
                        });
                }
                if tbl.session_kind == SessionKind::Group && !msg.session_id.is_empty() {
                    contacts
                        .entry(msg.session_id.clone())
                        .or_insert_with(|| Contact {
                            id: msg.session_id.clone(),
                            source: SourceKind::QqNt,
                            nickname: msg.session_id.clone(),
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
        let Some(uid) = self.config.self_uid.clone() else {
            return Ok(None);
        };
        let conn = self.lock_conn()?;
        let contacts = self.load_profile_map(&conn)?;
        let display_name = contacts
            .get(&uid)
            .map(|c| c.display_name().to_owned())
            .unwrap_or_else(|| uid.clone());
        let alias = contacts.get(&uid).and_then(|c| c.alias.clone());
        let avatar = contacts.get(&uid).and_then(|c| c.avatar.clone());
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
            "40027",
            "group_uin",
            "group_code",
            "group_id",
            "peer_uid",
            "40021",
            "session_id",
            "chat_id",
        ],
        _ => &[
            "40021",
            "peer_uid",
            "peer_uin",
            "peer",
            "session_id",
            "chat_id",
            "40020",
            "sender_uid",
        ],
    };

    Ok(MessageTableSchema {
        table: table.to_owned(),
        session_kind,
        id_col: pick_col(&cols, &["40001", "msg_id", "id", "msg_seq", "40003"]),
        session_col: pick_col(&cols, session_candidates),
        sender_id_col: pick_col(
            &cols,
            &[
                "40020",
                "40030",
                "sender_uid",
                "sender_uin",
                "sender_id",
                "sender",
                "from_uid",
            ],
        ),
        sender_name_col: pick_col(
            &cols,
            &[
                "40033",
                "send_nick_name",
                "sender_name",
                "nick_name",
                "nickname",
                "send_member_name",
            ],
        ),
        time_col: pick_col(
            &cols,
            &[
                "40051",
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
        is_self_col: pick_col(&cols, &["40093", "is_self", "is_send", "from_self"]),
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
                        "40033",
                        "peer_name",
                        "remark",
                        "nick_name",
                        "nickname",
                        "title",
                    ],
                ),
                chat_type_col: pick_col(&cols, &["40010", "chat_type", "kind"]),
                last_time_col: pick_col(
                    &cols,
                    &[
                        "40051",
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
        1 | 2 => kind_hint.unwrap_or(MessageKind::Text),
        3 => MessageKind::File,
        5 => MessageKind::System,
        6 => MessageKind::Voice,
        7 => MessageKind::Video,
        8 => MessageKind::Forward,
        9 => MessageKind::Quote,
        11 => MessageKind::Emoticon,
        _ => kind_hint.unwrap_or(MessageKind::Unknown),
    }
}

fn find_file_by_token(dir: &Path, token_lower: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if let Some(found) = find_file_by_token(&path, token_lower) {
                return Some(found);
            }
        } else if ft.is_file()
            && let Some(name) = entry.file_name().to_str()
            && name.to_ascii_lowercase().contains(token_lower)
        {
            return Some(path);
        }
    }
    None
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
