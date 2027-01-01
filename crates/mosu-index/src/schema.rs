//! SQLite schema initialization and FTS5 virtual table setup for `mosu-index`.

use std::path::Path;

use mosu_model::{MosuError, Result};
use rusqlite::Connection;

/// Current schema version stored in SQLite `PRAGMA user_version`.
pub const SCHEMA_VERSION: i32 = 1;

/// SQL DDL statements creating unified cross-platform tables, indexes,
/// FTS5 virtual table (`messages_fts`), and synchronization triggers.
pub const INIT_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS unified_contacts (
    source   TEXT NOT NULL,
    id       TEXT NOT NULL,
    nickname TEXT NOT NULL,
    remark   TEXT,
    alias    TEXT,
    avatar   TEXT,
    is_group INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source, id)
);

CREATE TABLE IF NOT EXISTS unified_sessions (
    source               TEXT NOT NULL,
    id                   TEXT NOT NULL,
    kind                 TEXT NOT NULL,
    title                TEXT NOT NULL,
    last_message_ts_ms   INTEGER,
    last_message_preview TEXT,
    message_count        INTEGER NOT NULL DEFAULT 0,
    unread_count         INTEGER NOT NULL DEFAULT 0,
    is_pinned            INTEGER NOT NULL DEFAULT 0,
    is_muted             INTEGER NOT NULL DEFAULT 0,
    avatar               TEXT,
    PRIMARY KEY (source, id)
);

CREATE TABLE IF NOT EXISTS unified_messages (
    source       TEXT NOT NULL,
    id           TEXT NOT NULL,
    session_id   TEXT NOT NULL,
    kind         TEXT NOT NULL,
    timestamp_ms INTEGER NOT NULL,
    is_self      INTEGER NOT NULL DEFAULT 0,
    sender_id    TEXT NOT NULL,
    sender_name  TEXT NOT NULL,
    content      TEXT NOT NULL,
    media_json   TEXT,
    raw_type     INTEGER NOT NULL DEFAULT 0,
    UNIQUE (source, id)
);

CREATE INDEX IF NOT EXISTS idx_unified_messages_session_ts
    ON unified_messages (source, session_id, timestamp_ms);

CREATE INDEX IF NOT EXISTS idx_unified_messages_ts
    ON unified_messages (timestamp_ms);

CREATE INDEX IF NOT EXISTS idx_unified_messages_kind
    ON unified_messages (kind);

CREATE TABLE IF NOT EXISTS unified_moments (
    source        TEXT NOT NULL,
    id            TEXT NOT NULL,
    author_id     TEXT NOT NULL,
    author_name   TEXT NOT NULL,
    timestamp_ms  INTEGER NOT NULL,
    content       TEXT NOT NULL,
    media_json    TEXT NOT NULL DEFAULT '[]',
    likes_json    TEXT NOT NULL DEFAULT '[]',
    comments_json TEXT NOT NULL DEFAULT '[]',
    meta_json     TEXT NOT NULL DEFAULT '{}',
    PRIMARY KEY (source, id)
);

CREATE INDEX IF NOT EXISTS idx_unified_moments_ts
    ON unified_moments (timestamp_ms);

CREATE TABLE IF NOT EXISTS sync_metadata (
    source               TEXT PRIMARY KEY,
    last_attempt_at_ms   INTEGER,
    last_success_at_ms   INTEGER,
    last_status          TEXT NOT NULL DEFAULT 'never',
    last_error           TEXT,
    last_messages_synced INTEGER NOT NULL DEFAULT 0,
    last_sessions_synced INTEGER NOT NULL DEFAULT 0,
    last_newest_msg_ms   INTEGER,
    is_full_sync         INTEGER NOT NULL DEFAULT 0
);

CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    content,
    sender_name,
    content='unified_messages',
    content_rowid='rowid',
    tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS unified_messages_ai AFTER INSERT ON unified_messages BEGIN
    INSERT INTO messages_fts(rowid, content, sender_name)
    VALUES (new.rowid, new.content, new.sender_name);
END;

CREATE TRIGGER IF NOT EXISTS unified_messages_ad AFTER DELETE ON unified_messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content, sender_name)
    VALUES ('delete', old.rowid, old.content, old.sender_name);
END;

CREATE TRIGGER IF NOT EXISTS unified_messages_au AFTER UPDATE ON unified_messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content, sender_name)
    VALUES ('delete', old.rowid, old.content, old.sender_name);
    INSERT INTO messages_fts(rowid, content, sender_name)
    VALUES (new.rowid, new.content, new.sender_name);
END;
"#;

/// Opens a SQLite database at `path` (or in-memory when `path` is `":memory:"`)
/// and initializes the unified index schema.
pub fn open_and_init(path: impl AsRef<Path>) -> Result<Connection> {
    let path = path.as_ref();
    let is_memory = path == Path::new(":memory:");

    let conn = if is_memory {
        Connection::open_in_memory().map_err(db_err)?
    } else {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        Connection::open(path).map_err(db_err)?
    };

    if !is_memory {
        // WAL mode allows concurrent read-only sandbox connections alongside ingestion.
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
    }

    init_schema(&conn)?;
    Ok(conn)
}

/// Initializes all unified tables, indexes, FTS5 virtual tables, and triggers
/// on an existing SQLite connection.
pub fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(INIT_SCHEMA_SQL).map_err(db_err)?;
    // Additive migration for pre-existing archives lacking `unified_moments.meta_json`.
    let has_meta_json: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('unified_moments') WHERE name='meta_json')",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .unwrap_or(false);
    if !has_meta_json {
        conn.execute(
            "ALTER TABLE unified_moments ADD COLUMN meta_json TEXT NOT NULL DEFAULT '{}'",
            [],
        )
        .map_err(db_err)?;
    }
    conn.execute_batch(include_str!("moment_history.sql"))
        .map_err(db_err)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(db_err)?;
    Ok(())
}

pub(crate) fn db_err(err: rusqlite::Error) -> MosuError {
    MosuError::Database(err.to_string())
}
