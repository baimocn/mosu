//! Read-only WeChat PC/Linux data source adapter (`WeChatConfig`, `WeChatDataSource`).
//!
//! Supports opening already-decrypted SQLite directories as well as on-demand SQLCipher 4
//! decryption via [`mosu_crypto::decrypt_file`] into a cache directory.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use md5::{Digest, Md5};
use mosu_crypto::{
    Key, MAGIC as SQLITE_MAGIC, WAL_HEADER_SIZE, WECHAT_PC, clone_file_cow,
    decrypt_file_incremental, decrypt_wal, first_page, parse_key, verify_key,
};
use mosu_model::{
    Account, ChatDataSource, Contact, MediaKind, MediaRef, MediaResolver, Message, MessageKind,
    MessageQuery, Moment, MomentComment, MosuError, ResolvedMedia, Result, Session, SessionKind,
    SourceKind,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::media::{
    MediaStore, convert_wxgf_to_png, decode_image, decrypt_emoticon, derive_emoticon_key,
    find_emoticon_seed, mime_from_ext, sniff_ext,
};
use crate::msgparse::{
    PbValue, decompress, parse_message_detail, parse_pb, readable_from_xml, split_sender_prefix,
    xml_attr, xml_tag_text,
};

/// Configuration for opening a [`WeChatDataSource`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WeChatConfig {
    /// WeChat account root directory (containing `db_storage/`) or a directory of
    /// already-decrypted SQLite database files.
    pub data_dir: PathBuf,
    /// Optional SQLCipher 4 key (64-char hex raw key or passphrase accepted by
    /// [`mosu_crypto::parse_key`]). When `None`, databases are expected to be plaintext SQLite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db_key: Option<String>,
    /// Cache directory for on-demand decrypted databases. Defaults to `<data_dir>/.mosu_cache`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_dir: Option<PathBuf>,
    /// Optional 16-byte image V2 AES-128 key encoded as 32 hex chars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub img_key_hex: Option<String>,
    /// Optional custom emoticon seed (8–12 digit string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoticon_seed: Option<String>,
    /// Optional current account wxid (inferred from `data_dir` name if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_wxid: Option<String>,
    /// Maximum allowed per-page HMAC mismatches during SQLCipher decryption (default: 0).
    #[serde(default)]
    pub allow_mismatch: usize,
}

impl WeChatConfig {
    /// Creates a minimal configuration pointing at `data_dir`.
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            ..Self::default()
        }
    }

    /// Sets the SQLCipher 4 database key or passphrase.
    #[must_use]
    pub fn with_db_key(mut self, key: impl Into<String>) -> Self {
        self.db_key = Some(key.into());
        self
    }

    /// Sets the cache directory for decrypted databases.
    #[must_use]
    pub fn with_cache_dir(mut self, cache_dir: impl Into<PathBuf>) -> Self {
        self.cache_dir = Some(cache_dir.into());
        self
    }

    /// Sets the 32-char hex AES-128 key for V2 image decryption.
    #[must_use]
    pub fn with_img_key_hex(mut self, img_key_hex: impl Into<String>) -> Self {
        self.img_key_hex = Some(img_key_hex.into());
        self
    }

    /// Sets the custom emoticon derivation seed.
    #[must_use]
    pub fn with_emoticon_seed(mut self, seed: impl Into<String>) -> Self {
        self.emoticon_seed = Some(seed.into());
        self
    }

    /// Sets the current account wxid.
    #[must_use]
    pub fn with_self_wxid(mut self, wxid: impl Into<String>) -> Self {
        self.self_wxid = Some(wxid.into());
        self
    }

    /// Sets the maximum allowed page HMAC mismatch count during decryption.
    #[must_use]
    pub const fn with_allow_mismatch(mut self, allow_mismatch: usize) -> Self {
        self.allow_mismatch = allow_mismatch;
        self
    }
}

/// Read-only WeChat PC/Linux data source adapter.
pub struct WeChatDataSource {
    config: WeChatConfig,
    user_dir: PathBuf,
    db_root: PathBuf,
    cache_dir: PathBuf,
    img_aes_key: Option<[u8; 16]>,
    decrypted_paths: Mutex<HashMap<PathBuf, PathBuf>>,
    contacts_cache: OnceLock<HashMap<String, Contact>>,
    group_member_names: OnceLock<HashMap<String, String>>,
    media_store: OnceLock<MediaStore>,
}

impl WeChatDataSource {
    /// Opens a WeChat data source from the provided [`WeChatConfig`].
    pub fn open(config: WeChatConfig) -> Result<Self> {
        if !config.data_dir.exists() {
            return Err(MosuError::NotFound(format!(
                "WeChat data directory not found: {}",
                config.data_dir.display()
            )));
        }

        let (user_dir, db_root) = resolve_dirs(&config.data_dir);
        let cache_dir = config
            .cache_dir
            .clone()
            .unwrap_or_else(|| user_dir.join(".mosu_cache"));

        let img_aes_key = match config.img_key_hex.as_deref() {
            Some(hex_str) if !hex_str.trim().is_empty() => {
                let bytes = hex::decode(hex_str.trim())
                    .map_err(|e| MosuError::InvalidArgument(format!("invalid img_key_hex: {e}")))?;
                if bytes.len() != 16 {
                    return Err(MosuError::InvalidArgument(format!(
                        "img_key_hex must decode to 16 bytes, got {}",
                        bytes.len()
                    )));
                }
                let mut arr = [0u8; 16];
                arr.copy_from_slice(&bytes);
                Some(arr)
            }
            _ => None,
        };

        Ok(Self {
            config,
            user_dir,
            db_root,
            cache_dir,
            img_aes_key,
            decrypted_paths: Mutex::new(HashMap::new()),
            contacts_cache: OnceLock::new(),
            group_member_names: OnceLock::new(),
            media_store: OnceLock::new(),
        })
    }

    /// Computes WeChat's per-session message table name (`Msg_<md5(username)>`).
    #[must_use]
    pub fn table_for(username: &str) -> String {
        let mut hasher = Md5::new();
        hasher.update(username.as_bytes());
        format!("Msg_{}", hex::encode(hasher.finalize()))
    }

    /// Returns the inferred or configured wxid for the current account.
    #[must_use]
    pub fn self_wxid(&self) -> Option<String> {
        if let Some(wxid) = self.config.self_wxid.as_deref().filter(|s| !s.is_empty()) {
            return Some(wxid.to_string());
        }
        let dir_name = self.user_dir.file_name()?.to_str()?;
        if dir_name.starts_with("wxid_") {
            // Strip trailing `_xxxx` suffix if present (e.g., `wxid_abc_e027` -> `wxid_abc`).
            if let Some((prefix, suffix)) = dir_name.rsplit_once('_')
                && prefix.starts_with("wxid_")
                && suffix.len() == 4
                && suffix.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Some(prefix.to_string());
            }
            return Some(dir_name.to_string());
        }
        None
    }

    /// Lists Moments entries from `sns.db` (`SnsTimeLine` + optional `SnsMessage_tmp3`),
    /// ordered by timestamp descending.
    pub fn list_moments(&self, limit: usize, offset: usize) -> Result<Vec<Moment>> {
        let Some(sns_path) = self.locate_db(&["sns/sns.db", "sns.db"]) else {
            return Ok(Vec::new());
        };
        let conn = self.open_readonly_db(&sns_path)?;
        let contacts = self.contacts_map()?;
        let interactions = load_sns_interactions(&conn, contacts);

        let mut stmt = match conn.prepare("SELECT tid, user_name, content FROM SnsTimeLine") {
            Ok(s) => s,
            Err(_) => return Ok(Vec::new()),
        };

        let mut rows = stmt.query([]).map_err(db_err)?;
        let mut moments = Vec::new();
        while let Some(row) = rows.next().map_err(db_err)? {
            let tid = read_string_or_int(row, 0).unwrap_or_default();
            let row_user = row
                .get::<_, Option<String>>(1)
                .ok()
                .flatten()
                .unwrap_or_default();
            let content_bytes = read_bytes_col(row, 2);

            let Some(mut moment) = parse_sns_xml(&tid, &row_user, &content_bytes, contacts) else {
                continue;
            };

            if let Some(inter) = interactions
                .get(&tid)
                .or_else(|| interactions.get(&moment.id))
            {
                for like in &inter.likes {
                    if !moment.likes.contains(like) {
                        moment.likes.push(like.clone());
                    }
                }
                for comment in &inter.comments {
                    let dup = moment.comments.iter().any(|existing| {
                        (existing.comment_id.is_some() && existing.comment_id == comment.comment_id)
                            || (existing.author_id == comment.author_id
                                && existing.content == comment.content)
                    });
                    if !dup {
                        moment.comments.push(comment.clone());
                    }
                }
            }
            moments.push(moment);
        }

        moments.sort_by(|a, b| {
            b.timestamp_ms
                .cmp(&a.timestamp_ms)
                .then_with(|| a.id.cmp(&b.id))
        });

        let end = offset.saturating_add(limit);
        Ok(moments
            .into_iter()
            .skip(offset)
            .take(end - offset)
            .collect())
    }

    /// Computes a lightweight metadata fingerprint (`size + mtime`) across WeChat's active
    /// ingested SQLite databases (`message_*.db`, `sns.db`, `contact.db`, `session.db`) and
    /// their `-wal` sidecars without decrypting any file.
    ///
    /// Ignores non-ingested noisy databases (`biz_message*`, `message_resource*`, `head_image*`,
    /// `*_fts*`, `*.kvdb`) so background live sync never wakes up needlessly.
    #[must_use]
    pub fn db_fingerprint(data_dir: &Path) -> String {
        let (user_dir, db_root) = resolve_dirs(data_dir);
        let mut entries: Vec<String> = Vec::new();
        let scan_dirs = [
            db_root.join("message"),
            db_root.join("sns"),
            db_root.join("contact"),
            db_root.join("session"),
            db_root.clone(),
            user_dir.clone(),
        ];
        let mut seen = HashSet::new();
        for dir in scan_dirs {
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                let base_db_name = if let Some(b) = lower.strip_suffix("-wal") {
                    b
                } else {
                    lower.as_str()
                };
                let interesting = is_message_shard_name(base_db_name)
                    || matches!(base_db_name, "sns.db" | "contact.db" | "session.db");
                if !interesting {
                    continue;
                }
                let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !seen.insert(canonical.clone()) {
                    continue;
                }
                if let Ok(meta) = fs::metadata(&path) {
                    let mtime_ns = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or(0u128, |d| d.as_nanos());
                    entries.push(format!("{name}:{}:{mtime_ns}", meta.len()));
                }
            }
        }
        entries.sort();
        let mut hasher = Md5::new();
        for item in entries {
            hasher.update(item.as_bytes());
            hasher.update(b"\n");
        }
        hex::encode(hasher.finalize())
    }

    /// Reads an offline cached avatar image for `username` from `head_image/head_image.db`
    /// (with live `-wal` replay). Returns `Ok(None)` if not present locally.
    pub fn read_head_image(&self, username: &str) -> Result<Option<Vec<u8>>> {
        let trimmed = username.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let Some(head_db) = self.locate_db(&["head_image/head_image.db", "head_image.db"]) else {
            return Ok(None);
        };
        let conn = self.open_readonly_db(&head_db)?;
        let queries = [
            "SELECT image_buffer FROM head_image WHERE username = ?1 LIMIT 1",
            "SELECT small_head_buf FROM head_image WHERE username = ?1 LIMIT 1",
            "SELECT head_img FROM head_image WHERE username = ?1 LIMIT 1",
        ];
        for sql in queries {
            if let Ok(mut stmt) = conn.prepare(sql)
                && let Ok(mut rows) = stmt.query([trimmed])
                && let Ok(Some(row)) = rows.next()
            {
                let bytes = read_bytes_col(row, 0);
                if bytes.len() >= 12 {
                    return Ok(Some(bytes));
                }
            }
        }
        Ok(None)
    }

    fn locate_db(&self, candidates: &[&str]) -> Option<PathBuf> {
        for rel in candidates {
            let p = self.db_root.join(rel);
            if p.is_file() {
                return Some(p);
            }
            let p2 = self.user_dir.join(rel);
            if p2.is_file() {
                return Some(p2);
            }
        }
        None
    }

    fn message_shards(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let dirs = [
            self.db_root.join("message"),
            self.db_root.clone(),
            self.user_dir.join("message"),
            self.user_dir.clone(),
        ];

        for dir in dirs {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if is_message_shard_name(name) {
                    let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    if seen.insert(canonical) {
                        found.push(path);
                    }
                }
            }
        }

        found.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        found
    }

    fn resolve_plain_db(&self, src: &Path) -> Result<PathBuf> {
        let wal_src = sidecar_path(src, "-wal");
        let (wal_len, wal_mtime_ns) = match fs::metadata(&wal_src) {
            Ok(meta) if meta.len() > WAL_HEADER_SIZE as u64 => {
                let mtime_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0u128, |d| d.as_nanos());
                (meta.len(), mtime_ns)
            }
            _ => (0, 0),
        };

        let is_plain = is_plaintext_sqlite(src)?;
        if is_plain && wal_len == 0 {
            return Ok(src.to_path_buf());
        }

        {
            let guard = self
                .decrypted_paths
                .lock()
                .map_err(|_| MosuError::Other("decrypted_paths mutex poisoned".to_string()))?;
            if let Some(cached) = guard.get(src)
                && cached.is_file()
            {
                return Ok(cached.clone());
            }
        }

        fs::create_dir_all(&self.cache_dir)?;
        let meta = fs::metadata(src)?;
        let db_mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0u128, |d| d.as_nanos());
        let db_sig = format!("{}:{db_mtime_ns}", meta.len());
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("wechat");
        let dst = self.cache_dir.join(format!(
            "{stem}_active_{}_{}_{}_{}.db",
            meta.len(),
            db_mtime_ns,
            wal_len,
            wal_mtime_ns
        ));

        if !dst.is_file() {
            let part_path = sidecar_path(&dst, ".part");
            for stale in [
                part_path.clone(),
                sidecar_path(&part_path, "-wal"),
                sidecar_path(&part_path, "-shm"),
            ] {
                let _ = fs::remove_file(stale);
            }

            if is_plain {
                // Plaintext SQLite with an active -wal sidecar: COW-clone to cache and
                // checkpoint cleanly so the original WeChat directory stays untouched.
                let _ = clone_file_cow(src, &part_path)?;
                if let Ok(wal_bytes) = fs::read(&wal_src)
                    && wal_bytes.len() > WAL_HEADER_SIZE
                {
                    if replay_plain_wal(&part_path, &wal_bytes).is_err() {
                        let _ = normalize_rollback_header(&part_path);
                    }
                } else {
                    let _ = normalize_rollback_header(&part_path);
                }
            } else {
                let key_str = self.config.db_key.as_deref().ok_or_else(|| {
                    MosuError::Crypto(format!(
                        "database {} is encrypted but WeChatConfig.db_key is not set",
                        src.display()
                    ))
                })?;
                let mut key = parse_key(key_str).map_err(|e| MosuError::Crypto(e.to_string()))?;
                if key.is_raw() {
                    let raw_ok = verify_key(src, &key, &WECHAT_PC)
                        .map(|r| r.valid)
                        .unwrap_or(false);
                    if !raw_ok {
                        let pass_key = Key::passphrase(key.material());
                        if verify_key(src, &pass_key, &WECHAT_PC)
                            .map(|r| r.valid)
                            .unwrap_or(false)
                        {
                            key = pass_key;
                        }
                    }
                }

                // Read WAL snapshot BEFORE/ALONGSIDE updating the base cache so committed
                // live frames written while WeChat is running are replayed into the snapshot.
                let encrypted_wal = if wal_len > 0 {
                    fs::read(&wal_src)
                        .ok()
                        .filter(|b| b.len() > WAL_HEADER_SIZE)
                } else {
                    None
                };

                // Two-layer incremental base cache:
                // 1) If main .db (size + mtime) is unchanged, skip main DB decryption completely (0 bytes touched).
                // 2) If main .db was checkpointed, page-level MAC diff only decrypts the dirty pages.
                let base_path = self.cache_dir.join(format!("{stem}_base.db"));
                let base_meta_path = self.cache_dir.join(format!("{stem}_base.meta"));
                let base_hit = base_path.is_file()
                    && fs::read_to_string(&base_meta_path)
                        .map(|s| s.trim() == db_sig)
                        .unwrap_or(false);
                if !base_hit {
                    decrypt_file_incremental(
                        src,
                        &base_path,
                        &key,
                        &WECHAT_PC,
                        self.config.allow_mismatch,
                    )
                    .map_err(|e| MosuError::Crypto(e.to_string()))?;
                    let _ = fs::write(&base_meta_path, &db_sig);
                }

                // Zero-copy COW clone (Btrfs/XFS FICLONE, <1ms) from persistent base, then replay only WAL.
                let _ = clone_file_cow(&base_path, &part_path)?;

                let mut wal_replayed = false;
                if let Some(wal_bytes) = encrypted_wal
                    && let Ok(page1) = first_page(src, &WECHAT_PC)
                    && let Ok(Some(plain_wal)) = decrypt_wal(&wal_bytes, &page1, &key, &WECHAT_PC)
                    && replay_plain_wal(&part_path, &plain_wal).is_ok()
                {
                    wal_replayed = true;
                }
                if !wal_replayed {
                    let _ = normalize_rollback_header(&part_path);
                }
            }

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&part_path, fs::Permissions::from_mode(0o600));
            }
            if let Err(first_err) = fs::rename(&part_path, &dst) {
                if dst.exists() {
                    let _ = fs::remove_file(&dst);
                    fs::rename(&part_path, &dst)?;
                } else {
                    return Err(first_err.into());
                }
            }
            cleanup_stale_cache_files(&self.cache_dir, stem, &dst);
        }

        let mut guard = self
            .decrypted_paths
            .lock()
            .map_err(|_| MosuError::Other("decrypted_paths mutex poisoned".to_string()))?;
        guard.insert(src.to_path_buf(), dst.clone());
        Ok(dst)
    }

    fn open_readonly_db(&self, src: &Path) -> Result<Connection> {
        let plain = self.resolve_plain_db(src)?;
        let conn = Connection::open_with_flags(
            &plain,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(db_err)?;
        conn.execute_batch("PRAGMA query_only = ON;")
            .map_err(db_err)?;
        Ok(conn)
    }

    fn contacts_map(&self) -> Result<&HashMap<String, Contact>> {
        if let Some(map) = self.contacts_cache.get() {
            return Ok(map);
        }
        let loaded = self.load_contacts_map()?;
        Ok(self.contacts_cache.get_or_init(|| loaded))
    }

    fn load_contacts_map(&self) -> Result<HashMap<String, Contact>> {
        let mut map = HashMap::new();
        let Some(contact_path) = self.locate_db(&["contact/contact.db", "contact.db"]) else {
            return Ok(map);
        };
        let conn = self.open_readonly_db(&contact_path)?;

        let sql =
            "SELECT username, nick_name, remark, alias, big_head_url, small_head_url FROM contact";
        let mut stmt = match conn.prepare(sql) {
            Ok(s) => s,
            Err(_) => return Ok(map),
        };
        let mut rows = stmt.query([]).map_err(db_err)?;
        while let Some(row) = rows.next().map_err(db_err)? {
            let username = row
                .get::<_, Option<String>>(0)
                .ok()
                .flatten()
                .unwrap_or_default();
            if username.is_empty() {
                continue;
            }
            let nickname = row
                .get::<_, Option<String>>(1)
                .ok()
                .flatten()
                .unwrap_or_default();
            let remark = row
                .get::<_, Option<String>>(2)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            let alias = row
                .get::<_, Option<String>>(3)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            let big_head = row
                .get::<_, Option<String>>(4)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            let small_head = row
                .get::<_, Option<String>>(5)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            let is_group = username.ends_with("@chatroom");

            map.insert(
                username.clone(),
                Contact {
                    id: username,
                    source: SourceKind::WeChat,
                    nickname,
                    remark,
                    alias,
                    avatar: big_head.or(small_head),
                    is_group,
                },
            );
        }
        Ok(map)
    }

    /// Loads group-member display names from `chat_room.ext_buffer`.
    ///
    /// WeChat stores current group rosters as a repeated protobuf field:
    /// `field 1 { field 1 = username, field 2 = group nickname }`.  These names
    /// cover many group members who are not in the `contact` table (non-friends).
    fn group_member_names(&self) -> &HashMap<String, String> {
        if let Some(map) = self.group_member_names.get() {
            return map;
        }
        let loaded = self.load_group_member_names().unwrap_or_default();
        self.group_member_names.get_or_init(|| loaded)
    }

    fn load_group_member_names(&self) -> Result<HashMap<String, String>> {
        let mut map = HashMap::new();
        let Some(contact_path) = self.locate_db(&["contact/contact.db", "contact.db"]) else {
            return Ok(map);
        };
        let conn = self.open_readonly_db(&contact_path)?;
        let Ok(mut stmt) = conn.prepare("SELECT ext_buffer FROM chat_room") else {
            return Ok(map);
        };
        let Ok(mut rows) = stmt.query([]) else {
            return Ok(map);
        };
        while let Ok(Some(row)) = rows.next() {
            let blob = read_bytes_col(row, 0);
            if blob.is_empty() {
                continue;
            }
            for value in parse_pb(&blob).get(&1).into_iter().flatten() {
                let Some(member_bytes) = value.as_bytes() else {
                    continue;
                };
                let member = parse_pb(member_bytes);
                let username = member
                    .get(&1)
                    .and_then(|items| items.first())
                    .and_then(PbValue::as_bytes)
                    .and_then(|b| std::str::from_utf8(b).ok())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let nickname = member
                    .get(&2)
                    .and_then(|items| items.first())
                    .and_then(PbValue::as_bytes)
                    .and_then(|b| std::str::from_utf8(b).ok())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if !username.is_empty() && !nickname.is_empty() {
                    map.insert(username, nickname);
                }
            }
        }
        Ok(map)
    }

    fn media_store(&self) -> &MediaStore {
        self.media_store
            .get_or_init(|| MediaStore::scan(&self.user_dir))
    }

    fn emoticon_key(&self) -> Option<[u8; 16]> {
        let wxid = self.self_wxid()?;
        let seed = self.config.emoticon_seed.clone().or_else(|| {
            find_emoticon_seed(
                &wxid,
                self.config.img_key_hex.as_deref().unwrap_or_default(),
                &self.user_dir,
            )
        })?;
        Some(derive_emoticon_key(&seed, &wxid))
    }

    fn load_voice_data(&self, marker: &str) -> Result<Vec<u8>> {
        let Some(rest) = marker.strip_prefix("silk://") else {
            return Err(MosuError::InvalidArgument(
                "invalid WeChat SILK marker".to_string(),
            ));
        };
        let mut parts = rest.rsplitn(3, '/');
        let local_id = parts
            .next()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        let create_time = parts
            .next()
            .and_then(|v| v.parse::<i64>().ok())
            .ok_or_else(|| MosuError::InvalidArgument("missing voice create_time".to_string()))?;
        let _session_id = parts.next().unwrap_or_default();

        let media_db = self
            .locate_db(&["message/media_0.db", "media_0.db"])
            .ok_or_else(|| MosuError::NotFound("media_0.db not found".to_string()))?;
        let conn = self.open_readonly_db(&media_db)?;
        let mut stmt = conn
            .prepare(
                "SELECT voice_data FROM VoiceInfo WHERE create_time = ?1 \
                 ORDER BY CASE WHEN local_id = ?2 THEN 0 ELSE 1 END, \
                          abs(local_id - ?2), local_id DESC LIMIT 1",
            )
            .map_err(|e| MosuError::Database(e.to_string()))?;
        let mut rows = stmt
            .query(rusqlite::params![create_time, local_id])
            .map_err(|e| MosuError::Database(e.to_string()))?;
        let Some(row) = rows
            .next()
            .map_err(|e| MosuError::Database(e.to_string()))?
        else {
            return Err(MosuError::NotFound(format!(
                "voice not found for create_time={create_time}"
            )));
        };
        let bytes = read_bytes_col(row, 0);
        if bytes.is_empty() {
            return Err(MosuError::NotFound("voice_data is empty".to_string()));
        }
        Ok(bytes)
    }

    fn display_name_for(&self, contacts: &HashMap<String, Contact>, id: &str) -> String {
        if let Some(contact) = contacts.get(id) {
            let name = contact.display_name();
            if !name.trim().is_empty() && name != id {
                return name.to_string();
            }
        }
        if let Some(name) = self.group_member_names().get(id)
            && !name.trim().is_empty()
        {
            return name.clone();
        }
        id.to_string()
    }

    /// Resolves or decrypts a [`MediaRef`] into bytes and/or a local file path.
    ///
    /// Exposed as an inherent method so callers with both [`ChatDataSource`] and
    /// [`MediaResolver`] in scope can invoke `ds.resolve_media(...)` unambiguously.
    pub fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
        <Self as MediaResolver>::resolve_media(self, media)
    }

    /// Check the local sticker index without exposing file paths to the UI.
    #[must_use]
    pub fn has_cached_emoticon(&self, md5: &str, refresh: bool) -> bool {
        let store = self.media_store();
        if refresh {
            store.refresh_emoticons(&self.user_dir);
        }
        store.has_emoticon(md5)
    }

    /// Resolves a built-in WeChat `[name]` emoji tile to decrypted image bytes.
    pub fn resolve_builtin_emoticon(&self, name: &str) -> Result<ResolvedMedia> {
        let store = self.media_store();
        if let Some((bytes, ext, path)) =
            store.get_builtin_emoticon(name, self.img_aes_key.as_ref().map(|key| key.as_slice()))
        {
            return Ok(ResolvedMedia {
                kind: MediaKind::Emoticon,
                local_path: Some(path.to_string_lossy().into_owned()),
                mime_type: Some(mime_from_ext(ext).to_string()),
                bytes,
            });
        }
        Err(MosuError::NotFound(format!(
            "built-in emoticon not found or not decodable: {name}"
        )))
    }
}

impl MediaResolver for WeChatDataSource {
    fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
        // 1. Direct local path if present and exists on disk.
        if let Some(ref local) = media.local_path {
            let path = Path::new(local);
            if path.is_file() {
                let raw = fs::read(path)?;
                let (bytes, mime) = match media.kind {
                    MediaKind::Image | MediaKind::Thumbnail => {
                        if let Some((dec, ext)) =
                            decode_image(&raw, self.img_aes_key.as_ref().map(|k| k.as_slice()))
                        {
                            (dec, mime_from_ext(ext).to_string())
                        } else {
                            let ext = sniff_ext(&raw);
                            (raw, mime_from_ext(ext).to_string())
                        }
                    }
                    MediaKind::Emoticon => {
                        let plain_ext = sniff_ext(&raw);
                        if plain_ext != "bin" {
                            (raw, mime_from_ext(plain_ext).to_string())
                        } else if let Some(key) = self.emoticon_key()
                            && let Some(dec) = decrypt_emoticon(&raw, &key)
                        {
                            if let Some(png) = convert_wxgf_to_png(&dec) {
                                (png, "image/png".to_string())
                            } else {
                                let ext = sniff_ext(&dec);
                                (dec, mime_from_ext(ext).to_string())
                            }
                        } else {
                            (raw, "application/octet-stream".to_string())
                        }
                    }
                    _ => {
                        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("bin");
                        (raw, mime_from_ext(ext).to_string())
                    }
                };
                return Ok(ResolvedMedia {
                    kind: media.kind,
                    local_path: Some(local.clone()),
                    mime_type: Some(mime),
                    bytes,
                });
            }
        }

        let store = self.media_store();
        match media.kind {
            MediaKind::Image | MediaKind::Thumbnail => {
                if let Some(ref md5) = media.md5
                    && let Some((bytes, ext, path)) = store.get_image(
                        md5,
                        media.kind == MediaKind::Thumbnail,
                        self.img_aes_key.as_ref().map(|k| k.as_slice()),
                    )
                {
                    return Ok(ResolvedMedia {
                        kind: media.kind,
                        local_path: Some(path.to_string_lossy().into_owned()),
                        mime_type: Some(mime_from_ext(ext).to_string()),
                        bytes,
                    });
                }
            }
            MediaKind::Emoticon => {
                if let Some(ref md5) = media.md5
                    && store.has_emoticon(md5)
                {
                    let ekey = self.emoticon_key();
                    if let Some((bytes, ext, path)) = store.get_emoticon(md5, ekey.as_ref()) {
                        return Ok(ResolvedMedia {
                            kind: MediaKind::Emoticon,
                            local_path: Some(path.to_string_lossy().into_owned()),
                            mime_type: Some(mime_from_ext(ext).to_string()),
                            bytes,
                        });
                    }
                }
            }
            MediaKind::Video => {
                if let Some(ref id) = media.md5
                    && let Some(path) = store.get_video(id)
                {
                    let bytes = fs::read(path)?;
                    return Ok(ResolvedMedia {
                        kind: MediaKind::Video,
                        local_path: Some(path.to_string_lossy().into_owned()),
                        mime_type: Some("video/mp4".to_string()),
                        bytes,
                    });
                }
            }
            MediaKind::File => {
                if let Some(ref name) = media.local_path
                    && let crate::media::FileMatchResult::Verified(path) =
                        store.match_file(name, media.size_bytes, media.md5.as_deref(), None)
                {
                    let bytes = fs::read(&path)?;
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("bin");
                    return Ok(ResolvedMedia {
                        kind: MediaKind::File,
                        local_path: Some(path.to_string_lossy().into_owned()),
                        mime_type: Some(mime_from_ext(ext).to_string()),
                        bytes,
                    });
                }
            }
            MediaKind::Voice => {
                if let Some(marker) = media.local_path.as_deref()
                    && marker.starts_with("silk://")
                {
                    let bytes = self.load_voice_data(marker)?;
                    return Ok(ResolvedMedia {
                        kind: MediaKind::Voice,
                        local_path: None,
                        mime_type: Some("audio/silk".to_string()),
                        bytes,
                    });
                }
            }
            _ => {}
        }

        Err(MosuError::NotFound(format!(
            "media not found (kind={:?}, md5={:?}, path={:?})",
            media.kind, media.md5, media.local_path
        )))
    }
}

impl ChatDataSource for WeChatDataSource {
    fn source_kind(&self) -> SourceKind {
        SourceKind::WeChat
    }

    fn list_sessions(&self) -> Result<Vec<Session>> {
        let contacts = self.contacts_map()?;

        // 1. Aggregate per-session counts and max timestamp across all message_*.db shards.
        let mut msg_stats: HashMap<String, (u64, Option<i64>)> = HashMap::new();
        for shard_path in self.message_shards() {
            let Ok(conn) = self.open_readonly_db(&shard_path) else {
                continue;
            };
            let tables = list_table_names(&conn);
            let Ok(mut stmt) = conn.prepare("SELECT user_name FROM Name2Id") else {
                continue;
            };
            let Ok(mut rows) = stmt.query([]) else {
                continue;
            };
            while let Ok(Some(row)) = rows.next() {
                let Some(username) = row.get::<_, Option<String>>(0).ok().flatten() else {
                    continue;
                };
                if username.is_empty() {
                    continue;
                }
                let table = Self::table_for(&username);
                if !tables.contains(&table) {
                    continue;
                }
                let count_sql = format!(r#"SELECT COUNT(*), MAX(create_time) FROM "{table}""#);
                if let Ok((cnt, max_ts)) = conn.query_row(&count_sql, [], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
                }) {
                    let entry = msg_stats.entry(username).or_insert((0, None));
                    entry.0 = entry.0.saturating_add(cnt.max(0) as u64);
                    if let Some(ts) = max_ts {
                        let ts_ms = to_ts_ms(ts);
                        entry.1 = Some(entry.1.map_or(ts_ms, |prev| prev.max(ts_ms)));
                    }
                }
            }
        }

        // 2. Load metadata from session.db (SessionTable) if available.
        let mut session_meta: HashMap<String, SessionRow> = HashMap::new();
        if let Some(session_path) = self.locate_db(&["session/session.db", "session.db"])
            && let Ok(conn) = self.open_readonly_db(&session_path)
            && let Ok(mut stmt) = conn.prepare(
                "SELECT username, type, summary, last_timestamp, sort_timestamp, unread_count FROM SessionTable",
            )
            && let Ok(mut rows) = stmt.query([])
        {
            while let Ok(Some(row)) = rows.next() {
                let username = row
                    .get::<_, Option<String>>(0)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                if username.is_empty() {
                    continue;
                }
                session_meta.insert(
                    username,
                    SessionRow {
                        session_type: row.get::<_, Option<i64>>(1).ok().flatten(),
                        summary: row
                            .get::<_, Option<String>>(2)
                            .ok()
                            .flatten()
                            .filter(|s| !s.is_empty()),
                        last_timestamp: row.get::<_, Option<i64>>(3).ok().flatten(),
                        sort_timestamp: row.get::<_, Option<i64>>(4).ok().flatten(),
                        unread_count: row.get::<_, Option<i64>>(5).ok().flatten().unwrap_or(0),
                    },
                );
            }
        }

        // 3. Merge union of session IDs from message shards and session.db.
        let mut all_ids: HashSet<String> = msg_stats.keys().cloned().collect();
        all_ids.extend(session_meta.keys().cloned());

        let mut sessions = Vec::with_capacity(all_ids.len());
        for id in all_ids {
            let (message_count, shard_max_ts) = msg_stats.get(&id).copied().unwrap_or((0, None));
            let meta = session_meta.get(&id);
            let meta_ts = meta
                .and_then(|m| m.sort_timestamp.filter(|&v| v > 0).or(m.last_timestamp))
                .filter(|&v| v > 0)
                .map(to_ts_ms);
            let last_message_ts_ms = match (meta_ts, shard_max_ts) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            if is_placeholder_session(&id) {
                continue;
            }
            let kind = classify_session_kind(&id, meta.and_then(|m| m.session_type));
            let title = friendly_session_title(&id)
                .map_or_else(|| self.display_name_for(contacts, &id), str::to_string);
            let avatar = contacts.get(&id).and_then(|c| c.avatar.clone());

            sessions.push(Session {
                id,
                source: SourceKind::WeChat,
                kind,
                title,
                last_message_ts_ms,
                last_message_preview: meta
                    .and_then(|m| m.summary.as_deref())
                    .and_then(sanitize_session_preview),
                message_count,
                unread_count: meta.map_or(0, |m| m.unread_count.max(0) as u64),
                is_pinned: false,
                is_muted: false,
                avatar,
            });
        }

        sessions.sort_by(|a, b| {
            b.last_message_ts_ms
                .cmp(&a.last_message_ts_ms)
                .then_with(|| a.id.cmp(&b.id))
        });

        Ok(sessions)
    }

    fn list_contacts(&self) -> Result<Vec<Contact>> {
        let mut list: Vec<Contact> = self.contacts_map()?.values().cloned().collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(list)
    }

    fn query_messages(&self, query: &MessageQuery) -> Result<Vec<Message>> {
        if let Some(src) = query.source
            && src != SourceKind::WeChat
        {
            return Ok(Vec::new());
        }

        let contacts = self.contacts_map()?;
        let self_wxid = self.self_wxid();
        let shards = self.message_shards();
        if shards.is_empty() {
            return Ok(Vec::new());
        }

        let target_sessions: Vec<String> = if let Some(ref sid) = query.session_id {
            vec![sid.clone()]
        } else {
            self.list_sessions()?.into_iter().map(|s| s.id).collect()
        };

        let kind_filter: Option<HashSet<MessageKind>> = if query.kinds.is_empty() {
            None
        } else {
            Some(query.kinds.iter().copied().collect())
        };

        let mut seen_keys: HashSet<(String, i64, i64, [u8; 16])> = HashSet::new();
        let mut collected: Vec<(i64, i64, Message)> = Vec::new();

        for shard_path in &shards {
            let Ok(conn) = self.open_readonly_db(shard_path) else {
                continue;
            };
            let tables = list_table_names(&conn);
            let name_map = load_name2id(&conn);
            let self_rowid = self_wxid.as_deref().and_then(|me| {
                name_map
                    .iter()
                    .find_map(|(&rid, uname)| (uname == me).then_some(rid))
            });

            for session_id in &target_sessions {
                let table = Self::table_for(session_id);
                if !tables.contains(&table) {
                    continue;
                }

                let mut where_clauses = Vec::new();
                let mut bind_params: Vec<i64> = Vec::new();
                if let Some(start_ms) = query.start_ts_ms {
                    where_clauses.push("create_time >= ?");
                    bind_params.push(start_ms.div_euclid(1000));
                }
                if let Some(end_ms) = query.end_ts_ms {
                    where_clauses.push("create_time <= ?");
                    bind_params.push(end_ms.div_euclid(1000) + 1);
                }

                let mut sql = format!(
                    r#"SELECT local_id, server_id, local_type, sort_seq, real_sender_id, create_time, message_content, packed_info_data FROM "{table}""#
                );
                if !where_clauses.is_empty() {
                    sql.push_str(" WHERE ");
                    sql.push_str(&where_clauses.join(" AND "));
                }
                sql.push_str(" ORDER BY create_time ASC, sort_seq ASC");

                let Ok(mut stmt) = conn.prepare(&sql) else {
                    continue;
                };
                let params = rusqlite::params_from_iter(bind_params.iter());
                let Ok(mut rows) = stmt.query(params) else {
                    continue;
                };

                while let Ok(Some(row)) = rows.next() {
                    let local_id = row.get::<_, i64>(0).unwrap_or(0);
                    let server_id = row.get::<_, i64>(1).unwrap_or(0);
                    let local_type = row.get::<_, i64>(2).unwrap_or(0);
                    let sort_seq = row.get::<_, i64>(3).unwrap_or(0);
                    let real_sender_id = row.get::<_, i64>(4).unwrap_or(0);
                    let create_time = row.get::<_, i64>(5).unwrap_or(0);
                    let content_bytes = read_bytes_col(row, 6);
                    let packed_bytes = read_bytes_col(row, 7);

                    let timestamp_ms = to_ts_ms(create_time);
                    if let Some(start_ms) = query.start_ts_ms
                        && timestamp_ms < start_ms
                    {
                        continue;
                    }
                    if let Some(end_ms) = query.end_ts_ms
                        && timestamp_ms > end_ms
                    {
                        continue;
                    }

                    // Cross-shard deduplication key matching Python Dataset._dedup_key.
                    let prefix_len = content_bytes.len().min(256);
                    let mut hasher = Md5::new();
                    hasher.update(&content_bytes[..prefix_len]);
                    let mut digest = [0u8; 16];
                    digest.copy_from_slice(&hasher.finalize());
                    let dedup_key = (session_id.clone(), create_time, local_type, digest);
                    if !seen_keys.insert(dedup_key) {
                        continue;
                    }

                    let packed_opt = (!packed_bytes.is_empty()).then_some(packed_bytes.as_slice());
                    let mut parsed = parse_message_detail(local_type, &content_bytes, packed_opt);

                    // Voice payloads live in `media_0.db.VoiceInfo`, not in the normal
                    // media tree. Preserve the lookup coordinates so extraction remains
                    // lazy and the index stores no raw audio bytes.
                    if parsed.kind == MessageKind::Voice
                        && let Some(media) = parsed.media.as_mut()
                    {
                        media.local_path =
                            Some(format!("silk://{session_id}/{create_time}/{local_id}"));
                    }

                    if let Some(ref allowed) = kind_filter
                        && !allowed.contains(&parsed.kind)
                    {
                        continue;
                    }

                    let mapped_sender = name_map.get(&real_sender_id).cloned().unwrap_or_default();
                    let prefix_sender = parsed
                        .sender_prefix
                        .clone()
                        .filter(|p| !p.trim().is_empty() && p != session_id);
                    // In WeChat 4.x group chats the row-level Name2Id mapping is often
                    // incomplete across message shards, while the raw payload prefix is
                    // authoritative. Prefer it for group user messages.
                    let mut sender_id = if session_id.ends_with("@chatroom")
                        && parsed.kind != MessageKind::System
                    {
                        prefix_sender.unwrap_or(mapped_sender)
                    } else {
                        mapped_sender
                    };
                    if sender_id.is_empty() {
                        sender_id = if real_sender_id != 0 {
                            real_sender_id.to_string()
                        } else {
                            session_id.clone()
                        };
                    }

                    let is_self = self_rowid.is_some_and(|sid| sid == real_sender_id)
                        || self_wxid
                            .as_deref()
                            .is_some_and(|me| me == sender_id.as_str());
                    let resolved_name = self.display_name_for(contacts, &sender_id);
                    let sender_name = if resolved_name == sender_id {
                        if parsed.kind == MessageKind::System {
                            "系统消息".to_string()
                        } else if session_id.ends_with("@chatroom") {
                            "群成员".to_string()
                        } else {
                            resolved_name
                        }
                    } else {
                        resolved_name
                    };
                    let msg_id = if server_id != 0 {
                        server_id.to_string()
                    } else {
                        format!("{session_id}:{local_id}")
                    };

                    collected.push((
                        timestamp_ms,
                        sort_seq,
                        Message {
                            id: msg_id,
                            session_id: session_id.clone(),
                            source: SourceKind::WeChat,
                            kind: parsed.kind,
                            timestamp_ms,
                            is_self,
                            sender_id,
                            sender_name,
                            content: parsed.text,
                            media: parsed.media,
                            raw_type: (local_type as u64 & 0xFFFF_FFFF) as i32,
                        },
                    ));
                }
            }
        }

        collected.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.id.cmp(&b.2.id))
        });

        Ok(collected
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .map(|(_, _, m)| m)
            .collect())
    }

    fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
        <Self as MediaResolver>::resolve_media(self, media)
    }

    fn account(&self) -> Result<Option<Account>> {
        let Some(wxid) = self.self_wxid() else {
            return Ok(None);
        };
        let contacts = self.contacts_map()?;
        let contact = contacts.get(&wxid);
        let display_name = contact
            .map(|c| c.display_name().to_string())
            .unwrap_or_else(|| wxid.clone());
        Ok(Some(Account {
            id: wxid,
            source: SourceKind::WeChat,
            display_name,
            alias: contact.and_then(|c| c.alias.clone()),
            avatar: contact.and_then(|c| c.avatar.clone()),
            data_dir: Some(self.user_dir.to_string_lossy().into_owned()),
        }))
    }

    fn list_moments(&self, limit: usize, offset: usize) -> Result<Vec<Moment>> {
        WeChatDataSource::list_moments(self, limit, offset)
    }
}

#[derive(Debug, Default)]
struct SessionRow {
    session_type: Option<i64>,
    summary: Option<String>,
    last_timestamp: Option<i64>,
    sort_timestamp: Option<i64>,
    unread_count: i64,
}

#[derive(Debug, Default)]
struct SnsInteractions {
    likes: Vec<String>,
    comments: Vec<MomentComment>,
}

fn resolve_dirs(data_dir: &Path) -> (PathBuf, PathBuf) {
    if data_dir.file_name().and_then(|n| n.to_str()) == Some("db_storage") {
        let user_dir = data_dir.parent().unwrap_or(data_dir).to_path_buf();
        return (user_dir, data_dir.to_path_buf());
    }
    let db_storage = data_dir.join("db_storage");
    if db_storage.is_dir() {
        (data_dir.to_path_buf(), db_storage)
    } else {
        (data_dir.to_path_buf(), data_dir.to_path_buf())
    }
}

fn is_message_shard_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("message_") else {
        return false;
    };
    let Some(num) = rest.strip_suffix(".db") else {
        return false;
    };
    !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit())
}

fn is_plaintext_sqlite(path: &Path) -> Result<bool> {
    let mut f = File::open(path)?;
    let mut header = [0u8; 16];
    let n = f.read(&mut header)?;
    Ok(n == 16 && &header == SQLITE_MAGIC)
}

fn list_table_names(conn: &Connection) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(mut stmt) = conn.prepare("SELECT name FROM sqlite_master WHERE type='table'")
        && let Ok(mut rows) = stmt.query([])
    {
        while let Ok(Some(row)) = rows.next() {
            if let Ok(name) = row.get::<_, String>(0) {
                set.insert(name);
            }
        }
    }
    set
}

fn load_name2id(conn: &Connection) -> HashMap<i64, String> {
    let mut map = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT rowid, user_name FROM Name2Id")
        && let Ok(mut rows) = stmt.query([])
    {
        while let Ok(Some(row)) = rows.next() {
            if let (Ok(rid), Ok(Some(uname))) =
                (row.get::<_, i64>(0), row.get::<_, Option<String>>(1))
                && !uname.is_empty()
            {
                map.insert(rid, uname);
            }
        }
    }
    map
}

fn read_bytes_col(row: &rusqlite::Row<'_>, idx: usize) -> Vec<u8> {
    match row.get_ref(idx) {
        Ok(ValueRef::Blob(b)) => b.to_vec(),
        Ok(ValueRef::Text(t)) => t.to_vec(),
        _ => Vec::new(),
    }
}

fn read_string_or_int(row: &rusqlite::Row<'_>, idx: usize) -> Option<String> {
    match row.get_ref(idx) {
        Ok(ValueRef::Text(t)) => Some(String::from_utf8_lossy(t).into_owned()),
        Ok(ValueRef::Integer(i)) => Some(i.to_string()),
        _ => None,
    }
}

fn is_placeholder_session(username: &str) -> bool {
    matches!(
        username,
        "brandsessionholder"
            | "brandservicesessionholder"
            | "notifymessage"
            | "fmessage"
            | "weixin"
            | "newsapp"
            | "floatbottle"
            | "weixinsettingsession"
            | "weixinguanhaozhushou"
    )
}

fn friendly_session_title(username: &str) -> Option<&'static str> {
    match username {
        "filehelper" => Some("文件传输助手"),
        "notifymessage" => Some("服务通知"),
        "fmessage" => Some("朋友推荐"),
        _ => None,
    }
}

/// Removes sender prefixes and raw XML from session previews.
fn sanitize_session_preview(summary: &str) -> Option<String> {
    let (_, body) = split_sender_prefix(summary);
    let raw = body.trim();
    if raw.is_empty() {
        return None;
    }
    let text = if raw.contains('<') {
        readable_from_xml(raw)
    } else {
        raw.to_string()
    };
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.chars().take(160).collect())
    }
}

fn classify_session_kind(username: &str, session_type: Option<i64>) -> SessionKind {
    if username.ends_with("@chatroom") {
        return SessionKind::Group;
    }
    if username.starts_with("gh_") || username.starts_with("wxid_gh") {
        return SessionKind::Official;
    }
    if matches!(
        username,
        "weixin" | "fmessage" | "newsapp" | "filehelper" | "floatbottle"
    ) {
        return SessionKind::System;
    }
    match session_type {
        Some(2) => SessionKind::Group,
        Some(3) => SessionKind::Official,
        _ => SessionKind::Direct,
    }
}

fn to_ts_ms(ts: i64) -> i64 {
    if ts > 0 && ts < 10_000_000_000 {
        ts.saturating_mul(1000)
    } else {
        ts
    }
}

fn db_err(err: rusqlite::Error) -> MosuError {
    MosuError::Database(err.to_string())
}

fn iter_xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel_start) = xml[cursor..].find(&open) {
        let abs_start = cursor + rel_start;
        let after_name = abs_start + open.len();
        let next_byte = xml.as_bytes().get(after_name).copied();
        if !matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
            cursor = after_name;
            continue;
        }
        let Some(rel_end) = xml[after_name..].find(&close) else {
            break;
        };
        let abs_end = after_name + rel_end + close.len();
        blocks.push(&xml[abs_start..abs_end]);
        cursor = abs_end;
    }
    blocks
}

fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn normalize_rollback_header(path: &Path) -> Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    file.seek(SeekFrom::Start(18))?;
    let mut versions = [0u8; 2];
    file.read_exact(&mut versions)?;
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&wal_path, fs::Permissions::from_mode(0o600));
    }

    let conn =
        Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(db_err)?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(db_err)?;
    let _mode: String = conn
        .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
        .map_err(db_err)?;
    drop(conn);

    for sidecar in [wal_path, sidecar_path(db_path, "-shm")] {
        let _ = fs::remove_file(sidecar);
    }
    Ok(())
}

fn cleanup_stale_cache_files(cache_dir: &Path, stem: &str, keep: &Path) {
    let active_prefix = format!("{stem}_active_");
    let legacy_prefix = format!("{stem}_plain_");
    let Ok(rd) = fs::read_dir(cache_dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p == keep {
            continue;
        }
        if let Some(name) = p.file_name().and_then(|n| n.to_str())
            && (name.starts_with(&active_prefix) || name.starts_with(&legacy_prefix))
            && (name.ends_with(".db") || name.ends_with(".db-wal") || name.ends_with(".db-shm"))
        {
            let _ = fs::remove_file(p);
        }
    }
}

fn unescape_xml_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    raw.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn parse_sns_xml(
    tid: &str,
    row_user: &str,
    content_bytes: &[u8],
    contacts: &HashMap<String, Contact>,
) -> Option<Moment> {
    let decompressed = decompress(content_bytes)?;
    let raw = String::from_utf8_lossy(&decompressed);
    let xml = raw.find('<').map(|i| &raw[i..])?.trim();
    if xml.is_empty() {
        return None;
    }

    // Isolate the `<TimelineObject>` subtree when wrapped inside WeChat 4.x `<SnsDataItem>`
    // so tags inside `<comment_user_list>` never shadow feed-level metadata.
    let timeline_xml = iter_xml_blocks(xml, "TimelineObject")
        .into_iter()
        .next()
        .unwrap_or(xml);

    let id = xml_tag_text(timeline_xml, "id")
        .filter(|s| !s.is_empty())
        .or_else(|| xml_tag_text(xml, "tid").filter(|s| !s.is_empty()))
        .unwrap_or_else(|| tid.to_string());
    let author_id = xml_tag_text(timeline_xml, "username")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| row_user.to_string());
    let contact = contacts.get(&author_id);
    let author_name = contact
        .map(|c| c.display_name().to_string())
        .unwrap_or_else(|| author_id.clone());
    let author_avatar = contact.and_then(|c| c.avatar.clone());
    let create_time = xml_tag_text(timeline_xml, "createTime")
        .or_else(|| xml_tag_text(xml, "create_time"))
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let content = xml_tag_text(timeline_xml, "contentDesc")
        .map(|s| unescape_xml_entities(&s))
        .unwrap_or_default();

    // Location tag: `<location city="上海" poiName="外滩" poiAddress="..." />`
    let location = {
        let city = xml_attr(timeline_xml, "location", "city")
            .map(|s| unescape_xml_entities(s.trim()))
            .filter(|s| !s.is_empty());
        let poi = xml_attr(timeline_xml, "location", "poiName")
            .or_else(|| xml_attr(timeline_xml, "location", "poiAddressName"))
            .map(|s| unescape_xml_entities(s.trim()))
            .filter(|s| !s.is_empty());
        match (city, poi) {
            (Some(c), Some(p)) if p.contains(&c) => Some(p),
            (Some(c), Some(p)) => Some(format!("{c} · {p}")),
            (None, Some(p)) => Some(p),
            (Some(c), None) => Some(c),
            (None, None) => None,
        }
    };

    // ContentObject: shared article / music / web link / Finder (视频号) cards
    let content_obj_xml = iter_xml_blocks(timeline_xml, "ContentObject")
        .into_iter()
        .next();
    let content_style = content_obj_xml.and_then(|co| {
        xml_tag_text(co, "contentStyle")
            .or_else(|| xml_tag_text(co, "type"))
            .and_then(|s| s.trim().parse::<i32>().ok())
    });
    let mut link_title = content_obj_xml
        .and_then(|co| xml_tag_text(co, "title"))
        .map(|s| unescape_xml_entities(s.trim()))
        .filter(|s| !s.is_empty());
    let mut link_url = content_obj_xml
        .and_then(|co| xml_tag_text(co, "contentUrl"))
        .map(|s| unescape_xml_entities(s.trim()))
        .filter(|s| !s.is_empty());
    let mut link_thumb: Option<String> = None;

    if let Some(co) = content_obj_xml
        && let Some(finder) = iter_xml_blocks(co, "finderFeed").into_iter().next()
    {
        if link_title.is_none() {
            let f_nick = xml_tag_text(finder, "nickname")
                .map(|s| unescape_xml_entities(s.trim()))
                .filter(|s| !s.is_empty());
            let f_desc = xml_tag_text(finder, "desc")
                .map(|s| unescape_xml_entities(s.trim()))
                .filter(|s| !s.is_empty());
            link_title = match (f_nick, f_desc) {
                (Some(n), Some(d)) => Some(format!("视频号 · {n}：{d}")),
                (Some(n), None) => Some(format!("视频号 · {n}")),
                (None, Some(d)) => Some(format!("视频号：{d}")),
                (None, None) => None,
            };
        }
        if link_thumb.is_none() {
            link_thumb = xml_tag_text(finder, "coverUrl")
                .or_else(|| xml_tag_text(finder, "thumbUrl"))
                .map(|s| unescape_xml_entities(s.trim()))
                .filter(|s| !s.is_empty());
        }
    }

    // Parse media entries (supports both classic `<media>` and `<finderFeed><mediaList><media>`)
    let mut media = Vec::new();
    for mblock in iter_xml_blocks(timeline_xml, "media") {
        let mtype = xml_tag_text(mblock, "type")
            .or_else(|| xml_tag_text(mblock, "mediaType"))
            .unwrap_or_default();
        let kind = match mtype.trim() {
            "6" | "4" => MediaKind::Video,
            _ => MediaKind::Image,
        };
        let md5 = xml_attr(mblock, "url", "md5")
            .or_else(|| xml_attr(mblock, "url", "videomd5"))
            .or_else(|| xml_tag_text(mblock, "md5"))
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let url = xml_tag_text(mblock, "url")
            .map(|s| unescape_xml_entities(s.trim()))
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
        let thumb_url = xml_tag_text(mblock, "thumb")
            .or_else(|| xml_tag_text(mblock, "thumbUrl"))
            .or_else(|| xml_tag_text(mblock, "coverUrl"))
            .map(|s| unescape_xml_entities(s.trim()))
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
        let enc_idx = xml_attr(mblock, "url", "enc_idx").filter(|s| !s.is_empty());
        // The video payload and its cover have separate playback metadata.
        let enc_key = if xml_tag_text(mblock, "enc").is_some_and(|v| v.trim() == "1") {
            xml_attr(mblock, "enc", "key")
        } else {
            xml_attr(mblock, "url", "key")
        }
        .filter(|s| !s.is_empty() && s != "0");
        let token = xml_attr(mblock, "url", "token").filter(|s| !s.is_empty());
        let size_bytes =
            xml_attr(mblock, "size", "totalSize").and_then(|s| s.trim().parse::<u64>().ok());
        let width = xml_attr(mblock, "size", "width")
            .or_else(|| xml_tag_text(mblock, "width"))
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|v| v.round().max(0.0) as u32)
            .filter(|&v| v > 0);
        let height = xml_attr(mblock, "size", "height")
            .or_else(|| xml_tag_text(mblock, "height"))
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|v| v.round().max(0.0) as u32)
            .filter(|&v| v > 0);
        let duration_secs = xml_tag_text(mblock, "videoDuration")
            .or_else(|| xml_tag_text(mblock, "videoPlayDuration"))
            .or_else(|| xml_tag_text(mblock, "duration"))
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|v| v.round().max(0.0) as u32)
            .filter(|&v| v > 0);

        if link_thumb.is_none() && link_url.is_some() {
            link_thumb = thumb_url.clone().or_else(|| url.clone());
        }

        // For link cards (contentStyle == 3/4/5/etc.) the single `<media>` is usually the
        // card thumbnail; still keep it in `media` unless it has no usable url/md5.
        if url.is_none() && thumb_url.is_none() && md5.is_none() {
            continue;
        }
        let mut mref = MediaRef::new(kind);
        mref.sns_media_id = xml_tag_text(mblock, "id")
            .map(|v| v.trim().to_owned())
            .filter(|v| {
                !v.is_empty() && v != "0" && v.len() <= 32 && v.bytes().all(|c| c.is_ascii_digit())
            });
        mref.md5 = md5;
        mref.size_bytes = size_bytes;
        mref.url = url;
        mref.thumb_url = thumb_url;
        if let Some(tag) = ["thumb", "thumbUrl", "coverUrl"].into_iter().find(|t| {
            xml_tag_text(mblock, t)
                .is_some_and(|v| Some(unescape_xml_entities(v.trim())) == mref.thumb_url)
        }) {
            mref.thumb_token = xml_attr(mblock, tag, "token").filter(|v| !v.is_empty());
            mref.thumb_enc_idx = xml_attr(mblock, tag, "enc_idx").filter(|v| !v.is_empty());
            mref.thumb_enc_key = xml_attr(mblock, tag, "key").filter(|v| !v.is_empty() && v != "0");
        }
        mref.enc_key = enc_key;
        mref.enc_idx = enc_idx;
        mref.token = token;
        mref.width = width;
        mref.height = height;
        mref.duration_secs = duration_secs;
        media.push(mref);
    }
    // Single-video Finder shares may have no <media><id>. The Finder object
    // is stable across signed URL rotations; never apply it to a multi-item post.
    if media.len() == 1
        && media[0].kind == MediaKind::Video
        && media[0].sns_media_id.is_none()
        && let [feed] = iter_xml_blocks(timeline_xml, "finderFeed").as_slice()
        && let Some(id) = xml_tag_text(feed, "objectId")
        && !id.is_empty()
        && id != "0"
        && id.len() <= 32
        && id.bytes().all(|b| b.is_ascii_digit())
    {
        media[0].sns_media_id = Some(format!("finder:{id}"));
    }

    // Likes: WeChat 4.x `<like_user_list><user_comment>` + legacy `<like>`
    let mut likes = Vec::new();
    let mut push_like = |u: String, nick: Option<String>| {
        let display = contacts
            .get(&u)
            .map(|c| c.display_name().to_string())
            .or_else(|| nick.filter(|s| !s.is_empty()))
            .unwrap_or(u);
        if !display.is_empty() && !likes.contains(&display) {
            likes.push(display);
        }
    };
    for list_block in iter_xml_blocks(xml, "like_user_list") {
        for uc in iter_xml_blocks(list_block, "user_comment") {
            if xml_tag_text(uc, "b_deleted").as_deref() == Some("1") {
                continue;
            }
            if let Some(u) = xml_tag_text(uc, "username").filter(|s| !s.is_empty()) {
                let nick = xml_tag_text(uc, "nickname").map(|s| unescape_xml_entities(s.trim()));
                push_like(u, nick);
            }
        }
    }
    for lblock in iter_xml_blocks(xml, "like") {
        if let Some(u) = xml_tag_text(lblock, "username").filter(|s| !s.is_empty()) {
            let nick = xml_tag_text(lblock, "nickname").map(|s| unescape_xml_entities(s.trim()));
            push_like(u, nick);
        }
    }

    // Comments: WeChat 4.x `<comment_user_list><user_comment>` (with reply chain!) + legacy `<comment>`
    let mut comments = Vec::new();
    let mut comment_authors: HashMap<String, String> = HashMap::new();
    for list_block in iter_xml_blocks(xml, "comment_user_list") {
        let mut parsed_raw = Vec::new();
        for uc in iter_xml_blocks(list_block, "user_comment") {
            if xml_tag_text(uc, "b_deleted").as_deref() == Some("1") {
                continue;
            }
            let c_text = xml_tag_text(uc, "content")
                .map(|s| unescape_xml_entities(s.trim()))
                .unwrap_or_default();
            if c_text.is_empty() {
                continue;
            }
            let c_id = xml_tag_text(uc, "comment_64id")
                .or_else(|| xml_tag_text(uc, "comment_id"))
                .filter(|s| !s.is_empty() && s != "0");
            let c_user = xml_tag_text(uc, "username").unwrap_or_default();
            let c_nick = xml_tag_text(uc, "nickname")
                .map(|s| unescape_xml_entities(s.trim()))
                .filter(|s| !s.is_empty());
            let c_name = contacts
                .get(&c_user)
                .map(|c| c.display_name().to_string())
                .or(c_nick)
                .or_else(|| (!c_user.is_empty()).then(|| c_user.clone()));
            let ref_id = xml_tag_text(uc, "ref_comment_64id")
                .or_else(|| xml_tag_text(uc, "ref_comment_id"))
                .filter(|s| !s.is_empty() && s != "0");
            let c_ts = xml_tag_text(uc, "create_time")
                .and_then(|s| s.trim().parse::<i64>().ok())
                .filter(|&v| v > 0)
                .map(to_ts_ms);
            if let (Some(cid), Some(name)) = (&c_id, &c_name) {
                comment_authors.insert(cid.clone(), name.clone());
            }
            parsed_raw.push((c_id, c_user, c_name, ref_id, c_text, c_ts));
        }
        for (c_id, c_user, c_name, ref_id, c_text, c_ts) in parsed_raw {
            let reply_to_name = ref_id
                .as_ref()
                .and_then(|rid| comment_authors.get(rid).cloned());
            comments.push(MomentComment {
                comment_id: c_id,
                author_id: c_user,
                author_name: c_name,
                reply_to_id: ref_id,
                reply_to_name,
                content: c_text,
                timestamp_ms: c_ts,
            });
        }
    }
    for cblock in iter_xml_blocks(xml, "comment") {
        let c_user = xml_tag_text(cblock, "username").unwrap_or_default();
        let c_text = xml_tag_text(cblock, "content")
            .map(|s| unescape_xml_entities(s.trim()))
            .unwrap_or_default();
        if !c_text.is_empty() {
            let c_name = contacts
                .get(&c_user)
                .map(|c| c.display_name().to_string())
                .or_else(|| (!c_user.is_empty()).then(|| c_user.clone()));
            let dup = comments
                .iter()
                .any(|c| c.author_id == c_user && c.content == c_text);
            if !dup {
                comments.push(MomentComment {
                    author_id: c_user,
                    author_name: c_name,
                    content: c_text,
                    ..MomentComment::default()
                });
            }
        }
    }

    // Drop duplicate `link_url` when it's identical to a media URL on pure photo/video posts
    if matches!(content_style, Some(1) | Some(2) | Some(15)) && link_title.is_none() {
        link_url = None;
    }

    Some(Moment {
        id,
        source: SourceKind::WeChat,
        author_id,
        author_name,
        author_avatar,
        timestamp_ms: to_ts_ms(create_time),
        content,
        location,
        link_title,
        link_url,
        link_thumb,
        content_style,
        media,
        likes,
        comments,
    })
}

fn load_sns_interactions(
    conn: &Connection,
    contacts: &HashMap<String, Contact>,
) -> HashMap<String, SnsInteractions> {
    let mut map: HashMap<String, SnsInteractions> = HashMap::new();
    let rich_sql = "SELECT feed_id, from_username, from_nickname, to_username, to_nickname, content, create_time, comment_id FROM SnsMessage_tmp3 WHERE COALESCE(del_status, 0) = 0";
    if let Ok(mut stmt) = conn.prepare(rich_sql)
        && let Ok(mut rows) = stmt.query([])
    {
        while let Ok(Some(row)) = rows.next() {
            let Some(feed_id) = read_string_or_int(row, 0) else {
                continue;
            };
            let from_user = row
                .get::<_, Option<String>>(1)
                .ok()
                .flatten()
                .unwrap_or_default();
            let from_nick = row
                .get::<_, Option<String>>(2)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            let to_user = row
                .get::<_, Option<String>>(3)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            let to_nick = row
                .get::<_, Option<String>>(4)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            let content = row
                .get::<_, Option<String>>(5)
                .ok()
                .flatten()
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let create_time = row.get::<_, Option<i64>>(6).ok().flatten();
            let comment_id = read_string_or_int(row, 7).filter(|s| !s.is_empty() && s != "0");

            let author_name = contacts
                .get(&from_user)
                .map(|c| c.display_name().to_string())
                .or(from_nick);
            let entry = map.entry(feed_id).or_default();
            if content.is_empty() {
                let display = author_name.unwrap_or(from_user);
                if !display.is_empty() && !entry.likes.contains(&display) {
                    entry.likes.push(display);
                }
            } else {
                let reply_to_name = to_user
                    .as_deref()
                    .and_then(|u| contacts.get(u).map(|c| c.display_name().to_string()))
                    .or(to_nick);
                entry.comments.push(MomentComment {
                    comment_id,
                    author_id: from_user,
                    author_name,
                    reply_to_id: to_user,
                    reply_to_name,
                    content,
                    timestamp_ms: create_time.map(to_ts_ms),
                });
            }
        }
        return map;
    }

    // Legacy fallback schema without to_username / comment_id columns
    let Ok(mut stmt) = conn.prepare(
        "SELECT feed_id, from_username, from_nickname, content, create_time FROM SnsMessage_tmp3",
    ) else {
        return map;
    };
    let Ok(mut rows) = stmt.query([]) else {
        return map;
    };
    while let Ok(Some(row)) = rows.next() {
        let Some(feed_id) = read_string_or_int(row, 0) else {
            continue;
        };
        let from_user = row
            .get::<_, Option<String>>(1)
            .ok()
            .flatten()
            .unwrap_or_default();
        let from_nick = row
            .get::<_, Option<String>>(2)
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
        let content = row
            .get::<_, Option<String>>(3)
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let create_time = row.get::<_, Option<i64>>(4).ok().flatten();

        let author_name = contacts
            .get(&from_user)
            .map(|c| c.display_name().to_string())
            .or(from_nick);
        let entry = map.entry(feed_id).or_default();
        if content.is_empty() {
            let display = author_name.unwrap_or(from_user);
            if !display.is_empty() && !entry.likes.contains(&display) {
                entry.likes.push(display);
            }
        } else {
            entry.comments.push(MomentComment {
                author_id: from_user,
                author_name,
                content,
                timestamp_ms: create_time.map(to_ts_ms),
                ..MomentComment::default()
            });
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::media::DEFAULT_XOR_KEY;
    use crate::msgparse::{T_APPMSG, T_IMAGE, T_TEXT};

    #[test]
    fn moment_media_keeps_string_ids_and_distinguishes_video_metadata() {
        let xml=br#"<TimelineObject><id>42</id><createTime>1700000000</createTime><mediaList>
        <media><id>19999999999999999999</id><type>6</type><url key="22">https://example.org/v</url><enc key="33">1</enc></media>
        <media><id>123</id><type>2</type><url key="44">https://example.org/i</url><enc key="55">0</enc></media>
        </mediaList></TimelineObject>"#;
        let m = parse_sns_xml("42", "test", xml, &HashMap::new()).unwrap();
        assert_eq!(
            m.media[0].sns_media_id.as_deref(),
            Some("19999999999999999999")
        );
        assert_eq!(m.media[0].enc_key.as_deref(), Some("33"));
        assert_eq!(m.media[1].enc_key.as_deref(), Some("44"));
    }

    #[test]
    fn finder_identity_is_independent_of_signed_url() {
        let xml=br#"<TimelineObject><id>3</id><createTime>1700000000</createTime><finderFeed><objectId>12345</objectId><mediaList><media><mediaType>4</mediaType><url>https://example.org/video?idx=6</url><thumb token="poster">https://example.org/poster</thumb></media></mediaList></finderFeed></TimelineObject>"#;
        let m = parse_sns_xml("3", "test", xml, &HashMap::new()).unwrap();
        assert_eq!(m.media[0].sns_media_id.as_deref(), Some("finder:12345"));
        assert_eq!(m.media[0].token, None);
        assert_eq!(m.media[0].thumb_token.as_deref(), Some("poster"));
    }

    fn create_mock_wechat_dir() -> TempDir {
        let dir = TempDir::new().expect("tempdir");
        let db_storage = dir.path().join("db_storage");
        fs::create_dir_all(db_storage.join("contact")).unwrap();
        fs::create_dir_all(db_storage.join("session")).unwrap();
        fs::create_dir_all(db_storage.join("message")).unwrap();
        fs::create_dir_all(db_storage.join("sns")).unwrap();

        // 1. contact.db
        {
            let conn = Connection::open(db_storage.join("contact/contact.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE contact (
                    username TEXT PRIMARY KEY,
                    nick_name TEXT,
                    remark TEXT,
                    alias TEXT,
                    big_head_url TEXT,
                    small_head_url TEXT
                );
                INSERT INTO contact VALUES
                    ('wxid_me', 'Me', '', 'my_alias', '', ''),
                    ('wxid_alice', 'Alice', 'Alice (Work)', 'alice_id', 'https://img/a.jpg', ''),
                    ('wxid_bob', 'Bob', '', '', '', ''),
                    ('123456@chatroom', 'Rust Group', '', '', '', '');",
            )
            .unwrap();
        }

        // 2. session.db
        {
            let conn = Connection::open(db_storage.join("session/session.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE SessionTable (
                    username TEXT PRIMARY KEY,
                    type INTEGER,
                    summary TEXT,
                    last_timestamp INTEGER,
                    sort_timestamp INTEGER,
                    unread_count INTEGER
                );
                INSERT INTO SessionTable VALUES
                    ('wxid_alice', 1, 'See you tomorrow', 1734160200, 1734160200, 2),
                    ('123456@chatroom', 2, 'Bob: cargo test passed', 1734160300, 1734160300, 0);",
            )
            .unwrap();
        }

        // 3. message_0.db & message_1.db (with overlapping duplicate to test dedup)
        let alice_tbl = WeChatDataSource::table_for("wxid_alice");
        let group_tbl = WeChatDataSource::table_for("123456@chatroom");

        {
            let conn = Connection::open(db_storage.join("message/message_0.db")).unwrap();
            conn.execute_batch(&format!(
                r#"CREATE TABLE Name2Id (user_name TEXT);
                INSERT INTO Name2Id (rowid, user_name) VALUES
                    (1, 'wxid_me'),
                    (2, 'wxid_alice'),
                    (3, 'wxid_bob'),
                    (4, '123456@chatroom');
                CREATE TABLE "{alice_tbl}" (
                    local_id INTEGER,
                    server_id INTEGER,
                    local_type INTEGER,
                    sort_seq INTEGER,
                    real_sender_id INTEGER,
                    create_time INTEGER,
                    message_content BLOB,
                    packed_info_data BLOB
                );
                CREATE TABLE "{group_tbl}" (
                    local_id INTEGER,
                    server_id INTEGER,
                    local_type INTEGER,
                    sort_seq INTEGER,
                    real_sender_id INTEGER,
                    create_time INTEGER,
                    message_content BLOB,
                    packed_info_data BLOB
                );"#
            ))
            .unwrap();

            // Direct text message from self
            conn.execute(
                &format!(r#"INSERT INTO "{alice_tbl}" VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"#),
                rusqlite::params![
                    1i64,
                    1001i64,
                    i64::from(T_TEXT),
                    10i64,
                    1i64,
                    1734160100i64,
                    "Hi Alice!".as_bytes(),
                    Vec::<u8>::new()
                ],
            )
            .unwrap();

            // Zstd-compressed image XML from Alice
            let img_xml =
                r#"<msg><img md5="0123456789abcdef0123456789abcdef" length="512" /></msg>"#;
            let img_zstd = zstd::bulk::compress(img_xml.as_bytes(), 1).unwrap();
            conn.execute(
                &format!(r#"INSERT INTO "{alice_tbl}" VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"#),
                rusqlite::params![
                    2i64,
                    1002i64,
                    i64::from(T_IMAGE),
                    20i64,
                    2i64,
                    1734160200i64,
                    img_zstd,
                    Vec::<u8>::new()
                ],
            )
            .unwrap();

            // Group message with sender prefix + quote XML
            let quote_xml = r#"wxid_bob:
<msg><appmsg><title>cargo test passed</title><type>57</type><refermsg><displayname>Alice</displayname><content>CI ready?</content></refermsg></appmsg></msg>"#;
            let quote_zstd = zstd::bulk::compress(quote_xml.as_bytes(), 1).unwrap();
            conn.execute(
                &format!(r#"INSERT INTO "{group_tbl}" VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"#),
                rusqlite::params![
                    1i64,
                    2001i64,
                    (1i64 << 32) | i64::from(T_APPMSG),
                    30i64,
                    4i64, // room id; real sender extracted from `wxid_bob:\n`
                    1734160300i64,
                    quote_zstd,
                    Vec::<u8>::new()
                ],
            )
            .unwrap();
        }

        // message_1.db duplicates Alice's first message to verify cross-shard dedup
        {
            let conn = Connection::open(db_storage.join("message/message_1.db")).unwrap();
            conn.execute_batch(&format!(
                r#"CREATE TABLE Name2Id (user_name TEXT);
                INSERT INTO Name2Id (rowid, user_name) VALUES (1, 'wxid_me'), (2, 'wxid_alice');
                CREATE TABLE "{alice_tbl}" (
                    local_id INTEGER,
                    server_id INTEGER,
                    local_type INTEGER,
                    sort_seq INTEGER,
                    real_sender_id INTEGER,
                    create_time INTEGER,
                    message_content BLOB,
                    packed_info_data BLOB
                );"#
            ))
            .unwrap();
            conn.execute(
                &format!(r#"INSERT INTO "{alice_tbl}" VALUES (?1,?2,?3,?4,?5,?6,?7,?8)"#),
                rusqlite::params![
                    99i64,
                    1001i64,
                    i64::from(T_TEXT),
                    10i64,
                    1i64,
                    1734160100i64,
                    "Hi Alice!".as_bytes(),
                    Vec::<u8>::new()
                ],
            )
            .unwrap();
        }

        // 4. sns.db
        {
            let conn = Connection::open(db_storage.join("sns/sns.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE SnsTimeLine (tid TEXT, user_name TEXT, content BLOB);
                 CREATE TABLE SnsMessage_tmp3 (
                     feed_id TEXT,
                     from_username TEXT,
                     from_nickname TEXT,
                     content TEXT,
                     create_time INTEGER
                 );",
            )
            .unwrap();

            let sns_xml = r#"<TimelineObject>
                <id>900001</id>
                <username>wxid_alice</username>
                <createTime>1734150000</createTime>
                <contentDesc>Hello WeChat Moments!</contentDesc>
                <ContentObject>
                    <mediaList>
                        <media>
                            <type>2</type>
                            <url md5="0123456789abcdef0123456789abcdef">https://example.com/0</url>
                            <size totalSize="4096" width="800" height="600" />
                        </media>
                    </mediaList>
                </ContentObject>
            </TimelineObject>"#;
            let sns_zstd = zstd::bulk::compress(sns_xml.as_bytes(), 1).unwrap();
            conn.execute(
                "INSERT INTO SnsTimeLine VALUES (?1, ?2, ?3)",
                rusqlite::params!["900001", "wxid_alice", sns_zstd],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO SnsMessage_tmp3 VALUES ('900001', 'wxid_bob', 'Bob', '', 1734150100)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO SnsMessage_tmp3 VALUES ('900001', 'wxid_bob', 'Bob', 'Awesome!', 1734150200)",
                [],
            )
            .unwrap();
        }

        // 5. Local XOR-encoded image in msg/attach for resolve_media
        let img_dir = dir.path().join("msg/attach/abc/2026-12/Img");
        fs::create_dir_all(&img_dir).unwrap();
        let plain_jpg = b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00\x01\xFF\xD9";
        let enc_jpg: Vec<u8> = plain_jpg.iter().map(|&b| b ^ DEFAULT_XOR_KEY).collect();
        fs::write(
            img_dir.join("0123456789abcdef0123456789abcdef_W.dat"),
            enc_jpg,
        )
        .unwrap();

        dir
    }

    #[test]
    fn end_to_end_wechat_data_source() {
        let dir = create_mock_wechat_dir();
        let cfg = WeChatConfig::new(dir.path()).with_self_wxid("wxid_me");
        let ds = WeChatDataSource::open(cfg).expect("open WeChatDataSource");

        assert_eq!(ds.source_kind(), SourceKind::WeChat);

        // Account
        let acc = ds.account().unwrap().expect("account");
        assert_eq!(acc.id, "wxid_me");
        assert_eq!(acc.alias.as_deref(), Some("my_alias"));

        // Contacts
        let contacts = ds.list_contacts().unwrap();
        assert_eq!(contacts.len(), 4);
        let alice = contacts.iter().find(|c| c.id == "wxid_alice").unwrap();
        assert_eq!(alice.display_name(), "Alice (Work)");
        let group = contacts.iter().find(|c| c.id == "123456@chatroom").unwrap();
        assert!(group.is_group);

        // Sessions (ordered by last_message_ts_ms DESC)
        let sessions = ds.list_sessions().unwrap();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].id, "123456@chatroom");
        assert_eq!(sessions[0].kind, SessionKind::Group);
        assert_eq!(sessions[0].title, "Rust Group");
        assert_eq!(sessions[1].id, "wxid_alice");
        assert_eq!(sessions[1].kind, SessionKind::Direct);
        assert_eq!(sessions[1].title, "Alice (Work)");
        assert_eq!(sessions[1].unread_count, 2);

        // Messages for wxid_alice (deduped across message_0.db + message_1.db -> 2 messages)
        let alice_msgs = ds
            .query_messages(&MessageQuery::for_session("wxid_alice"))
            .unwrap();
        assert_eq!(alice_msgs.len(), 2);
        assert_eq!(alice_msgs[0].kind, MessageKind::Text);
        assert_eq!(alice_msgs[0].content, "Hi Alice!");
        assert!(alice_msgs[0].is_self);
        assert_eq!(alice_msgs[1].kind, MessageKind::Image);
        assert!(!alice_msgs[1].is_self);
        let img_ref = alice_msgs[1].media.as_ref().expect("image media ref");
        assert_eq!(
            img_ref.md5.as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );

        // Resolve media via MediaResolver / ChatDataSource
        let resolved = ds.resolve_media(img_ref).expect("resolve image");
        assert_eq!(resolved.mime_type.as_deref(), Some("image/jpeg"));
        assert!(resolved.bytes.starts_with(b"\xFF\xD8\xFF"));

        // Group quote message with sender prefix resolution
        let group_msgs = ds
            .query_messages(&MessageQuery::for_session("123456@chatroom"))
            .unwrap();
        assert_eq!(group_msgs.len(), 1);
        assert_eq!(group_msgs[0].kind, MessageKind::Quote);
        assert_eq!(group_msgs[0].sender_id, "wxid_bob");
        assert_eq!(group_msgs[0].sender_name, "Bob");
        assert_eq!(
            group_msgs[0].content,
            "cargo test passed\n> Alice: CI ready?"
        );

        // Moments (SnsTimeLine + SnsMessage_tmp3)
        let moments = ds.list_moments(10, 0).unwrap();
        assert_eq!(moments.len(), 1);
        let m = &moments[0];
        assert_eq!(m.id, "900001");
        assert_eq!(m.author_id, "wxid_alice");
        assert_eq!(m.author_name, "Alice (Work)");
        assert_eq!(m.content, "Hello WeChat Moments!");
        assert_eq!(m.media.len(), 1);
        assert_eq!(m.likes, vec!["Bob".to_string()]);
        assert_eq!(m.comments.len(), 1);
        assert_eq!(m.comments[0].content, "Awesome!");
        assert_eq!(m.comments[0].author_name.as_deref(), Some("Bob"));
    }
}
