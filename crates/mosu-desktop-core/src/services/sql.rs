//! Read-only SQL always uses the selected source. An unavailable real index
//! must never be reconstructed from the message preview.
use super::Archive;
use mosu_index::{IndexStore, ReadOnlySqlSandbox, SqlQueryResult};
use mosu_model::{Message as ChatMessage, Session};

impl Archive {
    pub async fn query(
        self,
        sql: String,
        sample_sessions: Vec<Session>,
    ) -> Result<SqlQueryResult, String> {
        tokio::task::spawn_blocking(move || {
            let temp;
            let sandbox = match self {
                Self::Sample(messages) => {
                    temp = tempfile::tempdir().map_err(|e| format!("无法创建临时目录。{e}"))?;
                    open_ephemeral_sample_sandbox(
                        &temp.path().join("sample.db"),
                        &sample_sessions,
                        &messages,
                    )?
                }
                Self::Index(path) => ReadOnlySqlSandbox::open(path)
                    .map_err(|e| format!("打开只读 SQL 沙箱失败。{e}"))?,
            };
            sandbox
                .execute_readonly_sql(&sql, 100)
                .map_err(|e| format!("只读 SQL 执行失败（SQLite Authorizer）。{e}"))
        })
        .await
        .map_err(|e| format!("查询任务中断，请重试。{e}"))?
    }
}

/// Opens a temporary disk-backed SQLite sandbox populated with sample data
/// so the SQL sandbox panel always exercises the genuine SQLite Authorizer.
fn open_ephemeral_sample_sandbox(
    path: &std::path::Path,
    sessions: &[Session],
    messages: &[ChatMessage],
) -> Result<ReadOnlySqlSandbox, String> {
    let store = IndexStore::open(path).map_err(|e| e.to_string())?;
    {
        let conn = store.connection();
        for s in sessions {
            conn.execute(
                "INSERT OR REPLACE INTO unified_sessions (source, id, kind, title, last_message_ts_ms, last_message_preview, message_count, unread_count, is_pinned, is_muted) \
                 VALUES (?1, ?2, ?10, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                (
                    s.source.as_str(),
                    &s.id,
                    &s.title,
                    s.last_message_ts_ms,
                    &s.last_message_preview,
                    s.message_count as i64,
                    s.unread_count as i64,
                    i64::from(s.is_pinned),
                    i64::from(s.is_muted),
                    format!("{:?}",s.kind).to_lowercase(),
                ),
            ).map_err(|e|e.to_string())?;
        }
        for m in messages {
            conn.execute(
                "INSERT OR REPLACE INTO unified_messages (source, id, session_id, kind, timestamp_ms, is_self, sender_id, sender_name, content, raw_type) \
                 VALUES (?1, ?2, ?3, 'text', ?4, ?5, ?6, ?7, ?8, ?9)",
                (
                    m.source.as_str(),
                    &m.id,
                    &m.session_id,
                    m.timestamp_ms,
                    i64::from(m.is_self),
                    &m.sender_id,
                    &m.sender_name,
                    &m.content,
                    m.raw_type,
                ),
            ).map_err(|e|e.to_string())?;
        }
    }
    store.open_readonly_sandbox().map_err(|e| e.to_string())
}
