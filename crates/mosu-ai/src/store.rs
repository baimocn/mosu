//! Local-only AI metadata store. Chat indexes remain immutable and separate.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// A memory extracted by the Agent but not yet approved for long-term reuse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCandidate {
    pub id: i64,
    pub thread_id: String,
    pub content: String,
    pub source: String,
    pub created_at_ms: i64,
    pub approved: bool,
}

/// Outbound action audit record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionAuditRecord {
    pub id: i64,
    pub action_kind: String,
    pub channel: String,
    pub target: String,
    pub preview: String,
    pub outcome: String,
    pub created_at_ms: i64,
}

/// `~/.mosu/ai.db` with memory candidates and irreversible-action audit records.
pub struct AiStore {
    conn: Connection,
}

impl AiStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS memory_candidates (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                thread_id TEXT NOT NULL,
                content TEXT NOT NULL,
                source TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                approved INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS memories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                content TEXT NOT NULL,
                source TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS action_audit (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                action_kind TEXT NOT NULL,
                channel TEXT NOT NULL,
                target TEXT NOT NULL,
                preview TEXT NOT NULL,
                outcome TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            "#,
        )?;
        Ok(Self { conn })
    }

    pub fn add_memory_candidate(
        &self,
        thread_id: &str,
        content: &str,
        source: &str,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO memory_candidates(thread_id, content, source, created_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![thread_id, content, source, now_ms()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_memory_candidates(&self, include_approved: bool) -> Result<Vec<MemoryCandidate>> {
        let sql = if include_approved {
            "SELECT id, thread_id, content, source, created_at_ms, approved FROM memory_candidates ORDER BY id DESC"
        } else {
            "SELECT id, thread_id, content, source, created_at_ms, approved FROM memory_candidates WHERE approved = 0 ORDER BY id DESC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| {
            Ok(MemoryCandidate {
                id: row.get(0)?,
                thread_id: row.get(1)?,
                content: row.get(2)?,
                source: row.get(3)?,
                created_at_ms: row.get(4)?,
                approved: row.get::<_, i64>(5)? != 0,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub fn approve_memory(&self, id: i64) -> Result<()> {
        let candidate = self.conn.query_row(
            "SELECT content, source FROM memory_candidates WHERE id = ?1",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO memories(content, source, created_at_ms) VALUES (?1, ?2, ?3)",
            params![candidate.0, candidate.1, now_ms()],
        )?;
        tx.execute(
            "UPDATE memory_candidates SET approved = 1 WHERE id = ?1",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_memory_candidate(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM memory_candidates WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn clear_memories(&self) -> Result<()> {
        self.conn
            .execute_batch("DELETE FROM memories; DELETE FROM memory_candidates;")?;
        Ok(())
    }

    pub fn record_action(
        &self,
        action_kind: &str,
        channel: &str,
        target: &str,
        preview: &str,
        outcome: &str,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO action_audit(action_kind, channel, target, preview, outcome, created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![action_kind, channel, target, preview, outcome, now_ms()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_actions(&self, limit: usize) -> Result<Vec<ActionAuditRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, action_kind, channel, target, preview, outcome, created_at_ms FROM action_audit ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            Ok(ActionAuditRecord {
                id: row.get(0)?,
                action_kind: row.get(1)?,
                channel: row.get(2)?,
                target: row.get(3)?,
                preview: row.get(4)?,
                outcome: row.get(5)?,
                created_at_ms: row.get(6)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_requires_approval_and_actions_are_audited() {
        let path = std::env::temp_dir().join(format!(
            "mosu_ai_store_{}_{}.db",
            std::process::id(),
            now_ms()
        ));
        let store = AiStore::open(&path).unwrap();
        let id = store
            .add_memory_candidate("t1", "用户偏好简短回复", "agent")
            .unwrap();
        assert_eq!(store.list_memory_candidates(false).unwrap().len(), 1);
        store.approve_memory(id).unwrap();
        assert!(store.list_memory_candidates(false).unwrap().is_empty());
        assert_eq!(store.list_memory_candidates(true).unwrap().len(), 1);
        store
            .record_action("send_text", "onebot", "private:1", "hello", "ok")
            .unwrap();
        assert_eq!(store.list_actions(10).unwrap().len(), 1);
        let _ = std::fs::remove_file(path);
    }
}
