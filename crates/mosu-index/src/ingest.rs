//! Ingestion pipeline (`IndexStore`) and cross-platform FTS5 + LIKE search.

use std::path::{Path, PathBuf};

use mosu_model::{
    ChatDataSource, Contact, MediaRef, Message, MessageKind, MessageQuery, Moment, MomentComment,
    MosuError, Result, SearchHit, SearchQuery, SearchResult, Session, SessionKind, SourceKind,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::sandbox::ReadOnlySqlSandbox;
use crate::schema::{db_err, open_and_init};

const INGEST_BATCH_SIZE: usize = 500;
const TRIGRAM_MIN_CHARS: usize = 3;
const MESSAGE_COLUMNS: &str = "m.source, m.id, m.session_id, m.kind, m.timestamp_ms, m.is_self, \
    m.sender_id, m.sender_name, m.content, m.media_json, m.raw_type";

/// Summary statistics returned by [`IndexStore::ingest_source`] and
/// [`IndexStore::ingest_source_since`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestStats {
    /// Source platform ingested.
    pub source: Option<SourceKind>,
    /// Number of contact records upserted.
    pub contacts_upserted: usize,
    /// Number of session records upserted.
    pub sessions_upserted: usize,
    /// Number of message records upserted.
    pub messages_upserted: usize,
    /// Number of moment records upserted.
    pub moments_upserted: usize,
    /// Lower-bound timestamp (inclusive, ms) used for incremental sync, if any.
    pub since_ts_ms: Option<i64>,
    /// Maximum message timestamp (ms) observed during this ingest pass, if any.
    pub max_ts_ms: Option<i64>,
}

/// Per-platform synchronization freshness and failure status.
///
/// Clearly separates `last_success_at_ms` (wall-clock sync time), `newest_message_ts_ms`
/// (latest message timestamp stored in the index), and `last_error` (most recent failure).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFreshness {
    pub source: SourceKind,
    pub message_count: u64,
    pub session_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest_message_ts_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attempt_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_at_ms: Option<i64>,
    /// `"ok"`, `"failed"`, `"never"`, or `"unknown"` (pre-metadata readonly archive).
    pub last_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub last_messages_synced: u64,
    pub last_sessions_synced: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_newest_msg_ms: Option<i64>,
    pub is_full_sync: bool,
}

/// Unified cross-platform SQLite index store with FTS5 full-text search.
pub struct IndexStore {
    conn: Connection,
    path: Option<PathBuf>,
}

impl IndexStore {
    /// Opens or creates an [`IndexStore`] at `path` (pass `":memory:"` for an in-memory store).
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path_ref = path.as_ref();
        let conn = open_and_init(path_ref)?;
        let stored_path = if path_ref == Path::new(":memory:") {
            None
        } else {
            Some(path_ref.to_path_buf())
        };
        Ok(Self {
            conn,
            path: stored_path,
        })
    }

    /// Opens an ephemeral in-memory [`IndexStore`].
    pub fn open_in_memory() -> Result<Self> {
        Self::open(":memory:")
    }

    /// Opens an existing index database in strict read-only mode.
    ///
    /// Unlike [`IndexStore::open`], this never runs schema migration or opens the
    /// database for writing, so it is safe to use from GUI read paths.
    pub fn open_readonly(path: impl AsRef<Path>) -> Result<Self> {
        let path_ref = path.as_ref();
        let conn = Connection::open_with_flags(
            path_ref,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(db_err)?;
        conn.pragma_update(None, "query_only", "ON")
            .map_err(db_err)?;
        Ok(Self {
            conn,
            path: Some(path_ref.to_path_buf()),
        })
    }

    /// Returns the filesystem path backing this store, or `None` if in-memory.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Returns a reference to the underlying read-write SQLite connection.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Opens a hardware-enforced [`ReadOnlySqlSandbox`] against the same disk-backed index.
    pub fn open_readonly_sandbox(&self) -> Result<ReadOnlySqlSandbox> {
        let path = self.path.as_deref().ok_or_else(|| {
            MosuError::Unsupported(
                "cannot open a separate ReadOnlySqlSandbox for an in-memory IndexStore".to_string(),
            )
        })?;
        ReadOnlySqlSandbox::open(path)
    }

    /// Merge only the Moments snapshot, leaving chat cursors and freshness untouched.
    pub fn ingest_moments(&mut self, moments: &[Moment]) -> Result<usize> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let count = upsert_moments_tx(&tx, moments)?;
        tx.commit().map_err(db_err)?;
        Ok(count)
    }

    /// Incrementally ingests contacts, sessions, messages, and moments from `source`.
    ///
    /// If messages for `source.source_kind()` already exist in the index, this method
    /// resumes from the latest indexed `timestamp_ms` (inclusive, deduplicated via UPSERT).
    /// Otherwise it performs a full sync.
    pub fn ingest_source(&mut self, source: &dyn ChatDataSource) -> Result<IngestStats> {
        let since_ts_ms = self.latest_message_ts_ms(source.source_kind())?;
        self.ingest_source_since(source, since_ts_ms)
    }

    /// Ingests contacts, sessions, messages (optionally starting from `since_ts_ms`),
    /// and moments from `source` into the unified tables using UPSERT semantics.
    pub fn ingest_source_since(
        &mut self,
        source: &dyn ChatDataSource,
        since_ts_ms: Option<i64>,
    ) -> Result<IngestStats> {
        let source_kind = source.source_kind();
        let contacts = source.list_contacts()?;
        let sessions = source.list_sessions()?;

        let mut messages = Vec::new();
        // Fast incremental path for QQ NT: query c2c + group tables directly by timestamp
        // in 2 SQL queries instead of looping over 290+ sessions.
        let use_direct_scan =
            sessions.is_empty() || (since_ts_ms.is_some() && source_kind == SourceKind::QqNt);
        if use_direct_scan {
            let mut msg_offset = 0usize;
            let page_size = if since_ts_ms.is_some() {
                10_000
            } else {
                INGEST_BATCH_SIZE
            };
            loop {
                let query = MessageQuery::default()
                    .with_source(source_kind)
                    .with_time_range(since_ts_ms, None)
                    .with_pagination(page_size, msg_offset);
                let batch = source.query_messages(&query)?;
                let batch_len = batch.len();
                messages.extend(batch);
                if batch_len < page_size {
                    break;
                }
                msg_offset += batch_len;
            }
        } else {
            // Skip completely untouched historical sessions during incremental sync
            // (with a generous 60-second safety margin to tolerate clock skew).
            let safety_cutoff = since_ts_ms.map(|ts| ts.saturating_sub(60_000));
            for sess in &sessions {
                if let (Some(cutoff), Some(last_ts)) = (safety_cutoff, sess.last_message_ts_ms)
                    && last_ts < cutoff
                {
                    continue;
                }
                let mut msg_offset = 0usize;
                loop {
                    let mut query = MessageQuery::default()
                        .with_source(source_kind)
                        .with_time_range(since_ts_ms, None)
                        .with_pagination(10_000, msg_offset);
                    query.session_id = Some(sess.id.clone());
                    let batch = source.query_messages(&query)?;
                    let batch_len = batch.len();
                    messages.extend(batch);
                    if batch_len < 10_000 {
                        break;
                    }
                    msg_offset += batch_len;
                }
            }
        }

        let mut moments = Vec::new();
        let mut moment_offset = 0usize;
        loop {
            let batch = source.list_moments(INGEST_BATCH_SIZE, moment_offset)?;
            let batch_len = batch.len();
            moments.extend(batch);
            if batch_len < INGEST_BATCH_SIZE {
                break;
            }
            moment_offset += batch_len;
        }

        let tx = self.conn.transaction().map_err(db_err)?;

        let contacts_upserted = upsert_contacts_tx(&tx, &contacts)?;
        let sessions_upserted = upsert_sessions_tx(&tx, &sessions)?;
        let (messages_upserted, max_ts_ms) = upsert_messages_tx(&tx, &messages)?;
        let moments_upserted = upsert_moments_tx(&tx, &moments)?;

        let now_ms = current_unix_ms();
        tx.execute(
            "INSERT INTO sync_metadata (
                source, last_attempt_at_ms, last_success_at_ms, last_status, last_error,
                last_messages_synced, last_sessions_synced, last_newest_msg_ms, is_full_sync
             ) VALUES (?1, ?2, ?2, 'ok', NULL, ?3, ?4, ?5, ?6)
             ON CONFLICT(source) DO UPDATE SET
                last_attempt_at_ms = excluded.last_attempt_at_ms,
                last_success_at_ms = excluded.last_success_at_ms,
                last_status = 'ok',
                last_error = NULL,
                last_messages_synced = excluded.last_messages_synced,
                last_sessions_synced = excluded.last_sessions_synced,
                last_newest_msg_ms = COALESCE(excluded.last_newest_msg_ms, sync_metadata.last_newest_msg_ms),
                is_full_sync = excluded.is_full_sync",
            rusqlite::params![
                source_kind.as_str(),
                now_ms,
                usize_to_i64(messages_upserted),
                usize_to_i64(sessions_upserted),
                max_ts_ms,
                i64::from(since_ts_ms.is_none()),
            ],
        )
        .map_err(db_err)?;

        tx.commit().map_err(db_err)?;

        Ok(IngestStats {
            source: Some(source_kind),
            contacts_upserted,
            sessions_upserted,
            messages_upserted,
            moments_upserted,
            since_ts_ms,
            max_ts_ms,
        })
    }

    /// Records a synchronization failure for `source` without clobbering `last_success_at_ms`
    /// or touching the other platform's metadata.
    pub fn record_sync_failure(&self, source: SourceKind, error: &str) -> Result<()> {
        let now_ms = current_unix_ms();
        self.conn
            .execute(
                "INSERT INTO sync_metadata (
                    source, last_attempt_at_ms, last_success_at_ms, last_status, last_error,
                    last_messages_synced, last_sessions_synced, last_newest_msg_ms, is_full_sync
                 ) VALUES (?1, ?2, NULL, 'failed', ?3, 0, 0, NULL, 0)
                 ON CONFLICT(source) DO UPDATE SET
                    last_attempt_at_ms = excluded.last_attempt_at_ms,
                    last_status = 'failed',
                    last_error = excluded.last_error",
                rusqlite::params![source.as_str(), now_ms, error],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Returns per-platform synchronization freshness for both WeChat and QQ NT.
    ///
    /// Safe to call on strict read-only connections and pre-`sync_metadata` archives.
    pub fn source_freshness(&self) -> Result<Vec<SourceFreshness>> {
        let has_meta_table: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sync_metadata')",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|v| v != 0)
            .unwrap_or(false);

        let mut out = Vec::with_capacity(2);
        for source in [SourceKind::WeChat, SourceKind::QqNt] {
            let (msg_count, newest_ms): (i64, Option<i64>) = self
                .conn
                .query_row(
                    "SELECT COUNT(*), MAX(timestamp_ms) FROM unified_messages WHERE source = ?1",
                    [source.as_str()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(db_err)?;
            let sess_count: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM unified_sessions WHERE source = ?1",
                    [source.as_str()],
                    |row| row.get(0),
                )
                .map_err(db_err)?;

            let meta_row = if has_meta_table {
                self.conn
                    .query_row(
                        "SELECT last_attempt_at_ms, last_success_at_ms, last_status, last_error,
                                last_messages_synced, last_sessions_synced, last_newest_msg_ms, is_full_sync
                         FROM sync_metadata WHERE source = ?1",
                        [source.as_str()],
                        |row| {
                            Ok((
                                row.get::<_, Option<i64>>(0)?,
                                row.get::<_, Option<i64>>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, Option<String>>(3)?,
                                row.get::<_, i64>(4)?,
                                row.get::<_, i64>(5)?,
                                row.get::<_, Option<i64>>(6)?,
                                row.get::<_, i64>(7)? != 0,
                            ))
                        },
                    )
                    .optional()
                    .map_err(db_err)?
            } else {
                None
            };

            let (
                last_attempt_at_ms,
                last_success_at_ms,
                last_status,
                last_error,
                last_messages_synced,
                last_sessions_synced,
                last_newest_msg_ms,
                is_full_sync,
            ) = match meta_row {
                Some(row) => (
                    row.0,
                    row.1,
                    row.2,
                    row.3,
                    row.4.max(0) as u64,
                    row.5.max(0) as u64,
                    row.6,
                    row.7,
                ),
                None => (
                    None,
                    None,
                    if msg_count > 0 && !has_meta_table {
                        "unknown".to_string()
                    } else if msg_count > 0 {
                        "untracked".to_string()
                    } else {
                        "never".to_string()
                    },
                    None,
                    0,
                    0,
                    None,
                    false,
                ),
            };

            out.push(SourceFreshness {
                source,
                message_count: msg_count.max(0) as u64,
                session_count: sess_count.max(0) as u64,
                newest_message_ts_ms: newest_ms,
                last_attempt_at_ms,
                last_success_at_ms,
                last_status,
                last_error,
                last_messages_synced,
                last_sessions_synced,
                last_newest_msg_ms,
                is_full_sync,
            });
        }
        Ok(out)
    }

    /// Queries attachment-relevant messages (files, images, videos, and link-bearing texts)
    /// with optional platform, session, time range, direction, and keyword filters.
    #[allow(clippy::too_many_arguments)]
    pub fn list_attachment_messages(
        &self,
        source: Option<SourceKind>,
        session_id: Option<&str>,
        start_ts_ms: Option<i64>,
        end_ts_ms: Option<i64>,
        is_self: Option<bool>,
        keyword: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Message>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut clauses = vec![
            "(m.kind IN ('file', 'image', 'video') \
              OR m.content LIKE '[文件]%' \
              OR m.content LIKE '[链接]%' \
              OR m.content LIKE '%http://%' \
              OR m.content LIKE '%https://%' \
              OR m.media_json IS NOT NULL)"
                .to_string(),
        ];
        let mut params: Vec<Value> = Vec::new();
        if let Some(src) = source {
            params.push(Value::Text(src.as_str().to_string()));
            clauses.push(format!("m.source = ?{}", params.len()));
        }
        if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
            params.push(Value::Text(sid.to_string()));
            clauses.push(format!("m.session_id = ?{}", params.len()));
        }
        if let Some(start) = start_ts_ms {
            params.push(Value::Integer(start));
            clauses.push(format!("m.timestamp_ms >= ?{}", params.len()));
        }
        if let Some(end) = end_ts_ms {
            params.push(Value::Integer(end));
            clauses.push(format!("m.timestamp_ms <= ?{}", params.len()));
        }
        if let Some(direction_self) = is_self {
            params.push(Value::Integer(i64::from(direction_self)));
            clauses.push(format!("m.is_self = ?{}", params.len()));
        }
        if let Some(kw) = keyword.map(str::trim).filter(|s| !s.is_empty()) {
            let escaped = format!("%{}%", escape_like_pattern(kw));
            params.push(Value::Text(escaped.clone()));
            let p1 = params.len();
            params.push(Value::Text(escaped));
            let p2 = params.len();
            clauses.push(format!(
                "(m.content LIKE ?{p1} ESCAPE '\\' OR COALESCE(m.media_json, '') LIKE ?{p2} ESCAPE '\\')"
            ));
        }
        params.push(Value::Integer(usize_to_i64(limit)));
        let limit_idx = params.len();
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM unified_messages m \
             WHERE {} \
             ORDER BY m.timestamp_ms DESC, m.id DESC LIMIT ?{limit_idx}",
            clauses.join(" AND ")
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), row_to_message)
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    /// Counts messages in one session.
    pub fn count_messages_for_session(
        &self,
        source: SourceKind,
        session_id: &str,
    ) -> Result<usize> {
        let sql = "SELECT COUNT(*) FROM unified_messages WHERE source = ?1 AND session_id = ?2";
        let count: i64 = self
            .conn
            .query_row(sql, rusqlite::params![source.as_str(), session_id], |row| {
                row.get(0)
            })
            .map_err(db_err)?;
        usize::try_from(count)
            .map_err(|_| MosuError::Database(format!("negative message count: {count}")))
    }

    /// Loads one page of session messages, newest first in SQL and oldest first in the
    /// returned vector (natural chat order).
    pub fn messages_for_session(
        &self,
        source: SourceKind,
        session_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Message>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM unified_messages m \
             WHERE m.source = ?1 AND m.session_id = ?2 \
             ORDER BY m.timestamp_ms DESC, m.id DESC LIMIT ?3 OFFSET ?4"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(
                rusqlite::params![
                    source.as_str(),
                    session_id,
                    usize_to_i64(limit),
                    usize_to_i64(offset)
                ],
                row_to_message,
            )
            .map_err(db_err)?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row.map_err(db_err)?);
        }
        messages.reverse();
        Ok(messages)
    }

    /// Loads the nearest messages strictly before a (timestamp, id) cursor,
    /// returning them in chat order.
    pub fn messages_before(
        &self,
        source: SourceKind,
        session_id: &str,
        cursor_timestamp_ms: i64,
        cursor_id: &str,
        limit: usize,
    ) -> Result<Vec<Message>> {
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM unified_messages m \
             WHERE m.source = ?1 AND m.session_id = ?2 AND (m.timestamp_ms, m.id) < (?3, ?4) \
             ORDER BY m.timestamp_ms DESC, m.id DESC LIMIT ?5"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(
                rusqlite::params![
                    source.as_str(),
                    session_id,
                    cursor_timestamp_ms,
                    cursor_id,
                    usize_to_i64(limit)
                ],
                row_to_message,
            )
            .map_err(db_err)?;
        let mut messages = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db_err)?;
        messages.reverse();
        Ok(messages)
    }

    /// Loads up to `limit` messages from a session inside a timestamp window,
    /// returned in natural chat order. Used by date navigation.
    pub fn messages_for_session_range(
        &self,
        source: SourceKind,
        session_id: &str,
        start_ts_ms: i64,
        end_ts_ms: i64,
        limit: usize,
    ) -> Result<Vec<Message>> {
        if limit == 0 || end_ts_ms < start_ts_ms {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM unified_messages m \
             WHERE m.source = ?1 AND m.session_id = ?2 \
               AND m.timestamp_ms >= ?3 AND m.timestamp_ms < ?4 \
             ORDER BY m.timestamp_ms ASC, m.id ASC LIMIT ?5"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(
                rusqlite::params![
                    source.as_str(),
                    session_id,
                    start_ts_ms,
                    end_ts_ms,
                    usize_to_i64(limit)
                ],
                row_to_message,
            )
            .map_err(db_err)?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row.map_err(db_err)?);
        }
        Ok(messages)
    }

    /// Loads all messages matching an analytics filter. Intended for background
    /// aggregation, never for rendering a chat timeline.
    pub fn messages_for_analytics(
        &self,
        source: Option<SourceKind>,
        session_id: Option<&str>,
        start_ts_ms: Option<i64>,
        end_ts_ms: Option<i64>,
        kinds: &[mosu_model::MessageKind],
    ) -> Result<Vec<Message>> {
        let mut clauses = Vec::new();
        let mut params: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(source) = source {
            params.push(rusqlite::types::Value::Text(source.as_str().to_string()));
            clauses.push(format!("m.source = ?{}", params.len()));
        }
        if let Some(session_id) = session_id {
            params.push(rusqlite::types::Value::Text(session_id.to_string()));
            clauses.push(format!("m.session_id = ?{}", params.len()));
        }
        if let Some(start_ts_ms) = start_ts_ms {
            params.push(rusqlite::types::Value::Integer(start_ts_ms));
            clauses.push(format!("m.timestamp_ms >= ?{}", params.len()));
        }
        if let Some(end_ts_ms) = end_ts_ms {
            params.push(rusqlite::types::Value::Integer(end_ts_ms));
            clauses.push(format!("m.timestamp_ms <= ?{}", params.len()));
        }
        if !kinds.is_empty() {
            let mut kind_marks = Vec::new();
            for kind in kinds {
                let encoded = serde_json::to_value(kind)
                    .ok()
                    .and_then(|value| value.as_str().map(ToOwned::to_owned))
                    .unwrap_or_else(|| "unknown".to_string());
                params.push(rusqlite::types::Value::Text(encoded));
                kind_marks.push(format!("?{}", params.len()));
            }
            clauses.push(format!("m.kind IN ({})", kind_marks.join(",")));
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM unified_messages m {where_sql} \
             ORDER BY m.timestamp_ms ASC, m.source ASC, m.id ASC"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params.iter()), row_to_message)
            .map_err(db_err)?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row.map_err(db_err)?);
        }
        Ok(messages)
    }

    /// Loads a window of messages around a specific message id within one session.
    ///
    /// The window is returned in chat order and includes the target message. If the
    /// target id is not present, falls back to the latest page for the session.
    pub fn messages_around(
        &self,
        source: SourceKind,
        session_id: &str,
        message_id: &str,
        before: usize,
        after: usize,
    ) -> Result<Vec<Message>> {
        let target_sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM unified_messages m \
             WHERE m.source = ?1 AND m.session_id = ?2 AND m.id = ?3"
        );
        let target = self
            .conn
            .query_row(
                &target_sql,
                rusqlite::params![source.as_str(), session_id, message_id],
                row_to_message,
            )
            .optional()
            .map_err(db_err)?;
        let Some(target) = target else {
            let limit = before.saturating_add(after).saturating_add(1);
            return self.messages_for_session(source, session_id, limit, 0);
        };

        let after_sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM unified_messages m \
             WHERE m.source = ?1 AND m.session_id = ?2 AND (m.timestamp_ms, m.id) > (?3, ?4) \
             ORDER BY m.timestamp_ms ASC, m.id ASC LIMIT ?5"
        );
        let mut messages =
            self.messages_before(source, session_id, target.timestamp_ms, message_id, before)?;
        let mut stmt = self.conn.prepare(&after_sql).map_err(db_err)?;
        let rows = stmt
            .query_map(
                rusqlite::params![
                    source.as_str(),
                    session_id,
                    target.timestamp_ms,
                    message_id,
                    usize_to_i64(after)
                ],
                row_to_message,
            )
            .map_err(db_err)?;
        messages.push(target);
        for row in rows {
            messages.push(row.map_err(db_err)?);
        }
        Ok(messages)
    }

    /// Returns the latest indexed message timestamp (ms) for `source`, if any.
    pub fn latest_message_ts_ms(&self, source: SourceKind) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT MAX(timestamp_ms) FROM unified_messages WHERE source = ?1",
                [source.as_str()],
                |row| row.get::<_, Option<i64>>(0),
            )
            .map_err(db_err)
    }

    /// Searches unified messages across platforms with FTS5 acceleration and `LIKE` fallback.
    pub fn search(&self, query: &SearchQuery) -> Result<SearchResult> {
        let trimmed = query.keyword.trim();
        let terms: Vec<&str> = trimmed.split_whitespace().collect();

        if terms.is_empty() {
            return self.search_filtered_only(query);
        }

        let can_use_fts = terms.iter().all(|t| t.chars().count() >= TRIGRAM_MIN_CHARS);
        if can_use_fts {
            match self.search_fts(query, &terms) {
                Ok(res) => return Ok(res),
                Err(_) => {
                    // Gracefully fall back to LIKE matching if FTS5 rejects an edge-case query.
                }
            }
        }

        self.search_like(query, &terms)
    }

    fn search_filtered_only(&self, query: &SearchQuery) -> Result<SearchResult> {
        let mut where_clauses = Vec::new();
        let mut params = Vec::new();
        append_common_filters(query, &mut where_clauses, &mut params);

        let where_sql = build_where_clause(&where_clauses);
        let count_sql = format!("SELECT COUNT(*) FROM unified_messages m {where_sql}");
        let total = self.query_count(&count_sql, &params)?;

        if query.limit == 0 {
            return Ok(SearchResult {
                total,
                hits: Vec::new(),
                limit: query.limit,
                offset: query.offset,
                truncated: query.offset < total,
            });
        }

        let mut data_params = params;
        data_params.push(Value::Integer(usize_to_i64(query.limit)));
        data_params.push(Value::Integer(usize_to_i64(query.offset)));
        let limit_idx = data_params.len() - 1;
        let offset_idx = data_params.len();

        let data_sql = format!(
            "SELECT m.source, m.id, m.session_id, m.kind, m.timestamp_ms, m.is_self, \
                    m.sender_id, m.sender_name, m.content, m.media_json, m.raw_type \
             FROM unified_messages m \
             {where_sql} \
             ORDER BY m.timestamp_ms DESC, m.source ASC, m.id ASC \
             LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );

        let mut stmt = self.conn.prepare(&data_sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(data_params.iter()), |row| {
                let message = row_to_message(row)?;
                Ok(SearchHit {
                    snippet: Some(message.content.clone()),
                    message,
                    score: None,
                })
            })
            .map_err(db_err)?;

        let mut hits = Vec::new();
        for row in rows {
            hits.push(row.map_err(db_err)?);
        }

        let truncated = query.offset.saturating_add(hits.len()) < total;
        Ok(SearchResult {
            total,
            hits,
            limit: query.limit,
            offset: query.offset,
            truncated,
        })
    }

    fn search_fts(&self, query: &SearchQuery, terms: &[&str]) -> Result<SearchResult> {
        let fts_expr = build_fts5_match_expr(terms);
        let mut where_clauses = vec!["messages_fts MATCH ?1".to_string()];
        let mut params = vec![Value::Text(fts_expr)];
        append_common_filters(query, &mut where_clauses, &mut params);

        let where_sql = build_where_clause(&where_clauses);
        let count_sql = format!(
            "SELECT COUNT(*) \
             FROM messages_fts \
             JOIN unified_messages m ON m.rowid = messages_fts.rowid \
             {where_sql}"
        );
        let total = self.query_count(&count_sql, &params)?;

        if query.limit == 0 {
            return Ok(SearchResult {
                total,
                hits: Vec::new(),
                limit: query.limit,
                offset: query.offset,
                truncated: query.offset < total,
            });
        }

        let mut data_params = params;
        data_params.push(Value::Integer(usize_to_i64(query.limit)));
        data_params.push(Value::Integer(usize_to_i64(query.offset)));
        let limit_idx = data_params.len() - 1;
        let offset_idx = data_params.len();

        let data_sql = format!(
            "SELECT m.source, m.id, m.session_id, m.kind, m.timestamp_ms, m.is_self, \
                    m.sender_id, m.sender_name, m.content, m.media_json, m.raw_type, \
                    snippet(messages_fts, 0, '<em>', '</em>', '...', 16) AS snip, \
                    bm25(messages_fts) AS rank \
             FROM messages_fts \
             JOIN unified_messages m ON m.rowid = messages_fts.rowid \
             {where_sql} \
             ORDER BY rank ASC, m.timestamp_ms DESC, m.source ASC, m.id ASC \
             LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );

        let mut stmt = self.conn.prepare(&data_sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(data_params.iter()), |row| {
                let message = row_to_message(row)?;
                let snippet: Option<String> = row.get(11)?;
                let bm25_rank: f64 = row.get(12)?;
                let score = Some((-bm25_rank) as f32);
                Ok(SearchHit {
                    message,
                    snippet,
                    score,
                })
            })
            .map_err(db_err)?;

        let mut hits = Vec::new();
        for row in rows {
            hits.push(row.map_err(db_err)?);
        }

        let truncated = query.offset.saturating_add(hits.len()) < total;
        Ok(SearchResult {
            total,
            hits,
            limit: query.limit,
            offset: query.offset,
            truncated,
        })
    }

    fn search_like(&self, query: &SearchQuery, terms: &[&str]) -> Result<SearchResult> {
        let mut where_clauses = Vec::new();
        let mut params = Vec::new();

        for term in terms {
            let escaped = escape_like_pattern(term);
            let pattern = format!("%{escaped}%");
            params.push(Value::Text(pattern));
            let idx = params.len();
            where_clauses.push(format!(
                "(LOWER(m.content) LIKE LOWER(?{idx}) ESCAPE '\\' \
                  OR LOWER(m.sender_name) LIKE LOWER(?{idx}) ESCAPE '\\')"
            ));
        }

        append_common_filters(query, &mut where_clauses, &mut params);

        let where_sql = build_where_clause(&where_clauses);
        let count_sql = format!("SELECT COUNT(*) FROM unified_messages m {where_sql}");
        let total = self.query_count(&count_sql, &params)?;

        if query.limit == 0 {
            return Ok(SearchResult {
                total,
                hits: Vec::new(),
                limit: query.limit,
                offset: query.offset,
                truncated: query.offset < total,
            });
        }

        let mut data_params = params;
        data_params.push(Value::Integer(usize_to_i64(query.limit)));
        data_params.push(Value::Integer(usize_to_i64(query.offset)));
        let limit_idx = data_params.len() - 1;
        let offset_idx = data_params.len();

        let data_sql = format!(
            "SELECT m.source, m.id, m.session_id, m.kind, m.timestamp_ms, m.is_self, \
                    m.sender_id, m.sender_name, m.content, m.media_json, m.raw_type \
             FROM unified_messages m \
             {where_sql} \
             ORDER BY m.timestamp_ms DESC, m.source ASC, m.id ASC \
             LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );

        let mut stmt = self.conn.prepare(&data_sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(data_params.iter()), |row| {
                let message = row_to_message(row)?;
                let snippet = build_highlight_snippet(&message.content, terms);
                Ok(SearchHit {
                    message,
                    snippet: Some(snippet),
                    score: None,
                })
            })
            .map_err(db_err)?;

        let mut hits = Vec::new();
        for row in rows {
            hits.push(row.map_err(db_err)?);
        }

        let truncated = query.offset.saturating_add(hits.len()) < total;
        Ok(SearchResult {
            total,
            hits,
            limit: query.limit,
            offset: query.offset,
            truncated,
        })
    }

    fn query_count(&self, sql: &str, params: &[Value]) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row(sql, params_from_iter(params.iter()), |row| row.get(0))
            .map_err(db_err)?;
        usize::try_from(count).map_err(|_| MosuError::Database(format!("negative count: {count}")))
    }
}

fn upsert_contacts_tx(tx: &rusqlite::Transaction<'_>, contacts: &[Contact]) -> Result<usize> {
    let mut stmt = tx
        .prepare_cached(
            "INSERT INTO unified_contacts (source, id, nickname, remark, alias, avatar, is_group) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT(source, id) DO UPDATE SET \
                 nickname = excluded.nickname, \
                 remark = excluded.remark, \
                 alias = excluded.alias, \
                 avatar = excluded.avatar, \
                 is_group = excluded.is_group",
        )
        .map_err(db_err)?;

    for c in contacts {
        stmt.execute(rusqlite::params![
            c.source.as_str(),
            c.id,
            c.nickname,
            c.remark,
            c.alias,
            c.avatar,
            i32::from(c.is_group),
        ])
        .map_err(db_err)?;
    }

    Ok(contacts.len())
}

fn upsert_sessions_tx(tx: &rusqlite::Transaction<'_>, sessions: &[Session]) -> Result<usize> {
    let mut stmt = tx
        .prepare_cached(
            "INSERT INTO unified_sessions ( \
                 source, id, kind, title, last_message_ts_ms, last_message_preview, \
                 message_count, unread_count, is_pinned, is_muted, avatar \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT(source, id) DO UPDATE SET \
                 kind = excluded.kind, \
                 title = excluded.title, \
                 last_message_ts_ms = excluded.last_message_ts_ms, \
                 last_message_preview = excluded.last_message_preview, \
                 message_count = excluded.message_count, \
                 unread_count = excluded.unread_count, \
                 is_pinned = excluded.is_pinned, \
                 is_muted = excluded.is_muted, \
                 avatar = excluded.avatar",
        )
        .map_err(db_err)?;

    for s in sessions {
        stmt.execute(rusqlite::params![
            s.source.as_str(),
            s.id,
            session_kind_to_str(s.kind),
            s.title,
            s.last_message_ts_ms,
            s.last_message_preview,
            u64_to_i64(s.message_count),
            u64_to_i64(s.unread_count),
            i32::from(s.is_pinned),
            i32::from(s.is_muted),
            s.avatar,
        ])
        .map_err(db_err)?;
    }

    Ok(sessions.len())
}

fn upsert_messages_tx(
    tx: &rusqlite::Transaction<'_>,
    messages: &[Message],
) -> Result<(usize, Option<i64>)> {
    let mut stmt = tx
        .prepare_cached(
            "INSERT INTO unified_messages ( \
                 source, id, session_id, kind, timestamp_ms, is_self, \
                 sender_id, sender_name, content, media_json, raw_type \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT(source, id) DO UPDATE SET \
                 session_id = excluded.session_id, \
                 kind = excluded.kind, \
                 timestamp_ms = excluded.timestamp_ms, \
                 is_self = excluded.is_self, \
                 sender_id = excluded.sender_id, \
                 sender_name = excluded.sender_name, \
                 content = excluded.content, \
                 media_json = excluded.media_json, \
                 raw_type = excluded.raw_type",
        )
        .map_err(db_err)?;

    let mut max_ts_ms: Option<i64> = None;
    for m in messages {
        let media_json = m.media.as_ref().map(serde_json::to_string).transpose()?;
        stmt.execute(rusqlite::params![
            m.source.as_str(),
            m.id,
            m.session_id,
            message_kind_to_str(m.kind),
            m.timestamp_ms,
            i32::from(m.is_self),
            m.sender_id,
            m.sender_name,
            m.content,
            media_json,
            m.raw_type,
        ])
        .map_err(db_err)?;

        max_ts_ms = Some(match max_ts_ms {
            Some(prev) => prev.max(m.timestamp_ms),
            None => m.timestamp_ms,
        });
    }

    Ok((messages.len(), max_ts_ms))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct MomentMetaJson {
    /// Independent of publication order. Likes and comments must not bump old work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_queued_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author_avatar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link_thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content_style: Option<i32>,
}

fn moment_to_meta(m: &Moment) -> MomentMetaJson {
    MomentMetaJson {
        archive_queued_at_ms: None,
        author_avatar: m.author_avatar.clone(),
        location: m.location.clone(),
        link_title: m.link_title.clone(),
        link_url: m.link_url.clone(),
        link_thumb: m.link_thumb.clone(),
        content_style: m.content_style,
    }
}

// Never attach a cached file to a different photo after a partial or reordered sync.
fn same_moment_media(a: &MediaRef, b: &MediaRef) -> bool {
    if a.kind != b.kind {
        return false;
    }
    if let (Some(x), Some(y)) = (&a.sns_media_id, &b.sns_media_id) {
        if x != y {
            return false;
        }
        return !matches!((&a.md5,&b.md5),(Some(l),Some(r)) if !l.eq_ignore_ascii_case(r));
    }
    if let (Some(x), Some(y)) = (&a.md5, &b.md5) {
        return !x.is_empty() && x.eq_ignore_ascii_case(y);
    }
    if a.url.is_some() || b.url.is_some() {
        return a.url.as_ref().is_some_and(|v| !v.is_empty()) && a.url == b.url;
    }
    a.thumb_url.as_ref().is_some_and(|v| !v.is_empty()) && a.thumb_url == b.thumb_url
}

fn same_download(a: &MediaRef, b: &MediaRef) -> bool {
    a.url == b.url && a.token == b.token && a.enc_idx == b.enc_idx && a.enc_key == b.enc_key
}

fn merge_media_lists(existing: Vec<MediaRef>, incoming: &[MediaRef]) -> Vec<MediaRef> {
    if existing.is_empty() {
        return incoming.to_vec();
    }
    if incoming.is_empty() {
        return existing;
    }
    let mut merged = Vec::with_capacity(incoming.len().max(existing.len()));
    let mut used = vec![false; existing.len()];
    for inc in incoming {
        let matched = existing
            .iter()
            .enumerate()
            .position(|(i, old)| !used[i] && same_moment_media(inc, old))
            .map(|i| {
                used[i] = true;
                &existing[i]
            });
        let mut item = inc.clone();
        if let Some(old) = matched {
            if item.sns_media_id.is_none() {
                item.sns_media_id.clone_from(&old.sns_media_id);
            }
            if item.cache_local_path.is_none() {
                item.cache_local_path.clone_from(&old.cache_local_path);
            }
            if item.source_local_path.is_none() {
                item.source_local_path.clone_from(&old.source_local_path);
            }
            // NEVER lose permanently archived local media paths during later syncs!
            if item.local_path.is_none() && old.local_path.is_some() {
                item.local_path.clone_from(&old.local_path);
            }
            if item.thumb_local_path.is_none() && old.thumb_local_path.is_some() {
                item.thumb_local_path.clone_from(&old.thumb_local_path);
            }
            if item.md5.is_none() {
                item.md5.clone_from(&old.md5);
            }
            if item.size_bytes.is_none() {
                item.size_bytes = old.size_bytes;
            }
            // If the original URL was omitted, retain its complete metadata as one
            // unit. Never attach an old token to a replacement URL.
            if item.url.is_none() {
                item.url.clone_from(&old.url);
                item.enc_key.clone_from(&old.enc_key);
                item.enc_idx.clone_from(&old.enc_idx);
                item.token.clone_from(&old.token);
            }
            if item.thumb_url.is_none() {
                item.thumb_url.clone_from(&old.thumb_url);
                item.thumb_token.clone_from(&old.thumb_token);
                item.thumb_enc_key.clone_from(&old.thumb_enc_key);
                item.thumb_enc_idx.clone_from(&old.thumb_enc_idx);
            }
            if same_download(old, &item) {
                item.archive_failure.clone_from(&old.archive_failure);
            } else {
                item.archive_failure = None;
            }
            if item.width.is_none() {
                item.width = old.width;
            }
            if item.height.is_none() {
                item.height = old.height;
            }
            if item.duration_secs.is_none() {
                item.duration_secs = old.duration_secs;
            }
        }
        merged.push(item);
    }
    // Some later SNS records carry only a subset of the original album.
    merged.extend(existing.into_iter().enumerate().filter_map(|(i, old)| {
        (!used[i]
            && (old.local_path.is_some()
                || old.thumb_local_path.is_some()
                || old.source_local_path.is_some()))
        .then_some(old)
    }));
    merged
}

fn merge_likes(mut existing: Vec<String>, incoming: &[String]) -> Vec<String> {
    for like in incoming {
        if !like.is_empty() && !existing.contains(like) {
            existing.push(like.clone());
        }
    }
    existing
}

fn merge_comments(
    mut existing: Vec<MomentComment>,
    incoming: &[MomentComment],
) -> Vec<MomentComment> {
    for c in incoming {
        if let Some(found) = existing.iter_mut().find(|old| {
            (c.comment_id.is_some() && old.comment_id == c.comment_id)
                || (old.author_id == c.author_id && old.content == c.content)
        }) {
            if found.comment_id.is_none() {
                found.comment_id.clone_from(&c.comment_id);
            }
            if found.author_name.is_none() {
                found.author_name.clone_from(&c.author_name);
            }
            if found.reply_to_id.is_none() {
                found.reply_to_id.clone_from(&c.reply_to_id);
            }
            if found.reply_to_name.is_none() {
                found.reply_to_name.clone_from(&c.reply_to_name);
            }
            if found.timestamp_ms.is_none() {
                found.timestamp_ms = c.timestamp_ms;
            }
        } else {
            existing.push(c.clone());
        }
    }
    existing.sort_by_key(|c| c.timestamp_ms.unwrap_or(i64::MAX));
    existing
}

fn upsert_moments_tx(tx: &rusqlite::Transaction<'_>, moments: &[Moment]) -> Result<usize> {
    let mut select_existing = tx
        .prepare_cached(
            "SELECT content, media_json, likes_json, comments_json, meta_json \
             FROM unified_moments WHERE source = ?1 AND id = ?2",
        )
        .map_err(db_err)?;

    let mut stmt = tx
        .prepare_cached(
            "INSERT INTO unified_moments ( \
                 source, id, author_id, author_name, timestamp_ms, content, \
                 media_json, likes_json, comments_json, meta_json \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
             ON CONFLICT(source, id) DO UPDATE SET \
                 author_id = excluded.author_id, \
                 author_name = excluded.author_name, \
                 timestamp_ms = excluded.timestamp_ms, \
                 content = excluded.content, \
                 media_json = excluded.media_json, \
                 likes_json = excluded.likes_json, \
                 comments_json = excluded.comments_json, \
                 meta_json = excluded.meta_json",
        )
        .map_err(db_err)?;

    let batch_time = current_unix_ms();
    for m in moments {
        let existing_row: Option<(String, String, String, String, String)> = select_existing
            .query_row(rusqlite::params![m.source.as_str(), &m.id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .optional()
            .map_err(db_err)?;

        let (final_content, final_media, final_likes, final_comments, final_meta) =
            if let Some((old_content, old_media_s, old_likes_s, old_comments_s, old_meta_s)) =
                existing_row
            {
                let old_media: Vec<MediaRef> =
                    serde_json::from_str(&old_media_s).unwrap_or_default();
                let old_likes: Vec<String> = serde_json::from_str(&old_likes_s).unwrap_or_default();
                let old_comments: Vec<MomentComment> =
                    serde_json::from_str(&old_comments_s).unwrap_or_default();
                let old_meta: MomentMetaJson =
                    serde_json::from_str(&old_meta_s).unwrap_or_default();
                let new_meta = moment_to_meta(m);

                let content = if m.content.trim().is_empty() {
                    old_content
                } else {
                    m.content.clone()
                };
                let merged_media = merge_media_lists(old_media.clone(), &m.media);
                let added = merged_media.iter().any(|a| {
                    !old_media.iter().any(|b| {
                        same_moment_media(a, b) && (a.local_path.is_some() || same_download(a, b))
                    })
                });
                let merged_meta = MomentMetaJson {
                    archive_queued_at_ms: if added {
                        Some(batch_time)
                    } else {
                        old_meta.archive_queued_at_ms
                    },
                    author_avatar: new_meta.author_avatar.or(old_meta.author_avatar),
                    location: new_meta.location.or(old_meta.location),
                    link_title: new_meta.link_title.or(old_meta.link_title),
                    link_url: new_meta.link_url.or(old_meta.link_url),
                    // Preserve already-archived local link_thumb path when present
                    link_thumb: match (&old_meta.link_thumb, &new_meta.link_thumb) {
                        (Some(old), _) if !old.starts_with("http") => Some(old.clone()),
                        (_, Some(new)) => Some(new.clone()),
                        (Some(old), None) => Some(old.clone()),
                        (None, None) => None,
                    },
                    content_style: new_meta.content_style.or(old_meta.content_style),
                };
                (
                    content,
                    merged_media,
                    merge_likes(old_likes, &m.likes),
                    merge_comments(old_comments, &m.comments),
                    merged_meta,
                )
            } else {
                (
                    m.content.clone(),
                    m.media.clone(),
                    m.likes.clone(),
                    m.comments.clone(),
                    MomentMetaJson {
                        archive_queued_at_ms: Some(batch_time),
                        ..moment_to_meta(m)
                    },
                )
            };

        let media_json = serde_json::to_string(&final_media)?;
        let likes_json = serde_json::to_string(&final_likes)?;
        let comments_json = serde_json::to_string(&final_comments)?;
        let meta_json = serde_json::to_string(&final_meta)?;

        stmt.execute(rusqlite::params![
            m.source.as_str(),
            m.id,
            m.author_id,
            m.author_name,
            m.timestamp_ms,
            final_content,
            media_json,
            likes_json,
            comments_json,
            meta_json,
        ])
        .map_err(db_err)?;
    }

    Ok(moments.len())
}

impl IndexStore {
    /// Updates the archived `media_json` (and optional `link_thumb` in `meta_json`) for one
    /// moment after its media assets have been permanently archived to local disk.
    pub fn update_moment_archived_media(
        &self,
        source: SourceKind,
        moment_id: &str,
        media: &[MediaRef],
        link_thumb: Option<&str>,
    ) -> Result<()> {
        // A sync can refresh URLs, add photos or update comments while a download is
        // in flight. Apply paths to the latest row in a short, network-free transaction.
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(db_err)?;
        let (current, meta): (String, String) = tx
            .query_row(
                "SELECT media_json, meta_json FROM unified_moments WHERE source = ?1 AND id = ?2",
                rusqlite::params![source.as_str(), moment_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(db_err)?;
        let mut latest: Vec<MediaRef> = serde_json::from_str(&current)?;
        let mut used = vec![false; latest.len()];
        for saved in media {
            let Some(pos) = latest
                .iter()
                .enumerate()
                .position(|(i, item)| !used[i] && same_moment_media(saved, item))
            else {
                continue;
            };
            used[pos] = true;
            let item = &mut latest[pos];
            // Ignore a failure from a request that was superseded during sync.
            let current_download = same_download(saved, item);
            if current_download || (saved.local_path.is_some() && saved.archive_failure.is_none()) {
                item.archive_failure.clone_from(&saved.archive_failure);
            }
            if saved.sns_media_id.is_some() && item.sns_media_id.is_none() {
                item.sns_media_id.clone_from(&saved.sns_media_id);
            }
            if saved.cache_local_path.is_some() && saved.local_path == item.local_path {
                item.cache_local_path.clone_from(&saved.cache_local_path);
            }
            if current_download && saved.source_local_path.is_some() {
                item.source_local_path.clone_from(&saved.source_local_path);
            }
            if saved.local_path.is_some() {
                item.local_path.clone_from(&saved.local_path);
                item.size_bytes = saved.size_bytes.or(item.size_bytes);
            }
            if saved.thumb_local_path.is_some() {
                item.thumb_local_path.clone_from(&saved.thumb_local_path);
            }
        }
        let updated_meta = if let Some(thumb) = link_thumb {
            let mut value: serde_json::Value = serde_json::from_str(&meta)?;
            value["link_thumb"] = thumb.into();
            serde_json::to_string(&value)?
        } else {
            meta
        };
        tx.execute(
            "UPDATE unified_moments SET media_json = ?1, meta_json = ?2 WHERE source = ?3 AND id = ?4",
            rusqlite::params![serde_json::to_string(&latest)?, updated_meta, source.as_str(), moment_id],
        ).map_err(db_err)?;
        tx.commit().map_err(db_err)
    }

    /// Queries archived moments with optional author, keyword, year, and media-only filters.
    ///
    /// Safe on read-only connections and pre-`meta_json` archives.
    #[allow(clippy::too_many_arguments)]
    pub fn query_moments(
        &self,
        author: Option<&str>,
        keyword: Option<&str>,
        year: Option<i32>,
        media_only: bool,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<Moment>, usize, bool)> {
        self.query_moments_ordered(author, keyword, year, media_only, limit, offset, false)
    }

    /// Newly indexed media (including newly discovered old posts) precede backlog.
    pub fn archive_candidates(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<Moment>, usize, bool)> {
        self.query_moments_ordered(None, None, None, false, limit, offset, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn query_moments_ordered(
        &self,
        author: Option<&str>,
        keyword: Option<&str>,
        year: Option<i32>,
        media_only: bool,
        limit: usize,
        offset: usize,
        archive_order: bool,
    ) -> Result<(Vec<Moment>, usize, bool)> {
        let has_meta_col: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('unified_moments') WHERE name='meta_json')",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|v| v != 0)
            .unwrap_or(false);

        let mut clauses: Vec<String> = Vec::new();
        let mut params: Vec<Value> = Vec::new();
        if let Some(a) = author.map(str::trim).filter(|s| !s.is_empty()) {
            let pat = format!("%{}%", escape_like_pattern(a));
            params.push(Value::Text(pat.clone()));
            let p1 = params.len();
            params.push(Value::Text(pat));
            let p2 = params.len();
            clauses.push(format!(
                "(author_name LIKE ?{p1} ESCAPE '\\' OR author_id LIKE ?{p2} ESCAPE '\\')"
            ));
        }
        if let Some(k) = keyword.map(str::trim).filter(|s| !s.is_empty()) {
            let pat = format!("%{}%", escape_like_pattern(k));
            params.push(Value::Text(pat.clone()));
            let p1 = params.len();
            params.push(Value::Text(pat.clone()));
            let p2 = params.len();
            params.push(Value::Text(pat));
            let p3 = params.len();
            if has_meta_col {
                clauses.push(format!(
                    "(content LIKE ?{p1} ESCAPE '\\' OR comments_json LIKE ?{p2} ESCAPE '\\' OR (CASE WHEN json_valid(meta_json) THEN json_remove(meta_json, '$.archive_queued_at_ms') ELSE meta_json END) LIKE ?{p3} ESCAPE '\\')"
                ));
            } else {
                clauses.push(format!(
                    "(content LIKE ?{p1} ESCAPE '\\' OR comments_json LIKE ?{p2} ESCAPE '\\' OR author_name LIKE ?{p3} ESCAPE '\\')"
                ));
            }
        }
        if let Some(y) = year {
            let start = civil_year_start_utc_ms(y);
            let end = civil_year_start_utc_ms(y + 1);
            params.push(Value::Integer(start));
            let p1 = params.len();
            params.push(Value::Integer(end));
            let p2 = params.len();
            clauses.push(format!("(timestamp_ms >= ?{p1} AND timestamp_ms < ?{p2})"));
        }
        if media_only {
            clauses.push("media_json != '[]'".to_string());
        }

        let where_sql = build_where_clause(&clauses);
        let total: usize = self
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM unified_moments {where_sql}"),
                params_from_iter(params.iter()),
                |row| row.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as usize)
            .map_err(db_err)?;

        let fetch_limit = limit.saturating_add(1);
        let mut page_params = params;
        page_params.push(Value::Integer(usize_to_i64(fetch_limit)));
        let lim_idx = page_params.len();
        page_params.push(Value::Integer(usize_to_i64(offset)));
        let off_idx = page_params.len();

        let meta_expr = if has_meta_col { "meta_json" } else { "'{}'" };
        let priority = if archive_order && has_meta_col {
            "CASE WHEN json_valid(meta_json) THEN json_extract(meta_json, '$.archive_queued_at_ms') END DESC,"
        } else {
            ""
        };
        let sql = format!(
            "SELECT source, id, author_id, author_name, timestamp_ms, content, \
                    media_json, likes_json, comments_json, {meta_expr} \
             FROM unified_moments {where_sql} \
             ORDER BY {priority} timestamp_ms DESC, source, id \
             LIMIT ?{lim_idx} OFFSET ?{off_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(page_params.iter()), |row| {
                let src_s: String = row.get(0)?;
                let source = match src_s.as_str() {
                    "qqnt" => SourceKind::QqNt,
                    _ => SourceKind::WeChat,
                };
                let media_s: String = row.get(6)?;
                let likes_s: String = row.get(7)?;
                let comments_s: String = row.get(8)?;
                let meta_s: String = row.get(9)?;
                let media: Vec<MediaRef> = serde_json::from_str(&media_s).unwrap_or_default();
                let likes: Vec<String> = serde_json::from_str(&likes_s).unwrap_or_default();
                let comments: Vec<MomentComment> =
                    serde_json::from_str(&comments_s).unwrap_or_default();
                let meta: MomentMetaJson = serde_json::from_str(&meta_s).unwrap_or_default();
                Ok(Moment {
                    id: row.get(1)?,
                    source,
                    author_id: row.get(2)?,
                    author_name: row.get(3)?,
                    author_avatar: meta.author_avatar,
                    timestamp_ms: row.get(4)?,
                    content: row.get(5)?,
                    location: meta.location,
                    link_title: meta.link_title,
                    link_url: meta.link_url,
                    link_thumb: meta.link_thumb,
                    content_style: meta.content_style,
                    media,
                    likes,
                    comments,
                })
            })
            .map_err(db_err)?;

        let mut items = Vec::new();
        for row in rows {
            items.push(row.map_err(db_err)?);
        }
        let has_more = items.len() > limit;
        if has_more {
            items.truncate(limit);
        }
        Ok((items, total, has_more))
    }

    /// Reads a contact's stored avatar URL from `unified_contacts`.
    pub fn contact_avatar(&self, source: SourceKind, contact_id: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT avatar FROM unified_contacts WHERE source = ?1 AND id = ?2",
                rusqlite::params![source.as_str(), contact_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map(|opt| opt.flatten().filter(|s| !s.trim().is_empty()))
            .map_err(db_err)
    }
}

fn append_common_filters(
    query: &SearchQuery,
    where_clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
) {
    if let Some(source) = query.source {
        params.push(Value::Text(source.as_str().to_string()));
        where_clauses.push(format!("m.source = ?{}", params.len()));
    }
    if let Some(session_id) = &query.session_id {
        params.push(Value::Text(session_id.clone()));
        where_clauses.push(format!("m.session_id = ?{}", params.len()));
    }
    if let Some(start_ts) = query.start_ts_ms {
        params.push(Value::Integer(start_ts));
        where_clauses.push(format!("m.timestamp_ms >= ?{}", params.len()));
    }
    if let Some(end_ts) = query.end_ts_ms {
        params.push(Value::Integer(end_ts));
        where_clauses.push(format!("m.timestamp_ms <= ?{}", params.len()));
    }
    if !query.kinds.is_empty() {
        let mut placeholders = Vec::with_capacity(query.kinds.len());
        for kind in &query.kinds {
            params.push(Value::Text(message_kind_to_str(*kind).to_string()));
            placeholders.push(format!("?{}", params.len()));
        }
        where_clauses.push(format!("m.kind IN ({})", placeholders.join(", ")));
    }
}

fn build_where_clause(clauses: &[String]) -> String {
    if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    }
}

fn build_fts5_match_expr(terms: &[&str]) -> String {
    terms
        .iter()
        .map(|term| {
            let escaped = term.replace('"', "\"\"");
            format!("\"{escaped}\"")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn escape_like_pattern(term: &str) -> String {
    let mut out = String::with_capacity(term.len());
    for ch in term.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn build_highlight_snippet(content: &str, terms: &[&str]) -> String {
    for term in terms {
        if term.is_empty() {
            continue;
        }
        if let Some(pos) = content.find(term) {
            let end = pos + term.len();
            return format!(
                "{}<em>{}</em>{}",
                &content[..pos],
                &content[pos..end],
                &content[end..]
            );
        }
        let lower_content = content.to_lowercase();
        let lower_term = term.to_lowercase();
        if let Some(pos) = lower_content.find(&lower_term) {
            let end = pos + lower_term.len();
            if content.is_char_boundary(pos) && content.is_char_boundary(end) {
                return format!(
                    "{}<em>{}</em>{}",
                    &content[..pos],
                    &content[pos..end],
                    &content[end..]
                );
            }
        }
    }
    content.to_string()
}

fn row_to_message(row: &Row<'_>) -> rusqlite::Result<Message> {
    let source_str: String = row.get(0)?;
    let kind_str: String = row.get(3)?;
    let is_self_int: i64 = row.get(5)?;
    let media_json: Option<String> = row.get(9)?;

    let source = str_to_source_kind(&source_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("unknown source kind: {source_str}").into(),
        )
    })?;
    let kind = str_to_message_kind(&kind_str);
    let media: Option<MediaRef> = match media_json {
        Some(raw) => Some(serde_json::from_str(&raw).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(9, rusqlite::types::Type::Text, Box::new(e))
        })?),
        None => None,
    };

    Ok(Message {
        source,
        id: row.get(1)?,
        session_id: row.get(2)?,
        kind,
        timestamp_ms: row.get(4)?,
        is_self: is_self_int != 0,
        sender_id: row.get(6)?,
        sender_name: row.get(7)?,
        content: row.get(8)?,
        media,
        raw_type: row.get(10)?,
    })
}

fn str_to_source_kind(s: &str) -> Option<SourceKind> {
    match s {
        "wechat" => Some(SourceKind::WeChat),
        "qqnt" => Some(SourceKind::QqNt),
        _ => None,
    }
}

fn session_kind_to_str(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Direct => "direct",
        SessionKind::Group => "group",
        SessionKind::Official => "official",
        SessionKind::System => "system",
    }
}

fn message_kind_to_str(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Text => "text",
        MessageKind::Image => "image",
        MessageKind::Voice => "voice",
        MessageKind::Video => "video",
        MessageKind::File => "file",
        MessageKind::Emoticon => "emoticon",
        MessageKind::System => "system",
        MessageKind::Quote => "quote",
        MessageKind::Forward => "forward",
        MessageKind::Unknown => "unknown",
    }
}

fn str_to_message_kind(s: &str) -> MessageKind {
    match s {
        "text" => MessageKind::Text,
        "image" => MessageKind::Image,
        "voice" => MessageKind::Voice,
        "video" => MessageKind::Video,
        "file" => MessageKind::File,
        "emoticon" => MessageKind::Emoticon,
        "system" => MessageKind::System,
        "quote" => MessageKind::Quote,
        "forward" => MessageKind::Forward,
        _ => MessageKind::Unknown,
    }
}

fn civil_year_start_utc_ms(year: i32) -> i64 {
    // Howard Hinnant's civil-from-days formula for YYYY-01-01 00:00:00 UTC.
    let y = i64::from(year) - 1; // Jan is treated as month 13 of previous year
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * 10 + 2) / 5; // Jan 1 -> m' = 10, d = 1 => doy = 306
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_since_epoch = era * 146_097 + doe - 719_468;
    days_since_epoch.saturating_mul(86_400_000)
}

fn current_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn usize_to_i64(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn u64_to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod paging_tests {
    use super::*;

    #[test]
    fn cursor_and_search_context_order_identical_timestamps_by_id() {
        let store = IndexStore::open_in_memory().unwrap();
        for (source, session, id, timestamp) in [
            ("wechat", "s", "z-old", 99),
            ("wechat", "s", "c", 100),
            ("wechat", "s", "a", 100),
            ("wechat", "s", "d", 100),
            ("wechat", "s", "b", 100),
            ("wechat", "s", "e", 100),
            ("wechat", "other", "00-other", 100),
            ("qqnt", "s", "00-qq", 100),
            ("wechat", "s", "a-new", 101),
        ] {
            store
                .connection()
                .execute(
                    "INSERT INTO unified_messages
                    (source, session_id, id, timestamp_ms, kind, sender_id, sender_name, content)
                 VALUES (?1, ?2, ?3, ?4, 'text', 'sender', 'Sender', 'fixture')",
                    rusqlite::params![source, session, id, timestamp],
                )
                .unwrap();
        }

        let context = store
            .messages_around(SourceKind::WeChat, "s", "c", 1, 1)
            .unwrap();
        let ids: Vec<_> = context.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "d"]);

        let oldest = &context[0];
        let page = store
            .messages_before(SourceKind::WeChat, "s", oldest.timestamp_ms, &oldest.id, 2)
            .unwrap();
        let ids: Vec<_> = page.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["z-old", "a"]);
        assert!(
            store
                .messages_before(SourceKind::WeChat, "s", 99, "z-old", 2)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn freshness_tracks_platforms_independently_and_preserves_last_success_on_failure() {
        let store = IndexStore::open_in_memory().unwrap();
        let initial = store.source_freshness().unwrap();
        assert_eq!(initial.len(), 2);
        assert_eq!(initial[0].source, SourceKind::WeChat);
        assert_eq!(initial[0].last_status, "never");
        assert_eq!(initial[1].source, SourceKind::QqNt);
        assert_eq!(initial[1].last_status, "never");

        // Record a WeChat failure without touching QQ NT.
        store
            .record_sync_failure(SourceKind::WeChat, "wechat dir offline")
            .unwrap();
        let after_fail = store.source_freshness().unwrap();
        assert_eq!(after_fail[0].last_status, "failed");
        assert_eq!(
            after_fail[0].last_error.as_deref(),
            Some("wechat dir offline")
        );
        assert!(after_fail[0].last_success_at_ms.is_none());
        assert_eq!(after_fail[1].last_status, "never");

        // Simulate successful WeChat sync metadata, then a later failure: last_success_at_ms must remain.
        store
            .connection()
            .execute(
                "UPDATE sync_metadata SET last_success_at_ms = 1700000000000, last_status = 'ok', last_error = NULL WHERE source = 'wechat'",
                [],
            )
            .unwrap();
        store
            .record_sync_failure(SourceKind::WeChat, "key expired")
            .unwrap();
        let after_second_fail = store.source_freshness().unwrap();
        assert_eq!(after_second_fail[0].last_status, "failed");
        assert_eq!(
            after_second_fail[0].last_success_at_ms,
            Some(1_700_000_000_000)
        );
        assert_eq!(
            after_second_fail[0].last_error.as_deref(),
            Some("key expired")
        );
        assert_eq!(after_second_fail[1].last_status, "never");
    }
}
