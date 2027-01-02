//! Local-only AI metadata store. Chat indexes remain immutable and separate.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("conversation or turn conflict: {0}")]
    Conflict(String),
    #[error("conversation or turn not found: {0}")]
    NotFound(String),
    #[error("database schema version {0} is newer than this application supports")]
    UnsupportedSchemaVersion(i64),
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

/// Explicit retrieval boundaries for a conversation. Both chat reference fields
/// must be present together so equal session IDs from different sources cannot mix.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub source: Option<String>,
    pub session_id: Option<String>,
    pub start_at_ms: Option<i64>,
    pub end_at_ms: Option<i64>,
    pub time_zone: Option<String>,
    #[serde(default)]
    pub restrictions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub scope: Scope,
    pub draft: String,
    #[serde(default)]
    pub archived_at_ms: Option<i64>,
    #[serde(default)]
    pub pinned_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    InProgress,
    Completed,
    Stopped,
    Failed,
    Interrupted,
}

impl TurnStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "in_progress" => Some(Self::InProgress),
            "completed" => Some(Self::Completed),
            "stopped" => Some(Self::Stopped),
            "failed" => Some(Self::Failed),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }

    fn is_terminal(self) -> bool {
        self != Self::InProgress
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    pub conversation_id: String,
    pub sequence: i64,
    pub user_text: String,
    pub assistant_text: String,
    pub status: TurnStatus,
    pub run_id: Option<String>,
    pub generation: u64,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    /// User-facing notices produced while this turn ran (e.g. context degradation).
    /// Persisted per turn so the notice survives completion, conversation switches
    /// and a full restart rather than being overwritten by a transient status line.
    #[serde(default)]
    pub context_notices: Vec<String>,
}

/// One classified facet of a persisted conversation-summary entry. This keeps
/// user-supplied constraints, model-generated inferences and original/statistical
/// evidence distinct so a compressed history cannot silently promote a guess to a
/// verified fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SummaryFacet {
    /// A constraint or request the user stated explicitly.
    UserConstraint,
    /// A prior model conclusion that has NOT been re-verified against evidence.
    ModelInference,
    /// A reference to original or statistically computed evidence (e.g. `ev_*`).
    OriginalEvidence,
}

/// One durable summary line anchored to the original turn it was compressed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryEntry {
    pub turn_id: String,
    pub sequence: i64,
    pub facet: SummaryFacet,
    pub text: String,
    #[serde(default)]
    pub evidence_ids: Vec<String>,
}

/// Persisted compressed representation of a conversation prefix. Every entry keeps
/// its originating `turn_id` so the full original turn can be retrieved on demand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub conversation_id: String,
    /// Highest turn sequence covered by this summary, or `0` when empty.
    pub through_sequence: i64,
    pub updated_at_ms: i64,
    /// Revision of the underlying chat index at the moment this summary's conclusions
    /// were formed. A later turn compares it with the current revision; if they differ
    /// the prior statistical conclusions are stale and must be re-derived.
    #[serde(default)]
    pub data_revision: String,
    #[serde(default)]
    pub entries: Vec<SummaryEntry>,
}

/// Lifecycle of a persistent, multi-step analysis task. Distinct from a single
/// ReAct run: one task can span several ordered steps and survive stop/failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Running,
    Stopped,
    Failed,
    Completed,
    Interrupted,
}

impl TaskStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
        }
    }

    /// Terminal states can be resumed; `Pending`/`Running` are still owned by an executor.
    #[must_use]
    pub fn is_resumable(self) -> bool {
        matches!(self, Self::Stopped | Self::Failed | Self::Interrupted)
    }
}

impl std::str::FromStr for TaskStatus {
    type Err = StoreError;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "stopped" => Ok(Self::Stopped),
            "failed" => Ok(Self::Failed),
            "completed" => Ok(Self::Completed),
            "interrupted" => Ok(Self::Interrupted),
            other => Err(StoreError::InvalidInput(format!(
                "unknown task status: {other}"
            ))),
        }
    }
}

/// Per-step status surfaced as done / doing / to-do (and failure) to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStepStatus {
    Todo,
    Doing,
    Done,
    Failed,
    Skipped,
}

/// Whether a step does read-only work or composes the final deliverable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStepKind {
    Work,
    Synthesis,
}

/// How the plan was produced. `Simple` goals run directly without forced planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskPlanSource {
    Simple,
    Planned,
}

/// One ordered unit of a task. `result`/`evidence_ids` are only populated after the
/// step genuinely completed, so a done step is never fabricated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskStep {
    pub id: String,
    pub index: i64,
    pub kind: TaskStepKind,
    pub title: String,
    pub question: String,
    pub status: TaskStepStatus,
    #[serde(default)]
    pub evidence_ids: Vec<String>,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub started_at_ms: Option<i64>,
    #[serde(default)]
    pub finished_at_ms: Option<i64>,
}

/// A confirmable resume boundary: the durable record that a specific set of steps
/// completed under a specific scope and data revision. Resume only trusts done steps
/// whose checkpoint still matches the current boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCheckpoint {
    pub id: String,
    /// Index of the just-finished step, or `-1` for the plan baseline.
    pub after_step_index: i64,
    #[serde(default)]
    pub completed_step_ids: Vec<String>,
    #[serde(default)]
    pub evidence_ids: Vec<String>,
    pub scope: Scope,
    #[serde(default)]
    pub data_revision: String,
    #[serde(default)]
    pub note: String,
    pub created_at_ms: i64,
}

/// Durable task state around one goal. Keyed by `id` (the owning turn ID) so a retry
/// generation can resume the same task instead of starting over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    pub conversation_id: String,
    pub turn_id: String,
    pub generation: u64,
    pub goal: String,
    pub status: TaskStatus,
    pub plan_source: TaskPlanSource,
    #[serde(default)]
    pub steps: Vec<TaskStep>,
    #[serde(default)]
    pub checkpoints: Vec<TaskCheckpoint>,
    #[serde(default)]
    pub delivery: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// Scope/revision the task was created under, used when no step checkpoint exists yet.
    #[serde(default)]
    pub base_scope: Scope,
    #[serde(default)]
    pub base_data_revision: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// One durable stream update. `event_id` makes transport retries idempotent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionUpdate {
    pub event_id: String,
    pub conversation_id: String,
    pub turn_id: String,
    pub generation: u64,
    pub run_id: Option<String>,
    pub event: ExecutionEvent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ExecutionEvent {
    AssistantText(String),
    /// Replace streamed deltas with the authoritative final UI text.
    AssistantTextSnapshot(String),
    Complete,
    Stop,
    Fail(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionOutcome {
    Applied,
    Duplicate,
    StaleGeneration,
    TurnTerminal,
}

// user_version is the minimum compatible reader. alpha.8 uses explicit column
// lists, so a nullable archive timestamp needs no new reader. Version 5 was
// used by Neon. Reserve 6+ for future breaking migrations.
const COMPATIBLE_READER: i64 = 4;
const NEON_ARCHIVE_VERSION: i64 = 5;
const CONVERSATION_COLUMNS: &str =
    "id, title, created_at_ms, updated_at_ms, scope_json, draft, archived_at_ms, pinned_at_ms";
const TURN_COLUMNS: &str = "id, conversation_id, sequence, user_text, assistant_text, status, \
     run_id, generation, error, created_at_ms, updated_at_ms, context_notices";

/// `~/.mosu/ai.db` with memory candidates and irreversible-action audit records.
pub struct AiStore {
    conn: Connection,
}

fn check_reader_compatibility(conn: &Connection) -> Result<i64> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    match version {
        0..=COMPATIBLE_READER => Ok(version),
        NEON_ARCHIVE_VERSION => {
            // Only normalize Neon's additive schema (or with additive nullable pinned_at_ms),
            // never an arbitrary v5.
            let compatible: bool = conn.query_row(
                r#"SELECT
                    (
                        (count(*) = 7
                            AND sum(name = 'pinned_at_ms') = 0)
                        OR
                        (count(*) = 8
                            AND sum(name = 'pinned_at_ms' AND upper(type) = 'INTEGER'
                                AND "notnull" = 0 AND dflt_value IS NULL AND pk = 0 AND hidden = 0) = 1)
                    )
                    AND sum(name IN ('id','title','created_at_ms','updated_at_ms','scope_json','draft')) = 6
                    AND sum(name = 'archived_at_ms' AND upper(type) = 'INTEGER'
                        AND "notnull" = 0 AND dflt_value IS NULL AND pk = 0 AND hidden = 0) = 1
                    AND (SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN
                        ('turns','conversation_summaries','tasks','execution_events',
                         'memory_candidates','memories','action_audit')) = 7
                   FROM pragma_table_xinfo('conversations')"#,
                [],
                |row| row.get(0),
            )?;
            if !compatible {
                return Err(StoreError::UnsupportedSchemaVersion(version));
            }
            Ok(version)
        }
        _ => Err(StoreError::UnsupportedSchemaVersion(version)),
    }
}

impl AiStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)?;
        // Reject unknown databases before changing even their journal mode.
        check_reader_compatibility(&conn)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version = check_reader_compatibility(&tx)?;
        tx.execute_batch(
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
            CREATE TABLE IF NOT EXISTS conversations (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                scope_json TEXT NOT NULL,
                draft TEXT NOT NULL DEFAULT '',
                archived_at_ms INTEGER,
                pinned_at_ms INTEGER
            );
            CREATE TABLE IF NOT EXISTS turns (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                sequence INTEGER NOT NULL,
                user_text TEXT NOT NULL,
                assistant_text TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL,
                run_id TEXT,
                generation INTEGER NOT NULL DEFAULT 0,
                error TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                context_notices TEXT NOT NULL DEFAULT '[]',
                UNIQUE(conversation_id, sequence)
            );
            CREATE INDEX IF NOT EXISTS turns_conversation_order
                ON turns(conversation_id, sequence);
            CREATE TABLE IF NOT EXISTS execution_events (
                event_id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
                generation INTEGER NOT NULL,
                update_json TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS conversation_summaries (
                conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
                through_sequence INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                data_revision TEXT NOT NULL DEFAULT '',
                summary_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS tasks (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                turn_id TEXT NOT NULL,
                generation INTEGER NOT NULL,
                goal TEXT NOT NULL,
                status TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                task_json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS tasks_conversation_order
                ON tasks(conversation_id, updated_at_ms);
            "#,
        )?;
        // Additive migrations for databases created before these columns existed.
        ensure_column(
            &tx,
            "turns",
            "context_notices",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        ensure_column(
            &tx,
            "conversation_summaries",
            "data_revision",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column(&tx, "conversations", "archived_at_ms", "INTEGER")?;
        ensure_column(&tx, "conversations", "pinned_at_ms", "INTEGER")?;
        if version != COMPATIBLE_READER {
            tx.pragma_update(None, "user_version", COMPATIBLE_READER)?;
        }
        tx.commit()?;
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

    /// Creates a conversation, or returns the existing one for an idempotent retry.
    pub fn create_conversation(&self, id: &str, title: &str) -> Result<Conversation> {
        require_nonempty(id, "conversation ID")?;
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO conversations(id, title, created_at_ms, updated_at_ms, scope_json, draft) \
             VALUES (?1, ?2, ?3, ?3, ?4, '') ON CONFLICT(id) DO NOTHING",
            params![id, title, now, serde_json::to_string(&Scope::default())?],
        )?;
        self.get_conversation(id)?
            .ok_or_else(|| StoreError::NotFound(id.to_owned()))
    }

    pub fn get_conversation(&self, id: &str) -> Result<Option<Conversation>> {
        self.conn
            .query_row(
                &format!("SELECT {CONVERSATION_COLUMNS} FROM conversations WHERE id = ?1"),
                [id],
                conversation_from_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_conversations(&self) -> Result<Vec<Conversation>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CONVERSATION_COLUMNS} FROM conversations \
             ORDER BY pinned_at_ms IS NULL ASC, pinned_at_ms DESC, updated_at_ms DESC, id"
        ))?;
        let rows = stmt.query_map([], conversation_from_row)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    /// Updates the navigation title without changing the conversation history.
    pub fn set_title(&self, conversation_id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(StoreError::InvalidInput(
                "conversation title cannot be empty".to_string(),
            ));
        }
        let changed = self.conn.execute(
            "UPDATE conversations SET title = ?2, updated_at_ms = ?3 WHERE id = ?1",
            params![conversation_id, title, now_ms()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(format!(
                "conversation not found: {conversation_id}"
            )));
        }
        Ok(())
    }

    /// Updates only this conversation's draft, leaving scope and turns untouched.
    pub fn set_draft(&self, conversation_id: &str, draft: &str) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE conversations SET draft = ?2, updated_at_ms = ?3 WHERE id = ?1",
            params![conversation_id, draft, now_ms()],
        )?;
        ensure_conversation_changed(changed, conversation_id)
    }

    /// Updates only this conversation's explicit retrieval scope.
    pub fn set_scope(&self, conversation_id: &str, scope: &Scope) -> Result<()> {
        validate_scope(scope)?;
        let changed = self.conn.execute(
            "UPDATE conversations SET scope_json = ?2, updated_at_ms = ?3 WHERE id = ?1",
            params![conversation_id, serde_json::to_string(scope)?, now_ms()],
        )?;
        ensure_conversation_changed(changed, conversation_id)
    }

    /// Archives or unarchives a conversation without disturbing its turn history.
    pub fn set_archived(&self, conversation_id: &str, archived: bool) -> Result<Conversation> {
        let archived_at_ms = if archived { Some(now_ms()) } else { None };
        let changed = self.conn.execute(
            "UPDATE conversations SET archived_at_ms = ?2 WHERE id = ?1",
            params![conversation_id, archived_at_ms],
        )?;
        ensure_conversation_changed(changed, conversation_id)?;
        self.get_conversation(conversation_id)?.ok_or_else(|| {
            StoreError::NotFound(format!("conversation not found: {conversation_id}"))
        })
    }

    /// Pins or unpins a conversation without disturbing its turn history or updated time.
    pub fn set_pinned(&self, conversation_id: &str, pinned: bool) -> Result<Conversation> {
        let pinned_at_ms = if pinned { Some(now_ms()) } else { None };
        let changed = self.conn.execute(
            "UPDATE conversations SET pinned_at_ms = ?2 WHERE id = ?1",
            params![conversation_id, pinned_at_ms],
        )?;
        ensure_conversation_changed(changed, conversation_id)?;
        self.get_conversation(conversation_id)?.ok_or_else(|| {
            StoreError::NotFound(format!("conversation not found: {conversation_id}"))
        })
    }

    /// Permanently deletes a conversation along with all dependent turns, events, summaries, and tasks.
    pub fn delete_conversation(&self, conversation_id: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM tasks WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        tx.execute(
            "DELETE FROM execution_events WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        tx.execute(
            "DELETE FROM conversation_summaries WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        tx.execute(
            "DELETE FROM turns WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        let changed = tx.execute("DELETE FROM conversations WHERE id = ?1", [conversation_id])?;
        ensure_conversation_changed(changed, conversation_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Starts a user turn. Repeating the same request returns the original turn
    /// without consuming another sequence number.
    pub fn create_turn(
        &self,
        conversation_id: &str,
        turn_id: &str,
        user_text: &str,
    ) -> Result<Turn> {
        require_nonempty(turn_id, "turn ID")?;
        let now = now_ms();
        let tx = self.conn.unchecked_transaction()?;
        let existing = tx
            .query_row(
                &format!("SELECT {TURN_COLUMNS} FROM turns WHERE id = ?1"),
                [turn_id],
                turn_from_row,
            )
            .optional()?;
        if let Some(turn) = existing {
            if turn.conversation_id != conversation_id || turn.user_text != user_text {
                return Err(StoreError::Conflict(format!(
                    "turn ID {turn_id} already belongs to a different request"
                )));
            }
            return Ok(turn);
        }
        let conversation_exists = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations WHERE id = ?1)",
            [conversation_id],
            |row| row.get::<_, bool>(0),
        )?;
        if !conversation_exists {
            return Err(StoreError::NotFound(conversation_id.to_owned()));
        }
        let sequence = tx.query_row(
            "SELECT COALESCE(MAX(sequence), 0) + 1 FROM turns WHERE conversation_id = ?1",
            [conversation_id],
            |row| row.get::<_, i64>(0),
        )?;
        tx.execute(
            "INSERT INTO turns(id, conversation_id, sequence, user_text, assistant_text, status, \
             run_id, generation, error, created_at_ms, updated_at_ms) \
             VALUES (?1, ?2, ?3, ?4, '', 'in_progress', NULL, 0, NULL, ?5, ?5)",
            params![turn_id, conversation_id, sequence, user_text, now],
        )?;
        tx.execute(
            "UPDATE conversations SET updated_at_ms = ?2 WHERE id = ?1",
            params![conversation_id, now],
        )?;
        let turn = tx.query_row(
            &format!("SELECT {TURN_COLUMNS} FROM turns WHERE id = ?1"),
            [turn_id],
            turn_from_row,
        )?;
        tx.commit()?;
        Ok(turn)
    }

    pub fn get_turn(&self, turn_id: &str) -> Result<Option<Turn>> {
        self.conn
            .query_row(
                &format!("SELECT {TURN_COLUMNS} FROM turns WHERE id = ?1"),
                [turn_id],
                turn_from_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_turns(&self, conversation_id: &str) -> Result<Vec<Turn>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {TURN_COLUMNS} FROM turns WHERE conversation_id = ?1 ORDER BY sequence"
        ))?;
        let rows = stmt.query_map([conversation_id], turn_from_row)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    /// Persists the compressed summary for a conversation. Replaces any previous
    /// summary for the same conversation atomically.
    pub fn save_summary(&self, summary: &ConversationSummary) -> Result<()> {
        let summary_json = serde_json::to_string(summary)?;
        self.conn.execute(
            "INSERT INTO conversation_summaries(conversation_id, through_sequence, updated_at_ms, data_revision, summary_json) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(conversation_id) DO UPDATE SET through_sequence = ?2, updated_at_ms = ?3, data_revision = ?4, summary_json = ?5",
            params![
                summary.conversation_id,
                summary.through_sequence,
                summary.updated_at_ms,
                summary.data_revision,
                summary_json
            ],
        )?;
        Ok(())
    }

    /// Marks every stored summary revision as invalid so the next turn re-derives its
    /// statistical conclusions after a sync or index rebuild. Existing entries remain
    /// readable for compression; only their freshness marker is dropped.
    pub fn invalidate_summary_revisions(&self) -> Result<()> {
        self.conn.execute(
            "UPDATE conversation_summaries SET data_revision = '__invalidated__'",
            [],
        )?;
        Ok(())
    }

    /// Persists the per-turn context notices (e.g. budget degradation). Guarded by the
    /// turn's conversation and generation so a stale run cannot overwrite a retry.
    /// Returns the number of turns updated so callers can detect a mismatch instead of
    /// silently dropping the notice.
    pub fn set_turn_context_notices(
        &self,
        conversation_id: &str,
        turn_id: &str,
        generation: u64,
        notices: &[String],
    ) -> Result<usize> {
        let generation = i64::try_from(generation)
            .map_err(|_| StoreError::InvalidInput("generation out of range".to_string()))?;
        let notices_json = serde_json::to_string(notices)?;
        let changed = self.conn.execute(
            "UPDATE turns SET context_notices = ?4, updated_at_ms = ?5 \
             WHERE id = ?1 AND conversation_id = ?2 AND generation = ?3",
            params![turn_id, conversation_id, generation, notices_json, now_ms()],
        )?;
        Ok(changed)
    }

    /// Loads the persisted summary, or `None` when the conversation has never been compacted.
    pub fn get_summary(&self, conversation_id: &str) -> Result<Option<ConversationSummary>> {
        self.conn
            .query_row(
                "SELECT summary_json, data_revision FROM conversation_summaries WHERE conversation_id = ?1",
                [conversation_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(StoreError::from)?
            .map(|(json, revision)| {
                let mut summary: ConversationSummary =
                    serde_json::from_str(&json).map_err(StoreError::from)?;
                summary.data_revision = revision;
                Ok(summary)
            })
            .transpose()
    }

    /// Applies one stream event and records its ID in the same transaction.
    /// Old generations and post-terminal events are acknowledged as no-ops.
    pub fn apply_execution_update(&self, update: &ExecutionUpdate) -> Result<ExecutionOutcome> {
        require_nonempty(&update.event_id, "execution event ID")?;
        let update_json = serde_json::to_string(update)?;
        let now = now_ms();
        let tx = self.conn.unchecked_transaction()?;

        // Check duplicates before lifecycle checks so a delayed transport retry
        // remains idempotent even after a retry starts or the turn terminates.
        let previous_json = tx
            .query_row(
                "SELECT update_json FROM execution_events WHERE event_id = ?1",
                [&update.event_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if let Some(previous_json) = previous_json {
            if previous_json != update_json {
                return Err(StoreError::Conflict(format!(
                    "execution event ID {} was reused for different data",
                    update.event_id
                )));
            }
            return Ok(ExecutionOutcome::Duplicate);
        }

        let turn = tx
            .query_row(
                &format!("SELECT {TURN_COLUMNS} FROM turns WHERE id = ?1"),
                [&update.turn_id],
                turn_from_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(update.turn_id.clone()))?;
        if turn.conversation_id != update.conversation_id {
            return Err(StoreError::Conflict(format!(
                "turn {} does not belong to conversation {}",
                update.turn_id, update.conversation_id
            )));
        }
        if turn.generation != update.generation {
            return Ok(ExecutionOutcome::StaleGeneration);
        }
        if turn.status.is_terminal() {
            return Ok(ExecutionOutcome::TurnTerminal);
        }
        if let (Some(existing), Some(incoming)) = (&turn.run_id, &update.run_id)
            && existing != incoming
        {
            return Err(StoreError::Conflict(format!(
                "turn {} already belongs to run {existing}",
                update.turn_id
            )));
        }

        tx.execute(
            "INSERT INTO execution_events(event_id, conversation_id, turn_id, generation, \
             update_json, created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                update.event_id,
                update.conversation_id,
                update.turn_id,
                update.generation,
                update_json,
                now
            ],
        )?;
        match &update.event {
            ExecutionEvent::AssistantText(text) => {
                tx.execute(
                    "UPDATE turns SET assistant_text = assistant_text || ?3, \
                     run_id = COALESCE(?4, run_id), updated_at_ms = ?5 \
                     WHERE id = ?1 AND conversation_id = ?2 AND generation = ?6 \
                     AND status = 'in_progress'",
                    params![
                        update.turn_id,
                        update.conversation_id,
                        text,
                        update.run_id,
                        now,
                        update.generation
                    ],
                )?;
            }
            ExecutionEvent::AssistantTextSnapshot(text) => {
                tx.execute(
                    "UPDATE turns SET assistant_text = ?3, \
                     run_id = COALESCE(?4, run_id), updated_at_ms = ?5 \
                     WHERE id = ?1 AND conversation_id = ?2 AND generation = ?6 \
                     AND status = 'in_progress'",
                    params![
                        update.turn_id,
                        update.conversation_id,
                        text,
                        update.run_id,
                        now,
                        update.generation
                    ],
                )?;
            }
            ExecutionEvent::Complete | ExecutionEvent::Stop | ExecutionEvent::Fail(_) => {
                let (status, error) = match &update.event {
                    ExecutionEvent::Complete => (TurnStatus::Completed, None),
                    ExecutionEvent::Stop => (TurnStatus::Stopped, None),
                    ExecutionEvent::Fail(error) => (TurnStatus::Failed, Some(error.as_str())),
                    ExecutionEvent::AssistantText(_) | ExecutionEvent::AssistantTextSnapshot(_) => {
                        unreachable!()
                    }
                };
                tx.execute(
                    "UPDATE turns SET status = ?3, error = ?4, \
                     run_id = COALESCE(?5, run_id), updated_at_ms = ?6 \
                     WHERE id = ?1 AND conversation_id = ?2 AND generation = ?7 \
                     AND status = 'in_progress'",
                    params![
                        update.turn_id,
                        update.conversation_id,
                        status.as_str(),
                        error,
                        update.run_id,
                        now,
                        update.generation
                    ],
                )?;
            }
        }
        tx.execute(
            "UPDATE conversations SET updated_at_ms = ?2 WHERE id = ?1",
            params![update.conversation_id, now],
        )?;
        tx.commit()?;
        Ok(ExecutionOutcome::Applied)
    }

    /// Starts a new execution generation for a terminal turn. Repeating the
    /// exact retry request returns that generation instead of incrementing again.
    pub fn retry_turn(
        &self,
        conversation_id: &str,
        turn_id: &str,
        previous_generation: u64,
    ) -> Result<Turn> {
        let now = now_ms();
        let tx = self.conn.unchecked_transaction()?;
        let turn = tx
            .query_row(
                &format!("SELECT {TURN_COLUMNS} FROM turns WHERE id = ?1"),
                [turn_id],
                turn_from_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(turn_id.to_owned()))?;
        if turn.conversation_id != conversation_id {
            return Err(StoreError::Conflict(format!(
                "turn {turn_id} does not belong to conversation {conversation_id}"
            )));
        }
        if turn.generation == previous_generation.saturating_add(1)
            && turn.status == TurnStatus::InProgress
        {
            return Ok(turn);
        }
        if turn.generation != previous_generation {
            return Err(StoreError::Conflict(format!(
                "turn {turn_id} is at generation {}, not {previous_generation}",
                turn.generation
            )));
        }
        if turn.status == TurnStatus::InProgress {
            return Err(StoreError::Conflict(format!(
                "turn {turn_id} is still in progress"
            )));
        }
        tx.execute(
            "UPDATE turns SET generation = generation + 1, status = 'in_progress', \
             assistant_text = '', run_id = NULL, error = NULL, updated_at_ms = ?3 \
             WHERE id = ?1 AND conversation_id = ?2 AND generation = ?4 AND status != 'in_progress'",
            params![turn_id, conversation_id, now, previous_generation],
        )?;
        tx.execute(
            "UPDATE conversations SET updated_at_ms = ?2 WHERE id = ?1",
            params![conversation_id, now],
        )?;
        let turn = tx.query_row(
            &format!("SELECT {TURN_COLUMNS} FROM turns WHERE id = ?1"),
            [turn_id],
            turn_from_row,
        )?;
        tx.commit()?;
        Ok(turn)
    }

    /// Explicit startup recovery: converts executions left active by a process
    /// exit into durable interrupted turns *and* tasks. Opening another connection
    /// does not call this, so read-only maintenance cannot interrupt an active
    /// execution. Saved user/assistant text, steps, the last checkpoint and the retry
    /// generation remain available; the in-flight (`Doing`) step is preserved here and
    /// reset later by `prepare_resume`, so this only flips the owning lifecycle state.
    ///
    /// A task is only converted when it is still `Running`; terminal tasks are left
    /// untouched. Both the status column and the embedded task JSON are updated in one
    /// transaction so a resumed reload never sees a mismatched boundary.
    pub fn recover_interrupted(&self) -> Result<usize> {
        let now = now_ms();
        let tx = self.conn.unchecked_transaction()?;
        let recovered_turns = tx.execute(
            "UPDATE turns SET status = 'interrupted', updated_at_ms = ?1 \
             WHERE status = 'in_progress'",
            [now],
        )?;

        // Snapshot the running rows first so the statement borrow is released before
        // we mutate task JSON inside the same transaction.
        let running: Vec<(String, String)> = {
            let mut stmt =
                tx.prepare("SELECT id, task_json FROM tasks WHERE status = 'running'")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        for (id, json) in running {
            let mut task: TaskRecord = serde_json::from_str(&json)?;
            if task.status != TaskStatus::Running {
                continue;
            }
            task.status = TaskStatus::Interrupted;
            task.updated_at_ms = now;
            let updated_json = serde_json::to_string(&task)?;
            tx.execute(
                "UPDATE tasks SET status = 'interrupted', updated_at_ms = ?2, task_json = ?3 \
                 WHERE id = ?1 AND status = 'running'",
                params![id, now, updated_json],
            )?;
        }

        tx.commit()?;
        Ok(recovered_turns)
    }

    /// Persists (inserts or replaces) a task snapshot. Task progress is written after
    /// every step/checkpoint so a crash loses at most the in-flight step.
    pub fn save_task(&self, task: &TaskRecord) -> Result<()> {
        let task_json = serde_json::to_string(task)?;
        self.conn.execute(
            "INSERT INTO tasks(id, conversation_id, turn_id, generation, goal, status, updated_at_ms, task_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
             ON CONFLICT(id) DO UPDATE SET conversation_id = ?2, turn_id = ?3, generation = ?4, \
             goal = ?5, status = ?6, updated_at_ms = ?7, task_json = ?8",
            params![
                task.id,
                task.conversation_id,
                task.turn_id,
                i64::try_from(task.generation).unwrap_or(i64::MAX),
                task.goal,
                task.status.as_str(),
                task.updated_at_ms,
                task_json
            ],
        )?;
        Ok(())
    }

    pub fn get_task(&self, id: &str) -> Result<Option<TaskRecord>> {
        let json = self
            .conn
            .query_row("SELECT task_json FROM tasks WHERE id = ?1", [id], |row| {
                row.get::<_, String>(0)
            })
            .optional()?;
        json.map(|json| serde_json::from_str(&json).map_err(StoreError::from))
            .transpose()
    }

    pub fn get_task_by_turn(
        &self,
        conversation_id: &str,
        turn_id: &str,
    ) -> Result<Option<TaskRecord>> {
        let json = self
            .conn
            .query_row(
                "SELECT task_json FROM tasks WHERE conversation_id = ?1 AND turn_id = ?2 \
                 ORDER BY updated_at_ms DESC LIMIT 1",
                params![conversation_id, turn_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        json.map(|json| serde_json::from_str(&json).map_err(StoreError::from))
            .transpose()
    }

    pub fn list_tasks(&self, conversation_id: &str) -> Result<Vec<TaskRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT task_json FROM tasks WHERE conversation_id = ?1 ORDER BY updated_at_ms, id",
        )?;
        let rows = stmt.query_map([conversation_id], |row| row.get::<_, String>(0))?;
        let mut tasks = Vec::new();
        for row in rows {
            tasks.push(serde_json::from_str(&row?).map_err(StoreError::from)?);
        }
        Ok(tasks)
    }
}

fn require_nonempty(value: &str, field: &str) -> Result<()> {
    if value.is_empty() {
        Err(StoreError::InvalidInput(format!("{field} cannot be empty")))
    } else {
        Ok(())
    }
}

fn ensure_conversation_changed(changed: usize, conversation_id: &str) -> Result<()> {
    if changed == 0 {
        Err(StoreError::NotFound(conversation_id.to_owned()))
    } else {
        Ok(())
    }
}

/// Adds `column` to `table` when it is missing, so databases created by an older
/// schema gain additive columns without losing data.
fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    declaration: &str,
) -> rusqlite::Result<()> {
    let exists = {
        let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
        let mut rows = stmt.query([])?;
        let mut found = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == column {
                found = true;
                break;
            }
        }
        found
    };
    if !exists {
        conn.execute(
            &format!("ALTER TABLE \"{table}\" ADD COLUMN {column} {declaration}"),
            [],
        )?;
    }
    Ok(())
}

fn validate_scope(scope: &Scope) -> Result<()> {
    if scope.source.is_some() != scope.session_id.is_some() {
        return Err(StoreError::InvalidInput(
            "scope source and session_id must be set together".to_owned(),
        ));
    }
    if matches!((scope.start_at_ms, scope.end_at_ms), (Some(start), Some(end)) if start > end) {
        return Err(StoreError::InvalidInput(
            "scope start_at_ms cannot be after end_at_ms".to_owned(),
        ));
    }
    Ok(())
}

fn conversation_from_row(row: &Row<'_>) -> rusqlite::Result<Conversation> {
    let scope_json = row.get::<_, String>(4)?;
    let scope = serde_json::from_str(&scope_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(4, Type::Text, Box::new(error))
    })?;
    Ok(Conversation {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at_ms: row.get(2)?,
        updated_at_ms: row.get(3)?,
        scope,
        draft: row.get(5)?,
        archived_at_ms: row.get(6)?,
        pinned_at_ms: row.get(7)?,
    })
}

fn turn_from_row(row: &Row<'_>) -> rusqlite::Result<Turn> {
    let status = row.get::<_, String>(5)?;
    let status = TurnStatus::from_str(&status).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            5,
            Type::Text,
            StoreError::InvalidInput(format!("unknown turn status {status}")).into(),
        )
    })?;
    let generation = row.get::<_, i64>(7)?;
    let generation = u64::try_from(generation).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(7, Type::Integer, Box::new(error))
    })?;
    let notices_json = row.get::<_, String>(11)?;
    let context_notices: Vec<String> = serde_json::from_str(&notices_json).unwrap_or_default();
    Ok(Turn {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        sequence: row.get(2)?,
        user_text: row.get(3)?,
        assistant_text: row.get(4)?,
        status,
        run_id: row.get(6)?,
        generation,
        error: row.get(8)?,
        created_at_ms: row.get(9)?,
        updated_at_ms: row.get(10)?,
        context_notices,
    })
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

    #[test]
    fn summary_round_trips_with_turn_references_and_facets() {
        let path = std::env::temp_dir().join(format!(
            "mosu_ai_summary_{}_{}.db",
            std::process::id(),
            now_ms()
        ));
        let store = AiStore::open(&path).unwrap();
        let conversation = store
            .create_conversation("conv-summary", "合成会话")
            .unwrap();
        let summary = ConversationSummary {
            conversation_id: conversation.id.clone(),
            through_sequence: 3,
            updated_at_ms: 1234,
            data_revision: "12:34:56".to_string(),
            entries: vec![
                SummaryEntry {
                    turn_id: "turn-1".to_string(),
                    sequence: 1,
                    facet: SummaryFacet::UserConstraint,
                    text: "只看项目 A 群".to_string(),
                    evidence_ids: Vec::new(),
                },
                SummaryEntry {
                    turn_id: "turn-1".to_string(),
                    sequence: 1,
                    facet: SummaryFacet::ModelInference,
                    text: "模型推断可能有 8 条未完成".to_string(),
                    evidence_ids: Vec::new(),
                },
                SummaryEntry {
                    turn_id: "turn-1".to_string(),
                    sequence: 1,
                    facet: SummaryFacet::OriginalEvidence,
                    text: "统计证据".to_string(),
                    evidence_ids: vec!["ev_deadbeef".to_string()],
                },
            ],
        };
        store.save_summary(&summary).unwrap();
        assert_eq!(
            store.get_summary(&conversation.id).unwrap(),
            Some(summary.clone())
        );

        // Reopen proves the summary is durable, not just cached in memory.
        drop(store);
        let reopened = AiStore::open(&path).unwrap();
        let loaded = reopened.get_summary(&conversation.id).unwrap().unwrap();
        assert_eq!(loaded, summary);
        assert_eq!(loaded.entries[0].facet, SummaryFacet::UserConstraint);
        assert_eq!(loaded.entries[1].facet, SummaryFacet::ModelInference);
        assert_eq!(loaded.entries[2].facet, SummaryFacet::OriginalEvidence);
        assert!(reopened.get_summary("missing").unwrap().is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn conversation_archive_and_delete_cascade() {
        let path = std::env::temp_dir().join(format!(
            "mosu_ai_archive_del_{}_{}.db",
            std::process::id(),
            now_ms()
        ));
        let store = AiStore::open(&path).unwrap();
        let conv = store.create_conversation("conv-ad", "待整理会话").unwrap();
        assert!(conv.archived_at_ms.is_none());

        store.create_turn(&conv.id, "t1", "测试提问").unwrap();
        let archived = store.set_archived(&conv.id, true).unwrap();
        assert!(archived.archived_at_ms.is_some());

        let restored = store.set_archived(&conv.id, false).unwrap();
        assert!(restored.archived_at_ms.is_none());

        store.delete_conversation(&conv.id).unwrap();
        assert!(store.get_conversation(&conv.id).unwrap().is_none());
        assert!(store.list_turns(&conv.id).unwrap().is_empty());
        assert!(store.delete_conversation(&conv.id).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn conversation_pin_floats_to_top_without_mutating_turns() {
        let path = std::env::temp_dir().join(format!(
            "mosu_ai_pin_{}_{}.db",
            std::process::id(),
            now_ms()
        ));
        let store = AiStore::open(&path).unwrap();
        let a = store.create_conversation("conv-a", "A").unwrap();
        let b = store.create_conversation("conv-b", "B").unwrap();
        assert!(a.pinned_at_ms.is_none());
        assert!(b.pinned_at_ms.is_none());

        store.set_pinned(&a.id, true).unwrap();
        let listed = store.list_conversations().unwrap();
        assert_eq!(listed[0].id, "conv-a");
        assert!(listed[0].pinned_at_ms.is_some());

        store.set_pinned(&a.id, false).unwrap();
        assert!(store.get_conversation(&a.id).unwrap().unwrap().pinned_at_ms.is_none());
        let _ = std::fs::remove_file(path);
    }
}
