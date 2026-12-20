//! Ingestion pipeline (`IndexStore`) and cross-platform FTS5 + LIKE search.

use std::path::{Path, PathBuf};

use mosu_model::{
    ChatDataSource, Contact, MediaRef, Message, MessageKind, MessageQuery, Moment, MosuError,
    Result, SearchHit, SearchQuery, SearchResult, Session, SessionKind, SourceKind,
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
        if sessions.is_empty() {
            let mut msg_offset = 0usize;
            loop {
                let query = MessageQuery::default()
                    .with_source(source_kind)
                    .with_time_range(since_ts_ms, None)
                    .with_pagination(INGEST_BATCH_SIZE, msg_offset);
                let batch = source.query_messages(&query)?;
                let batch_len = batch.len();
                messages.extend(batch);
                if batch_len < INGEST_BATCH_SIZE {
                    break;
                }
                msg_offset += batch_len;
            }
        } else {
            for sess in &sessions {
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

fn upsert_moments_tx(tx: &rusqlite::Transaction<'_>, moments: &[Moment]) -> Result<usize> {
    let mut stmt = tx
        .prepare_cached(
            "INSERT INTO unified_moments ( \
                 source, id, author_id, author_name, timestamp_ms, content, \
                 media_json, likes_json, comments_json \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT(source, id) DO UPDATE SET \
                 author_id = excluded.author_id, \
                 author_name = excluded.author_name, \
                 timestamp_ms = excluded.timestamp_ms, \
                 content = excluded.content, \
                 media_json = excluded.media_json, \
                 likes_json = excluded.likes_json, \
                 comments_json = excluded.comments_json",
        )
        .map_err(db_err)?;

    for m in moments {
        let media_json = serde_json::to_string(&m.media)?;
        let likes_json = serde_json::to_string(&m.likes)?;
        let comments_json = serde_json::to_string(&m.comments)?;

        stmt.execute(rusqlite::params![
            m.source.as_str(),
            m.id,
            m.author_id,
            m.author_name,
            m.timestamp_ms,
            m.content,
            media_json,
            likes_json,
            comments_json,
        ])
        .map_err(db_err)?;
    }

    Ok(moments.len())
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
}
