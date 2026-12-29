//! Cross-platform unified SQLite index, FTS5 full-text search, and
//! hardware-enforced read-only SQL sandbox for `mosu`.

pub mod ingest;
pub mod revision;
pub mod sandbox;
pub mod schema;

pub const CRATE_NAME: &str = "mosu-index";

pub use ingest::{IndexStore, IngestStats, SourceFreshness};
pub use revision::{data_revision, revision_of};
pub use sandbox::{
    ColumnSchema, ReadOnlySqlSandbox, SchemaDescription, SqlQueryResult, TableSchema,
};
pub use schema::{INIT_SCHEMA_SQL, SCHEMA_VERSION, init_schema, open_and_init};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use mosu_model::{
        ChatDataSource, Contact, MediaKind, MediaRef, Message, MessageKind, MessageQuery, Moment,
        MomentComment, ResolvedMedia, Result, SearchQuery, Session, SessionKind, SourceKind,
    };
    use serde_json::json;

    use super::*;

    static TEMP_DB_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDbPath(PathBuf);

    impl TempDbPath {
        fn new(tag: &str) -> Self {
            let seq = TEMP_DB_SEQ.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let path = std::env::temp_dir().join(format!("mosu_index_test_{tag}_{pid}_{seq}.db"));
            Self(path)
        }
    }

    impl Drop for TempDbPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
            let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
        }
    }

    struct MockChatSource {
        kind: SourceKind,
        contacts: Vec<Contact>,
        sessions: Vec<Session>,
        messages: Vec<Message>,
        moments: Vec<Moment>,
    }

    impl ChatDataSource for MockChatSource {
        fn source_kind(&self) -> SourceKind {
            self.kind
        }

        fn list_sessions(&self) -> Result<Vec<Session>> {
            Ok(self.sessions.clone())
        }

        fn list_contacts(&self) -> Result<Vec<Contact>> {
            Ok(self.contacts.clone())
        }

        fn query_messages(&self, query: &MessageQuery) -> Result<Vec<Message>> {
            let filtered: Vec<Message> = self
                .messages
                .iter()
                .filter(|m| query.source.is_none_or(|s| m.source == s))
                .filter(|m| {
                    query
                        .session_id
                        .as_deref()
                        .is_none_or(|s| m.session_id == s)
                })
                .filter(|m| query.start_ts_ms.is_none_or(|ts| m.timestamp_ms >= ts))
                .filter(|m| query.end_ts_ms.is_none_or(|ts| m.timestamp_ms <= ts))
                .filter(|m| query.kinds.is_empty() || query.kinds.contains(&m.kind))
                .skip(query.offset)
                .take(query.limit)
                .cloned()
                .collect();
            Ok(filtered)
        }

        fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
            Ok(ResolvedMedia {
                kind: media.kind,
                local_path: media.local_path.clone(),
                mime_type: None,
                bytes: Vec::new(),
            })
        }

        fn list_moments(&self, limit: usize, offset: usize) -> Result<Vec<Moment>> {
            Ok(self
                .moments
                .iter()
                .skip(offset)
                .take(limit)
                .cloned()
                .collect())
        }
    }

    fn build_wechat_source() -> MockChatSource {
        MockChatSource {
            kind: SourceKind::WeChat,
            contacts: vec![Contact {
                id: "wxid_alice".to_string(),
                source: SourceKind::WeChat,
                nickname: "Alice".to_string(),
                remark: Some("爱丽丝".to_string()),
                alias: Some("alice_wx".to_string()),
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "wxid_alice".to_string(),
                source: SourceKind::WeChat,
                kind: SessionKind::Direct,
                title: "爱丽丝".to_string(),
                last_message_ts_ms: Some(1_700_000_300_000),
                last_message_preview: Some("喝咖啡去吧".to_string()),
                message_count: 3,
                unread_count: 0,
                is_pinned: true,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![
                Message {
                    id: "wx_m1".to_string(),
                    session_id: "wxid_alice".to_string(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_700_000_100_000,
                    is_self: false,
                    sender_id: "wxid_alice".to_string(),
                    sender_name: "爱丽丝".to_string(),
                    content: "我们正在设计分布式架构和全文检索索引".to_string(),
                    media: None,
                    raw_type: 1,
                },
                Message {
                    id: "wx_m2".to_string(),
                    session_id: "wxid_alice".to_string(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Image,
                    timestamp_ms: 1_700_000_200_000,
                    is_self: true,
                    sender_id: "wxid_me".to_string(),
                    sender_name: "我".to_string(),
                    content: "[图片] 分布式架构设计图".to_string(),
                    media: Some(
                        MediaRef::new(MediaKind::Image)
                            .with_md5("abcdef1234567890")
                            .with_size_bytes(4096),
                    ),
                    raw_type: 3,
                },
                Message {
                    id: "wx_m3".to_string(),
                    session_id: "wxid_alice".to_string(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_700_000_300_000,
                    is_self: false,
                    sender_id: "wxid_alice".to_string(),
                    sender_name: "爱丽丝".to_string(),
                    content: "下午一起喝咖啡聊聊 AI Agent".to_string(),
                    media: None,
                    raw_type: 1,
                },
            ],
            moments: vec![Moment {
                id: "sns_1".to_string(),
                source: SourceKind::WeChat,
                author_id: "wxid_alice".to_string(),
                author_name: "爱丽丝".to_string(),
                timestamp_ms: 1_700_000_050_000,
                content: "周末在咖啡馆写 Rust".to_string(),
                media: vec![],
                likes: vec!["wxid_me".to_string()],
                comments: vec![MomentComment {
                    author_id: "wxid_me".to_string(),
                    author_name: Some("我".to_string()),
                    content: "太棒了".to_string(),
                    timestamp_ms: Some(1_700_000_060_000),
                    ..MomentComment::default()
                }],
                ..Moment::default()
            }],
        }
    }

    fn build_qq_source() -> MockChatSource {
        MockChatSource {
            kind: SourceKind::QqNt,
            contacts: vec![Contact {
                id: "qq_10086".to_string(),
                source: SourceKind::QqNt,
                nickname: "Bob".to_string(),
                remark: Some("鲍勃".to_string()),
                alias: None,
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "group_rust".to_string(),
                source: SourceKind::QqNt,
                kind: SessionKind::Group,
                title: "Rust 交流群".to_string(),
                last_message_ts_ms: Some(1_700_000_500_000),
                last_message_preview: Some("分布式架构实战".to_string()),
                message_count: 2,
                unread_count: 1,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![
                Message {
                    id: "qq_m1".to_string(),
                    session_id: "group_rust".to_string(),
                    source: SourceKind::QqNt,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_700_000_400_000,
                    is_self: false,
                    sender_id: "qq_10086".to_string(),
                    sender_name: "鲍勃".to_string(),
                    content: "QQ 群里也在讨论分布式架构优化方案".to_string(),
                    media: None,
                    raw_type: 2,
                },
                Message {
                    id: "qq_m2".to_string(),
                    session_id: "group_rust".to_string(),
                    source: SourceKind::QqNt,
                    kind: MessageKind::File,
                    timestamp_ms: 1_700_000_500_000,
                    is_self: true,
                    sender_id: "qq_me".to_string(),
                    sender_name: "我".to_string(),
                    content: "咖啡厅会议纪要.pdf".to_string(),
                    media: Some(MediaRef::new(MediaKind::File).with_size_bytes(10240)),
                    raw_type: 5,
                },
            ],
            moments: vec![],
        }
    }

    #[test]
    fn cross_platform_ingest_search_filters_and_exact_count() {
        let mut store = IndexStore::open_in_memory().unwrap();
        let wechat = build_wechat_source();
        let qq = build_qq_source();

        let wc_stats = store.ingest_source(&wechat).unwrap();
        assert_eq!(wc_stats.source, Some(SourceKind::WeChat));
        assert_eq!(wc_stats.contacts_upserted, 1);
        assert_eq!(wc_stats.sessions_upserted, 1);
        assert_eq!(wc_stats.messages_upserted, 3);
        assert_eq!(wc_stats.moments_upserted, 1);
        assert_eq!(wc_stats.since_ts_ms, None);
        assert_eq!(wc_stats.max_ts_ms, Some(1_700_000_300_000));

        let qq_stats = store.ingest_source(&qq).unwrap();
        assert_eq!(qq_stats.source, Some(SourceKind::QqNt));
        assert_eq!(qq_stats.messages_upserted, 2);

        // 1. FTS5 trigram Chinese substring search across both WeChat & QQ NT
        let res = store.search(&SearchQuery::new("分布式架构")).unwrap();
        assert_eq!(res.total, 3);
        assert_eq!(res.hits.len(), 3);
        assert!(!res.truncated);
        assert!(
            res.hits
                .iter()
                .any(|h| h.message.source == SourceKind::WeChat)
        );
        assert!(
            res.hits
                .iter()
                .any(|h| h.message.source == SourceKind::QqNt)
        );
        assert!(res.hits.iter().all(|h| h.score.is_some()));

        // 2. Pagination + exact total count
        let mut paged = SearchQuery::new("分布式架构");
        paged.limit = 2;
        paged.offset = 0;
        let page1 = store.search(&paged).unwrap();
        assert_eq!(page1.total, 3);
        assert_eq!(page1.hits.len(), 2);
        assert!(page1.truncated);

        paged.offset = 2;
        let page2 = store.search(&paged).unwrap();
        assert_eq!(page2.total, 3);
        assert_eq!(page2.hits.len(), 1);
        assert!(!page2.truncated);

        // 3. Short 2-char Chinese keyword -> LIKE fallback across both platforms
        let short_res = store.search(&SearchQuery::new("咖啡")).unwrap();
        assert_eq!(short_res.total, 2);
        assert_eq!(short_res.hits.len(), 2);
        assert!(
            short_res.hits.iter().all(|h| h
                .snippet
                .as_deref()
                .unwrap_or("")
                .contains("<em>咖啡</em>"))
        );

        // 4. Filter by source
        let mut by_source = SearchQuery::new("分布式架构");
        by_source.source = Some(SourceKind::QqNt);
        let qq_only = store.search(&by_source).unwrap();
        assert_eq!(qq_only.total, 1);
        assert_eq!(qq_only.hits[0].message.id, "qq_m1");

        // 5. Filter by session_id + kinds
        let mut by_kind = SearchQuery::new("分布式架构");
        by_kind.session_id = Some("wxid_alice".to_string());
        by_kind.kinds = vec![MessageKind::Image];
        let img_only = store.search(&by_kind).unwrap();
        assert_eq!(img_only.total, 1);
        assert_eq!(img_only.hits[0].message.id, "wx_m2");
        assert!(img_only.hits[0].message.media.is_some());

        // 6. Filter by time range
        let mut by_time = SearchQuery::new("分布式架构");
        by_time.start_ts_ms = Some(1_700_000_150_000);
        by_time.end_ts_ms = Some(1_700_000_350_000);
        let time_res = store.search(&by_time).unwrap();
        assert_eq!(time_res.total, 1);
        assert_eq!(time_res.hits[0].message.id, "wx_m2");
    }

    #[test]
    fn incremental_ingest_and_fts_trigger_update_sync() {
        let mut store = IndexStore::open_in_memory().unwrap();
        let mut wechat = build_wechat_source();

        let first = store.ingest_source(&wechat).unwrap();
        assert_eq!(first.messages_upserted, 3);

        // Update an existing message at the latest timestamp and add a newer message.
        wechat.messages[2].content = "改成了喝乌龙茶讨论 Rust 异步运行时".to_string();
        wechat.messages.push(Message {
            id: "wx_m4".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: 1_700_000_600_000,
            is_self: true,
            sender_id: "wxid_me".to_string(),
            sender_name: "我".to_string(),
            content: "增量同步的新消息：量子计算入门".to_string(),
            media: None,
            raw_type: 1,
        });

        // Incremental ingest should resume from 1_700_000_300_000 (inclusive) -> 2 messages.
        let second = store.ingest_source(&wechat).unwrap();
        assert_eq!(second.since_ts_ms, Some(1_700_000_300_000));
        assert_eq!(second.messages_upserted, 2);
        assert_eq!(second.max_ts_ms, Some(1_700_000_600_000));

        // New text is searchable via FTS5.
        let found_new = store.search(&SearchQuery::new("量子计算")).unwrap();
        assert_eq!(found_new.total, 1);
        assert_eq!(found_new.hits[0].message.id, "wx_m4");

        // Updated message matches new content and no longer matches old text.
        let found_updated = store.search(&SearchQuery::new("异步运行时")).unwrap();
        assert_eq!(found_updated.total, 1);
        assert_eq!(found_updated.hits[0].message.id, "wx_m3");

        let old_text = store.search(&SearchQuery::new("喝咖啡")).unwrap();
        assert_eq!(old_text.total, 0);
    }

    #[test]
    fn readonly_sql_sandbox_allows_complex_reads_and_describes_schema() {
        let tmp = TempDbPath::new("sandbox_read");
        let mut store = IndexStore::open(&tmp.0).unwrap();
        store.ingest_source(&build_wechat_source()).unwrap();
        store.ingest_source(&build_qq_source()).unwrap();

        let sandbox = store.open_readonly_sandbox().unwrap();

        // 1. Schema description includes unified tables and hides FTS5 internal/shadow tables.
        let schema = sandbox.describe_schema();
        let table_names: Vec<&str> = schema.tables.iter().map(|t| t.name.as_str()).collect();
        assert!(table_names.contains(&"unified_contacts"));
        assert!(table_names.contains(&"unified_sessions"));
        assert!(table_names.contains(&"unified_messages"));
        assert!(table_names.contains(&"unified_moments"));
        assert!(!table_names.contains(&"messages_fts"));
        assert!(!table_names.iter().any(|n| n.ends_with("_data")));
        assert!(!table_names.iter().any(|n| n.ends_with("_idx")));

        // 2. Complex JOIN + GROUP BY + ORDER BY
        let join_sql = r#"
            SELECT s.source, s.title, COUNT(m.id) AS msg_cnt
            FROM unified_sessions s
            JOIN unified_messages m
              ON s.source = m.source AND s.id = m.session_id
            GROUP BY s.source, s.title
            ORDER BY msg_cnt DESC;
        "#;
        let res = sandbox.execute_readonly_sql(join_sql, 50).unwrap();
        assert_eq!(res.columns, vec!["source", "title", "msg_cnt"]);
        assert_eq!(res.row_count, 2);
        assert!(!res.truncated);
        assert_eq!(
            res.rows[0],
            vec![json!("wechat"), json!("爱丽丝"), json!(3)]
        );
        assert_eq!(
            res.rows[1],
            vec![json!("qqnt"), json!("Rust 交流群"), json!(2)]
        );

        // 3. CTE + WITH RECURSIVE + max_rows truncation
        let cte_sql = r#"
            WITH RECURSIVE seq(n) AS (
                SELECT 1
                UNION ALL
                SELECT n + 1 FROM seq WHERE n < 5
            ),
            summary AS (
                SELECT COUNT(*) AS total_msgs FROM unified_messages
            )
            SELECT seq.n, summary.total_msgs FROM seq, summary
        "#;
        let cte_res = sandbox.execute_readonly_sql(cte_sql, 3).unwrap();
        assert_eq!(cte_res.row_count, 3);
        assert!(cte_res.truncated);
        assert_eq!(cte_res.rows[0], vec![json!(1), json!(5)]);
        assert_eq!(cte_res.rows[2], vec![json!(3), json!(5)]);

        // 4. Cross-table LIKE + HAVING + aggregate functions inside sandbox
        let agg_sql = r#"
            SELECT m.source, COUNT(*) AS matched_cnt, MIN(m.timestamp_ms) AS first_ts
            FROM unified_messages m
            WHERE m.content LIKE '%分布式架构%'
            GROUP BY m.source
            HAVING COUNT(*) >= 1
            ORDER BY matched_cnt DESC
        "#;
        let agg_res = sandbox.execute_readonly_sql(agg_sql, 10).unwrap();
        assert_eq!(agg_res.row_count, 2);
        assert!(!agg_res.truncated);
        assert_eq!(agg_res.rows[0][0], json!("wechat"));
        assert_eq!(agg_res.rows[0][1], json!(2));
        assert_eq!(agg_res.rows[1][0], json!("qqnt"));
        assert_eq!(agg_res.rows[1][1], json!(1));
    }

    #[test]
    fn readonly_sql_sandbox_strictly_denies_all_mutations_ddl_attach_and_pragmas() {
        let tmp = TempDbPath::new("sandbox_security");
        let mut store = IndexStore::open(&tmp.0).unwrap();
        store.ingest_source(&build_wechat_source()).unwrap();
        store.ingest_source(&build_qq_source()).unwrap();

        let sandbox = ReadOnlySqlSandbox::open(&tmp.0).unwrap();

        let forbidden_queries = [
            "DELETE FROM unified_messages",
            "DELETE FROM unified_messages WHERE id = 'wx_m1'",
            "UPDATE unified_messages SET content = 'pwned'",
            "INSERT INTO unified_contacts (source, id, nickname) VALUES ('wechat', 'evil', 'evil')",
            "DROP TABLE unified_messages",
            "ALTER TABLE unified_messages ADD COLUMN evil TEXT",
            "CREATE TABLE evil (id INTEGER)",
            "ATTACH DATABASE ':memory:' AS evil",
            "DETACH DATABASE main",
            "PRAGMA writable_schema = ON",
            "PRAGMA query_only = OFF",
            "PRAGMA table_info(unified_messages)",
            "BEGIN TRANSACTION",
            "VACUUM",
            "SELECT 1; DELETE FROM unified_messages",
        ];

        for sql in forbidden_queries {
            let result = sandbox.execute_readonly_sql(sql, 100);
            assert!(
                result.is_err(),
                "expected sandbox to strictly reject SQL: {sql}"
            );
        }

        // Verify zero mutations occurred and all 5 messages remain intact.
        let verify = sandbox
            .execute_readonly_sql("SELECT COUNT(*) FROM unified_messages", 10)
            .unwrap();
        assert_eq!(verify.rows, vec![vec![json!(5)]]);
    }

    #[test]
    fn session_pagination_and_context_window() {
        let mut store = IndexStore::open_in_memory().unwrap();
        store.ingest_source(&build_wechat_source()).unwrap();

        assert_eq!(
            store
                .count_messages_for_session(SourceKind::WeChat, "wxid_alice")
                .unwrap(),
            3
        );

        let newest = store
            .messages_for_session(SourceKind::WeChat, "wxid_alice", 2, 0)
            .unwrap();
        assert_eq!(newest.len(), 2);
        assert_eq!(newest[0].id, "wx_m2");
        assert_eq!(newest[1].id, "wx_m3");

        let older = store
            .messages_for_session(SourceKind::WeChat, "wxid_alice", 2, 2)
            .unwrap();
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].id, "wx_m1");

        let context = store
            .messages_around(SourceKind::WeChat, "wxid_alice", "wx_m2", 1, 1)
            .unwrap();
        let ids: Vec<&str> = context.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["wx_m1", "wx_m2", "wx_m3"]);
    }
}
