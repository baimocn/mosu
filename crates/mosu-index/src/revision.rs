//! Cheap, durable data-revision fingerprint for the unified chat index.
//!
//! Continuous conversations must not silently reuse statistical conclusions after the
//! underlying messages change (an incremental sync, a rebuild, or a direct import). The
//! fingerprint is derived from row counts and ordering metadata that change whenever a
//! message is inserted or removed, so it is stable while the data is untouched and
//! different once it changes. It is intentionally cheap and read-only.

use std::path::Path;

use mosu_model::Result;
use rusqlite::{Connection, OpenFlags};

/// Computes a stable fingerprint of the current chat-index contents.
///
/// Returns an empty string when the index does not exist yet, so callers can treat a
/// missing index as "no data revision" without failing the turn.
pub fn data_revision(path: impl AsRef<Path>) -> Result<String> {
    let path = path.as_ref();
    if !path.exists() {
        return Ok(String::new());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(db_err)?;
    revision_of(&conn)
}

/// Fingerprints an already-open connection. Used by tests that insert synthetic rows.
pub fn revision_of(conn: &Connection) -> Result<String> {
    let (count, max_rowid, min_rowid, max_ts): (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(MAX(rowid), 0), COALESCE(MIN(rowid), 0), \
             COALESCE(MAX(timestamp_ms), 0) FROM unified_messages",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(db_err)?;
    Ok(format!("{count}:{min_rowid}:{max_rowid}:{max_ts}"))
}

fn db_err(error: rusqlite::Error) -> mosu_model::MosuError {
    mosu_model::MosuError::Database(error.to_string())
}
