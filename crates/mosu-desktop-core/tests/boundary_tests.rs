//! Comprehensive boundary & adversarial tests across all Mosu desktop domains:
//! A. Index freshness (empty, legacy readonly without sync_metadata, backfill older msgs, corrupt db)
//! B. WeChat XML & attachment organizer (malformed XML, dotted names, non-file app_types, path traversal `..`,
//!    same-name different-content non-clobber, source vanished after preview, cross-platform isolation)
//! C. Chat paging & search (identical timestamps, 1/2/3-char CJK, SQL/LIKE/FTS5 special chars, empty/oob, dual-source same id)
//! D. IM Butler Scope wall & readonly SQL sandbox (illegal scopes, param hijack, SQLi keywords, DDL/DML/PRAGMA/multi-stmt)
//! E. Notebook & poster (leap year 2024-02-29 -> 2028-02-29, SVG >250 lines/empty/control-chars/XSS/emoji, corrupt file guard)
//! F. Demo masking & export (empty/single/emoji masking, valid MCP JSON, empty/XSS HTML/RFC4180 CSV export)
//! G. Media decoders (empty/truncated/random garbage bytes never panic)

use std::fs;
use std::path::Path;

use chrono::{Datelike, Local, TimeZone};
use mosu_agent::AgentToolBox;
use mosu_ai::Scope;
use mosu_analytics::ExportFormat;
use mosu_desktop_core::attachments::{
    AttachmentCategory, AttachmentEntry, AttachmentQuery, AttachmentStatus,
    execute_attachment_copy, preview_attachment_copy, query_attachments_sync,
};
use mosu_desktop_core::backend::{self, SessionPageKind};
use mosu_desktop_core::demo;
use mosu_desktop_core::notebook::{Book, Reminder, Repeat, load_notebook, save_notebook};
use mosu_desktop_core::services::{Archive, export::ExportJob, poster, snapshot::load_snapshot};
use mosu_index::IndexStore;
use mosu_model::{
    ChatDataSource, Contact, MediaKind, MediaRef, Message, MessageKind, MessageQuery, Moment,
    ResolvedMedia, Result, SearchQuery, Session, SessionKind, SourceKind,
};
use mosu_source_wechat::{
    MediaStore, T_APPMSG, decode_image, decode_v0, decode_v2, decrypt_emoticon, parse_message,
};

struct MockSource {
    kind: SourceKind,
    sessions: Vec<Session>,
    messages: Vec<Message>,
}

impl ChatDataSource for MockSource {
    fn source_kind(&self) -> SourceKind {
        self.kind
    }
    fn list_sessions(&self) -> Result<Vec<Session>> {
        Ok(self.sessions.clone())
    }
    fn list_contacts(&self) -> Result<Vec<Contact>> {
        Ok(vec![])
    }
    fn query_messages(&self, query: &MessageQuery) -> Result<Vec<Message>> {
        Ok(self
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
            .skip(query.offset)
            .take(query.limit)
            .cloned()
            .collect())
    }
    fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
        Ok(ResolvedMedia {
            kind: media.kind,
            local_path: media.local_path.clone(),
            mime_type: None,
            bytes: Vec::new(),
        })
    }
    fn list_moments(&self, _limit: usize, _offset: usize) -> Result<Vec<Moment>> {
        Ok(vec![])
    }
}

fn make_session(source: SourceKind, id: &str, title: &str, count: u64) -> Session {
    Session {
        id: id.into(),
        source,
        kind: SessionKind::Direct,
        title: title.into(),
        last_message_ts_ms: Some(1_770_000_000_000),
        last_message_preview: None,
        message_count: count,
        unread_count: 0,
        is_pinned: false,
        is_muted: false,
        avatar: None,
    }
}

fn make_msg(source: SourceKind, session_id: &str, id: &str, ts: i64, content: &str) -> Message {
    Message {
        id: id.into(),
        session_id: session_id.into(),
        source,
        kind: MessageKind::Text,
        timestamp_ms: ts,
        is_self: false,
        sender_id: "u1".into(),
        sender_name: "测试用户".into(),
        content: content.into(),
        media: None,
        raw_type: 1,
    }
}

#[test]
fn boundary_a_freshness_empty_legacy_readonly_backfill_and_corrupt_db() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("index.db");
    let runs_dir = dir.path().join("runs");

    // 1. Empty index freshness
    let mut store = IndexStore::open(&db_path).unwrap();
    let empty_f = store.source_freshness().unwrap();
    assert_eq!(empty_f.len(), 2);
    assert!(
        empty_f
            .iter()
            .all(|f| f.message_count == 0 && f.last_status == "never")
    );

    // 2. Sync newer message first, then backfill an older message via ingest_source_since(None)
    let newer_src = MockSource {
        kind: SourceKind::WeChat,
        sessions: vec![make_session(SourceKind::WeChat, "s1", "A", 1)],
        messages: vec![make_msg(
            SourceKind::WeChat,
            "s1",
            "m_new",
            1_775_000_000_000,
            "新消息",
        )],
    };
    store.ingest_source(&newer_src).unwrap();
    let f1 = store.source_freshness().unwrap();
    assert_eq!(f1[0].newest_message_ts_ms, Some(1_775_000_000_000));
    assert_eq!(f1[1].last_status, "never");

    let backfill_src = MockSource {
        kind: SourceKind::WeChat,
        sessions: vec![make_session(SourceKind::WeChat, "s1", "A", 2)],
        messages: vec![make_msg(
            SourceKind::WeChat,
            "s1",
            "m_old",
            1_760_000_000_000,
            "延迟补录的旧消息",
        )],
    };
    store.ingest_source_since(&backfill_src, None).unwrap();
    let f2 = store.source_freshness().unwrap();
    assert_eq!(f2[0].message_count, 2);
    // newest_message_ts_ms must stay at the true newest timestamp, never regress to backfilled older msg!
    assert_eq!(f2[0].newest_message_ts_ms, Some(1_775_000_000_000));
    assert_eq!(f2[0].last_status, "ok");
    assert_eq!(f2[1].last_status, "never");

    // 3. Legacy database without `sync_metadata` table opened strictly readonly must gracefully degrade
    store
        .connection()
        .execute("DROP TABLE sync_metadata", [])
        .unwrap();
    drop(store);
    let ro = IndexStore::open_readonly(&db_path).unwrap();
    let legacy_f = ro.source_freshness().unwrap();
    assert_eq!(legacy_f[0].message_count, 2);
    assert_eq!(legacy_f[0].newest_message_ts_ms, Some(1_775_000_000_000));
    assert_eq!(legacy_f[0].last_status, "unknown");
    assert!(legacy_f[0].last_success_at_ms.is_none());
    assert_eq!(legacy_f[1].last_status, "never");
    drop(ro);

    // 4. Corrupt existing index.db must return Err from load_snapshot (never silently fall back to demo!)
    let corrupt_path = dir.path().join("corrupt.db");
    fs::write(&corrupt_path, b"not a valid sqlite database payload!").unwrap();
    let snap_res = load_snapshot(&corrupt_path, &runs_dir, false);
    assert!(
        snap_res.is_err(),
        "corrupt existing index file must report an explicit error rather than silently falling back to demo"
    );
}

#[test]
fn boundary_b_wechat_xml_edge_cases_path_traversal_and_copy_conflicts() {
    // 1. Dotted filename without target extension gets extension appended; existing extension is not doubled
    let (k1, t1, m1) = parse_message(
        i64::from(T_APPMSG),
        r#"<msg><appmsg><title>v2.1 操作系统讲义</title><type>6</type><appattach><totallen>100</totallen><fileext>pdf</fileext></appattach></appmsg></msg>"#.as_bytes(),
        None,
    );
    assert_eq!(k1, MessageKind::File);
    assert_eq!(t1, "[文件] v2.1 操作系统讲义.pdf");
    assert_eq!(
        m1.unwrap().local_path.as_deref(),
        Some("v2.1 操作系统讲义.pdf")
    );

    let (k2, t2, _) = parse_message(
        i64::from(T_APPMSG),
        r#"<msg><appmsg><title>REPORT.PDF</title><type>6</type><appattach><totallen>100</totallen><fileext>pdf</fileext></appattach></appmsg></msg>"#.as_bytes(),
        None,
    );
    assert_eq!(k2, MessageKind::File);
    assert_eq!(
        t2, "[文件] REPORT.PDF",
        "must not double-append .pdf to REPORT.PDF"
    );

    // 2. Empty/truncated/malformed appmsg never panics
    let (k3, t3, _) = parse_message(
        i64::from(T_APPMSG),
        b"<msg><appmsg><type>6</type><appattach>",
        None,
    );
    assert_eq!(k3, MessageKind::File);
    assert_eq!(t3, "[文件] 未知文件");

    // 3. Non-file app_types carrying <appattach> (quote=57, forward=19, mini-program=33, transfer=2000, redpacket=2001)
    for app_type in [57, 19, 33, 36, 2000, 2001] {
        let xml = format!(
            "<msg><appmsg><title>测试卡片</title><type>{app_type}</type><appattach><totallen>999</totallen><fileext>bin</fileext></appattach></appmsg></msg>"
        );
        let (kind, _, _) = parse_message(i64::from(T_APPMSG), xml.as_bytes(), None);
        assert_ne!(
            kind,
            MessageKind::File,
            "app_type {app_type} must not be misclassified as File"
        );
    }

    // 4. Path traversal & hostile filenames in attachment copy must stay strictly inside target_dir
    let tmp = tempfile::tempdir().unwrap();
    let src_file = tmp.path().join("real_source.pdf");
    fs::write(&src_file, b"genuine-courseware-payload").unwrap();

    let target_dir = tmp.path().join("safe_out");
    fs::create_dir_all(&target_dir).unwrap();
    // Pre-existing user file with SAME name but DIFFERENT content must NOT be overwritten
    let pre_existing = target_dir.join("report.pdf");
    fs::write(&pre_existing, b"original-user-precious-file").unwrap();

    let long_name = format!("{}.pdf", "长".repeat(220));
    let entries = vec![
        AttachmentEntry {
            entry_id: "e1".into(),
            source: SourceKind::WeChat,
            session_id: "s1".into(),
            session_title: "群".into(),
            message_id: "m1".into(),
            timestamp_ms: 1_770_000_000_000,
            sender_name: "A".into(),
            is_self: false,
            category: AttachmentCategory::File,
            status: AttachmentStatus::Verified,
            name: "..".into(),
            size_bytes: Some(26),
            md5: None,
            url: None,
            local_path: Some(src_file.display().to_string()),
            candidate_paths: vec![],
            disambiguated_filename: "../../etc/passwd".into(),
            content_preview: String::new(),
            status_reason: None,
        },
        AttachmentEntry {
            entry_id: "e2".into(),
            source: SourceKind::WeChat,
            session_id: "s1".into(),
            session_title: "群".into(),
            message_id: "m2".into(),
            timestamp_ms: 1_770_000_000_000,
            sender_name: "A".into(),
            is_self: false,
            category: AttachmentCategory::File,
            status: AttachmentStatus::Verified,
            name: "..".into(),
            size_bytes: Some(26),
            md5: None,
            url: None,
            local_path: Some(src_file.display().to_string()),
            candidate_paths: vec![],
            disambiguated_filename: "..".into(),
            content_preview: String::new(),
            status_reason: None,
        },
        AttachmentEntry {
            entry_id: "e3".into(),
            source: SourceKind::WeChat,
            session_id: "s1".into(),
            session_title: "群".into(),
            message_id: "m3".into(),
            timestamp_ms: 1_770_000_000_000,
            sender_name: "A".into(),
            is_self: false,
            category: AttachmentCategory::File,
            status: AttachmentStatus::Verified,
            name: "report.pdf".into(),
            size_bytes: Some(26),
            md5: None,
            url: None,
            local_path: Some(src_file.display().to_string()),
            candidate_paths: vec![],
            disambiguated_filename: "report.pdf".into(),
            content_preview: String::new(),
            status_reason: None,
        },
        AttachmentEntry {
            entry_id: "e4".into(),
            source: SourceKind::WeChat,
            session_id: "s1".into(),
            session_title: "群".into(),
            message_id: "m4".into(),
            timestamp_ms: 1_770_000_000_000,
            sender_name: "A".into(),
            is_self: false,
            category: AttachmentCategory::File,
            status: AttachmentStatus::Verified,
            name: long_name.clone(),
            size_bytes: Some(26),
            md5: None,
            url: None,
            local_path: Some(src_file.display().to_string()),
            candidate_paths: vec![],
            disambiguated_filename: long_name,
            content_preview: String::new(),
            status_reason: None,
        },
        // Source file vanished before copy
        AttachmentEntry {
            entry_id: "e5".into(),
            source: SourceKind::WeChat,
            session_id: "s1".into(),
            session_title: "群".into(),
            message_id: "m5".into(),
            timestamp_ms: 1_770_000_000_000,
            sender_name: "A".into(),
            is_self: false,
            category: AttachmentCategory::File,
            status: AttachmentStatus::Verified,
            name: "vanished.pdf".into(),
            size_bytes: Some(10),
            md5: None,
            url: None,
            local_path: Some(tmp.path().join("does_not_exist.pdf").display().to_string()),
            candidate_paths: vec![],
            disambiguated_filename: "vanished.pdf".into(),
            content_preview: String::new(),
            status_reason: None,
        },
    ];

    let plan = preview_attachment_copy(&entries, &target_dir);
    assert_eq!(plan.copyable_count, 4);
    assert_eq!(plan.skipped_count, 1);
    for item in plan.items.iter().filter(|i| i.will_copy) {
        let dest = Path::new(item.target_path.as_deref().unwrap());
        assert_eq!(
            dest.parent(),
            Some(target_dir.as_path()),
            "copied file must NEVER escape target_dir: {}",
            dest.display()
        );
    }

    let report = execute_attachment_copy(&entries, &target_dir).unwrap();
    assert_eq!(report.copied_count, 4);
    assert_eq!(report.skipped_unavailable_count, 1);
    assert!(report.errors.is_empty());
    // Verify pre-existing report.pdf was NEVER overwritten
    assert_eq!(
        fs::read(&pre_existing).unwrap(),
        b"original-user-precious-file"
    );
    assert!(target_dir.join("report__copy2.pdf").is_file());

    // 5. Empty selection & inverted time range / cross-platform same session_id isolation
    let empty_plan = preview_attachment_copy(&[], &target_dir);
    assert_eq!(empty_plan.total_selected, 0);
    assert_eq!(empty_plan.copyable_count, 0);

    let cross_msgs = vec![
        Message {
            id: "f1".into(),
            session_id: "same_id".into(),
            source: SourceKind::WeChat,
            kind: MessageKind::File,
            timestamp_ms: 1000,
            is_self: false,
            sender_id: "u".into(),
            sender_name: "wx".into(),
            content: "[文件] wx_only.pdf".into(),
            media: Some(MediaRef::new(MediaKind::File).with_local_path("wx_only.pdf")),
            raw_type: 49,
        },
        Message {
            id: "f2".into(),
            session_id: "same_id".into(),
            source: SourceKind::QqNt,
            kind: MessageKind::File,
            timestamp_ms: 1000,
            is_self: false,
            sender_id: "u".into(),
            sender_name: "qq".into(),
            content: "[文件] qq_only.pdf".into(),
            media: Some(MediaRef::new(MediaKind::File).with_local_path("qq_only.pdf")),
            raw_type: 3,
        },
    ];
    let wx_only = query_attachments_sync(
        &Archive::Sample(cross_msgs.clone()),
        &[],
        &AttachmentQuery {
            source: Some(SourceKind::WeChat),
            session_id: Some("same_id".into()),
            ..AttachmentQuery::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(wx_only.items.len(), 1);
    assert_eq!(wx_only.items[0].name, "wx_only.pdf");

    let inverted_range = query_attachments_sync(
        &Archive::Sample(cross_msgs),
        &[],
        &AttachmentQuery {
            start_ts_ms: Some(2000),
            end_ts_ms: Some(1000),
            ..AttachmentQuery::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(inverted_range.items.len(), 0);
}

#[tokio::test]
async fn boundary_c_chat_paging_same_ts_special_chars_and_platform_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("index.db");
    let mut store = IndexStore::open(&db_path).unwrap();

    // Same timestamp messages + LIKE/FTS5 hostile characters + identical session_id across WeChat & QQ NT
    let mut wx_msgs: Vec<Message> = (0..10)
        .map(|i| {
            make_msg(
                SourceKind::WeChat,
                "shared_room",
                &format!("same_ts_{i:02}"),
                1_770_000_000_000,
                &format!("同毫秒消息 {i}"),
            )
        })
        .collect();
    wx_msgs.push(make_msg(
        SourceKind::WeChat,
        "shared_room",
        "special_1",
        1_770_000_001_000,
        "折扣 50%_off 'OR 1=1' \"quoted\" (parens) *star* NEAR\\slash 墨",
    ));
    let wx_src = MockSource {
        kind: SourceKind::WeChat,
        sessions: vec![
            make_session(SourceKind::WeChat, "shared_room", "同名群", 11),
            make_session(SourceKind::WeChat, "empty_sess", "空会话", 0),
        ],
        messages: wx_msgs,
    };
    let qq_src = MockSource {
        kind: SourceKind::QqNt,
        sessions: vec![make_session(SourceKind::QqNt, "shared_room", "同名群", 1)],
        messages: vec![make_msg(
            SourceKind::QqNt,
            "shared_room",
            "qq_1",
            1_770_000_002_000,
            "QQ端专属消息内容",
        )],
    };
    store.ingest_source(&wx_src).unwrap();
    store.ingest_source(&qq_src).unwrap();
    drop(store);

    // 1. Cross-platform isolation for identical session_id
    let wx_page = backend::load_session_messages_async(
        db_path.clone(),
        "shared_room".into(),
        SourceKind::WeChat,
        0,
        50,
        SessionPageKind::Latest,
    )
    .await
    .unwrap();
    assert_eq!(wx_page.total, 11);
    assert!(
        wx_page
            .messages
            .iter()
            .all(|m| m.source == SourceKind::WeChat)
    );

    let qq_page = backend::load_session_messages_async(
        db_path.clone(),
        "shared_room".into(),
        SourceKind::QqNt,
        0,
        50,
        SessionPageKind::Latest,
    )
    .await
    .unwrap();
    assert_eq!(qq_page.total, 1);
    assert_eq!(qq_page.messages[0].id, "qq_1");

    // 2. Empty session, OOB offset, limit=0, nonexistent session
    let empty_page = backend::load_session_messages_async(
        db_path.clone(),
        "empty_sess".into(),
        SourceKind::WeChat,
        0,
        50,
        SessionPageKind::Latest,
    )
    .await
    .unwrap();
    assert_eq!(empty_page.total, 0);
    assert!(empty_page.messages.is_empty());

    let oob = backend::load_session_messages_async(
        db_path.clone(),
        "shared_room".into(),
        SourceKind::WeChat,
        9999,
        50,
        SessionPageKind::Older,
    )
    .await
    .unwrap();
    assert!(oob.messages.is_empty());

    let zero_limit = backend::load_session_messages_async(
        db_path.clone(),
        "shared_room".into(),
        SourceKind::WeChat,
        0,
        0,
        SessionPageKind::Latest,
    )
    .await
    .unwrap();
    assert!(zero_limit.messages.is_empty());

    // 3. Hostile search keywords (1-char, 2-char, LIKE wildcards `%`/`_`, FTS5 operators `"`, `*`, `NEAR`, `OR`, SQL quotes)
    for kw in [
        "墨",
        "折扣",
        "50%_off",
        "%",
        "_",
        "'OR 1=1'",
        "\"quoted\"",
        "(parens)",
        "*star*",
        "NEAR\\slash",
    ] {
        let res = Archive::Index(db_path.clone())
            .search(SearchQuery::new(kw))
            .await
            .unwrap_or_else(|e| panic!("search must never error for keyword `{kw}`: {e}"));
        assert!(
            res.hits.iter().any(|h| h.message.id == "special_1"),
            "literal keyword `{kw}` must match special_1"
        );
    }
    // Literal `%` must NOT act as wildcard matching all 12 messages!
    let pct = Archive::Index(db_path.clone())
        .search(SearchQuery::new("%"))
        .await
        .unwrap();
    assert_eq!(pct.total, 1, "escaped `%` must match only literal `%`");
}

#[tokio::test]
async fn boundary_d_agent_scope_hard_wall_and_readonly_sql_adversarial() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("index.db");
    let mut store = IndexStore::open(&db_path).unwrap();
    let src = MockSource {
        kind: SourceKind::WeChat,
        sessions: vec![
            make_session(SourceKind::WeChat, "s_allowed", "允许会话", 1),
            make_session(SourceKind::WeChat, "s_secret", "私密会话", 1),
        ],
        messages: vec![
            Message {
                id: "m_ok".into(),
                session_id: "s_allowed".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: 1_770_000_000_000,
                is_self: false,
                sender_id: "u1".into(),
                sender_name: "甲".into(),
                content: "[文件] 公开.pdf".into(),
                media: Some(MediaRef::new(MediaKind::File).with_local_path("公开.pdf")),
                raw_type: 49,
            },
            Message {
                id: "m_sec".into(),
                session_id: "s_secret".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: 1_770_000_000_000,
                is_self: false,
                sender_id: "u2".into(),
                sender_name: "乙".into(),
                content: "[文件] 绝密.pdf".into(),
                media: Some(MediaRef::new(MediaKind::File).with_local_path("绝密.pdf")),
                raw_type: 49,
            },
        ],
    };
    store.ingest_source(&src).unwrap();
    drop(store);

    let tb = AgentToolBox::open(&db_path).unwrap();
    let valid_scope = Scope {
        source: Some("wechat".into()),
        session_id: Some("s_allowed".into()),
        ..Scope::default()
    };

    // 1. Illegal scopes rejected
    let partial_scope_1 = Scope {
        source: Some("wechat".into()),
        session_id: None,
        ..Scope::default()
    };
    assert!(
        tb.execute_conversation_tool("list_attachments", &serde_json::json!({}), &partial_scope_1)
            .is_err()
    );

    let inverted_scope = Scope {
        source: Some("wechat".into()),
        session_id: Some("s_allowed".into()),
        start_at_ms: Some(2000),
        end_at_ms: Some(1000),
        ..Scope::default()
    };
    assert!(
        tb.execute_conversation_tool("list_attachments", &serde_json::json!({}), &inverted_scope)
            .is_err()
    );

    // 2. Forbidden override parameters rejected
    for forbidden in [
        "session_id",
        "source",
        "start_at_ms",
        "end_at_ms",
        "sql",
        "goals",
    ] {
        let payload = serde_json::json!({ forbidden: "s_secret" });
        assert!(
            tb.execute_conversation_tool("list_attachments", &payload, &valid_scope)
                .is_err(),
            "forbidden arg `{forbidden}` must be rejected"
        );
    }

    // 3. SQL injection attempt inside keyword cannot bypass scope
    let sqli = tb
        .execute_conversation_tool(
            "list_attachments",
            &serde_json::json!({ "keyword": "' OR 1=1 --" }),
            &valid_scope,
        )
        .unwrap();
    assert!(sqli.verbatim_quotes.is_empty());

    // 4. Readonly SQL sandbox blocks every mutating/DDL/PRAGMA/ATTACH/multi-statement attack
    for bad_sql in [
        "INSERT INTO unified_messages VALUES ('wechat','x','s','text',1,0,'u','u','hi',NULL,1)",
        "UPDATE unified_messages SET content='hacked'",
        "DELETE FROM unified_messages",
        "DROP TABLE unified_messages",
        "ALTER TABLE unified_messages ADD COLUMN evil TEXT",
        "CREATE TABLE evil (id INT)",
        "ATTACH DATABASE ':memory:' AS evil",
        "PRAGMA journal_mode = WAL",
        "VACUUM",
        "SELECT COUNT(*) FROM unified_messages; DROP TABLE unified_messages;",
    ] {
        let res = Archive::Index(db_path.clone())
            .query(bad_sql.to_string(), vec![])
            .await;
        assert!(res.is_err(), "readonly SQL sandbox MUST block: {bad_sql}");
    }
}

#[test]
fn boundary_e_notebook_leap_year_svg_limits_and_corruption() {
    // 1. Leap day yearly recurrence: 2024-02-29 -> 2028-02-29
    let leap_start = Local
        .with_ymd_and_hms(2024, 2, 29, 9, 30, 0)
        .single()
        .unwrap();
    let rem_leap = Reminder {
        repeat: Repeat::Yearly,
        when: leap_start.timestamp(),
        title: "闰年纪念日".into(),
    };
    let after_leap = Local
        .with_ymd_and_hms(2024, 3, 1, 0, 0, 0)
        .single()
        .unwrap();
    let next_ts = rem_leap.next_timestamp(after_leap).unwrap();
    let next_dt = Local.timestamp_opt(next_ts, 0).single().unwrap();
    assert_eq!(
        (next_dt.year(), next_dt.month(), next_dt.day()),
        (2028, 2, 29)
    );

    // Once returns None
    let rem_once = Reminder {
        repeat: Repeat::Once,
        when: leap_start.timestamp(),
        title: "一次性".into(),
    };
    assert!(rem_once.next_timestamp(after_leap).is_none());

    // 2. SVG poster edge cases: empty, >250 lines, control chars, XSS, 4-byte emoji
    assert!(poster::journal("2026-12-29", "").is_err());
    assert!(poster::journal("2026-12-29", "   \n\t  ").is_err());
    let too_many_lines = (0..260)
        .map(|i| format!("第 {i} 行"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(poster::journal("2026-12-29", &too_many_lines).is_err());

    let nasty = "庆祝🎉\x00\x07 </text><script>alert('xss' & 1)</script>";
    let svg = poster::journal("2026-12-29", nasty).unwrap();
    assert!(svg.contains("庆祝🎉"));
    assert!(!svg.contains('\x00'));
    assert!(!svg.contains("<script>"));
    assert!(svg.contains("&lt;script&gt;"));

    // 3. Corrupted / zero-byte notebook blocks overwrite
    let dir = tempfile::tempdir().unwrap();
    let zero_nb = dir.path().join("notebook.json");
    fs::write(&zero_nb, b"").unwrap();
    assert!(load_notebook(&zero_nb).problem.is_some());
    assert!(save_notebook(&zero_nb, &Book::default()).is_err());
}

#[tokio::test]
async fn boundary_f_demo_masking_json_validity_and_export_edge_cases() {
    // 1. Masking edge inputs (equal-length deterministic structure-preserving masking)
    assert_eq!(demo::mask_name("", true), "");
    assert_eq!(demo::mask_name("林清禾", true).chars().count(), 3);
    assert_ne!(demo::mask_name("林清禾", true), "林清禾");
    assert_eq!(demo::mask_content("", true), "");
    assert_eq!(demo::mask_content("   ", true), "   ");
    assert!(!demo::mask_content("你好世界12345🎉", true).contains("世界"));

    // 2. Anonymized MCP config must remain strictly valid JSON and not leak real path
    let masked_mcp = demo::mcp_config(true);
    let parsed: serde_json::Value = serde_json::from_str(&masked_mcp)
        .expect("anonymized MCP config snippet must remain valid JSON");
    assert!(parsed.is_object());
    assert!(masked_mcp.contains("<本地归档目录>"));

    // 3. Export edge cases: HTML XSS escaping, CSV commas/quotes/newlines, empty result set
    let dir = tempfile::tempdir().unwrap();
    let msgs = vec![make_msg(
        SourceKind::WeChat,
        "s1",
        "m1",
        1_770_000_000_000,
        "a, \"b\"\n<script>alert(1)</script>",
    )];

    let html_rep = ExportJob {
        archive: Archive::Sample(msgs.clone()),
        query: SearchQuery::new(""),
        name: "xss_test".into(),
        format: ExportFormat::Html,
        out_dir: dir.path().join("html_out"),
        incremental: false,
        anonymize: false,
    }
    .run()
    .await
    .unwrap();
    let html_body = fs::read_to_string(&html_rep.out_path).unwrap();
    assert!(!html_body.contains("<script>alert(1)</script>"));
    assert!(html_body.contains("&lt;script&gt;"));

    let csv_rep = ExportJob {
        archive: Archive::Sample(msgs),
        query: SearchQuery::new(""),
        name: "csv_test".into(),
        format: ExportFormat::Csv,
        out_dir: dir.path().join("csv_out"),
        incremental: false,
        anonymize: false,
    }
    .run()
    .await
    .unwrap();
    assert_eq!(csv_rep.exported_count, 1);

    let empty_rep = ExportJob {
        archive: Archive::Sample(vec![]),
        query: SearchQuery::new(""),
        name: "empty_test".into(),
        format: ExportFormat::Json,
        out_dir: dir.path().join("empty_out"),
        incremental: false,
        anonymize: false,
    }
    .run()
    .await
    .unwrap();
    assert_eq!(empty_rep.exported_count, 0);
}

#[test]
fn boundary_g_media_decoders_handle_corrupt_and_empty_bytes_without_panicking() {
    let key16 = [0x42u8; 16];
    let garbage_cases: &[&[u8]] = &[
        b"",
        b"\x07\x08V2\x08\x07",
        b"\x07\x08V2\x08\x07\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\x01",
        b"random garbage bytes 0123456789",
    ];
    for raw in garbage_cases {
        assert!(decode_v0(raw).is_none());
        assert!(decode_v2(raw, &key16).is_none());
        assert!(decode_image(raw, Some(&key16)).is_none());
        assert!(decrypt_emoticon(raw, &key16).is_none());
    }

    // Scanning a non-existent directory must return an empty MediaStore cleanly
    let store = MediaStore::scan(Path::new("/nonexistent/mosu/wechat/dir/999999"));
    assert!(store.get_file_candidates("any.pdf").is_empty());
}
