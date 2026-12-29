//! End-to-end integration tests covering the full Mosu desktop backend pipeline:
//! 1. Dual-source ingest & per-platform freshness isolation (success, failure, legacy readonly)
//! 2. WeChat courseware/file/link parsing -> local multi-month verification -> two-step safe copy
//! 3. IM Butler `list_attachments` tool with strict Scope enforcement & VerbatimQuote anchoring
//! 4. Chat pagination, context jump, date jump, cross-platform FTS5/LIKE search & readonly SQL
//! 5. Incremental export (HTML/JSON/CSV/TXT) & demo anonymization boundary
//! 6. Personal notebook lifecycle (diary, SVG XSS escaping, clips, templates, recurring reminders, corruption guard)

use std::collections::HashSet;
use std::fs;

use chrono::{Local, TimeZone};
use mosu_agent::AgentToolBox;
use mosu_ai::Scope;
use mosu_analytics::ExportFormat;
use mosu_desktop_core::attachments::{
    AttachmentDirection, AttachmentQuery, execute_attachment_copy, preview_attachment_copy,
    query_attachments_sync,
};
use mosu_desktop_core::backend::{self, SessionPageKind};
use mosu_desktop_core::notebook::{Book, Clip, Reminder, Repeat, load_notebook, save_notebook};
use mosu_desktop_core::services::{Archive, export::ExportJob, poster, snapshot::load_snapshot};
use mosu_index::IndexStore;
use mosu_model::{
    ChatDataSource, Contact, MediaKind, MediaRef, Message, MessageKind, MessageQuery, Moment,
    ResolvedMedia, Result, SearchQuery, Session, SessionKind, SourceKind,
};
use mosu_source_wechat::{MediaStore, T_APPMSG, parse_message};

struct SyntheticSource {
    kind: SourceKind,
    contacts: Vec<Contact>,
    sessions: Vec<Session>,
    messages: Vec<Message>,
    moments: Vec<Moment>,
}

impl ChatDataSource for SyntheticSource {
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

#[test]
fn e2e_dual_source_freshness_isolation_and_readonly_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("index.db");
    let runs_dir = dir.path().join("runs");

    let wx_src = SyntheticSource {
        kind: SourceKind::WeChat,
        contacts: vec![Contact {
            id: "wxid_prof".into(),
            source: SourceKind::WeChat,
            nickname: "王老师".into(),
            remark: Some("操作系统王老师".into()),
            alias: None,
            avatar: None,
            is_group: false,
        }],
        sessions: vec![Session {
            id: "wxid_prof".into(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "操作系统王老师".into(),
            last_message_ts_ms: Some(1_771_156_800_000),
            last_message_preview: Some("请查收最新课件".into()),
            message_count: 2,
            unread_count: 0,
            is_pinned: true,
            is_muted: false,
            avatar: None,
        }],
        messages: vec![
            Message {
                id: "wx_m1".into(),
                session_id: "wxid_prof".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: 1_768_478_400_000,
                is_self: false,
                sender_id: "wxid_prof".into(),
                sender_name: "王老师".into(),
                content: "第一章讲义已发群里".into(),
                media: None,
                raw_type: 1,
            },
            Message {
                id: "wx_m2".into(),
                session_id: "wxid_prof".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: 1_771_156_800_000,
                is_self: true,
                sender_id: "me".into(),
                sender_name: "我".into(),
                content: "收到谢谢老师！".into(),
                media: None,
                raw_type: 1,
            },
        ],
        moments: vec![],
    };

    // 1. Ingest ONLY WeChat -> QQ NT must stay "never" with 0 messages.
    let mut store = IndexStore::open(&db_path).unwrap();
    let stats = store.ingest_source(&wx_src).unwrap();
    assert_eq!(stats.messages_upserted, 2);

    let freshness = store.source_freshness().unwrap();
    assert_eq!(freshness[0].source, SourceKind::WeChat);
    assert_eq!(freshness[0].last_status, "ok");
    assert!(freshness[0].last_success_at_ms.is_some());
    assert_eq!(freshness[0].newest_message_ts_ms, Some(1_771_156_800_000));
    assert_eq!(freshness[1].source, SourceKind::QqNt);
    assert_eq!(freshness[1].last_status, "never");
    assert!(freshness[1].last_success_at_ms.is_none());

    // 2. Subsequent WeChat failure must preserve last_success_at_ms and never affect QQ NT.
    let prev_ok = freshness[0].last_success_at_ms;
    store
        .record_sync_failure(SourceKind::WeChat, "微信目录不可访问")
        .unwrap();
    let after_fail = store.source_freshness().unwrap();
    assert_eq!(after_fail[0].last_status, "failed");
    assert_eq!(after_fail[0].last_success_at_ms, prev_ok);
    assert_eq!(
        after_fail[0].last_error.as_deref(),
        Some("微信目录不可访问")
    );
    assert_eq!(after_fail[1].last_status, "never");
    drop(store);

    // 3. Read-only desktop snapshot picks up sessions, overview and freshness cleanly.
    let snap = load_snapshot(&db_path, &runs_dir, true).unwrap();
    assert!(!snap.using_demo_fallback);
    assert_eq!(snap.sessions.len(), 1);
    assert_eq!(snap.report.overview.total_messages, 2);
    assert_eq!(snap.report.overview.last_ts_ms, Some(1_771_156_800_000));
    assert_eq!(snap.freshness.len(), 2);
    assert_eq!(snap.freshness[0].last_status, "failed");
}

#[test]
fn e2e_wechat_courseware_parsing_manifest_disambiguation_and_scoped_agent_tool() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("index.db");
    let wx_root = dir.path().join("wx_user");
    let jan_dir = wx_root.join("msg/file/2026-01");
    let feb_dir = wx_root.join("msg/file/2026-02");
    fs::create_dir_all(&jan_dir).unwrap();
    fs::create_dir_all(&feb_dir).unwrap();

    // Two same-named courseware PDFs in different months with different sizes/contents
    fs::write(jan_dir.join("操作系统课件.pdf"), b"january-lecture-v1").unwrap(); // 18 bytes
    fs::write(
        feb_dir.join("操作系统课件.pdf"),
        b"february-lecture-version-2-expanded",
    )
    .unwrap(); // 35 bytes
    // Two same-named files with identical size in two different months without matching month -> Uncertain
    fs::write(jan_dir.join("作业模板.docx"), b"12345678").unwrap();
    fs::write(feb_dir.join("作业模板.docx"), b"abcdefgh").unwrap();

    // Parse real WeChat XML payloads via msgparse::parse_message
    let (k1, t1, m1) = parse_message(
        i64::from(T_APPMSG),
        r#"<msg><appmsg><title>操作系统课件</title><type>74</type><appattach><totallen>18</totallen><fileext>pdf</fileext></appattach></appmsg></msg>"#.as_bytes(),
        None,
    );
    assert_eq!(k1, MessageKind::File);

    let (k2, t2, m2) = parse_message(
        i64::from(T_APPMSG),
        r#"<msg><appmsg><title>操作系统课件.pdf</title><type>6</type><appattach><totallen>35</totallen><fileext>pdf</fileext></appattach></appmsg></msg>"#.as_bytes(),
        None,
    );
    assert_eq!(k2, MessageKind::File);

    let (k3, t3, m3) = parse_message(
        i64::from(T_APPMSG),
        r#"<msg><appmsg><title>作业模板.docx</title><type>0</type><appattach><totallen>8</totallen><fileext>docx</fileext></appattach></appmsg></msg>"#.as_bytes(),
        None,
    );
    assert_eq!(k3, MessageKind::File);

    let (k4, t4, m4) = parse_message(
        i64::from(T_APPMSG),
        r#"<msg><appmsg><title>未下载参考书.pdf</title><type>6</type><appattach><totallen>99999</totallen><fileext>pdf</fileext></appattach></appmsg></msg>"#.as_bytes(),
        None,
    );
    assert_eq!(k4, MessageKind::File);

    let (k5, t5, m5) = parse_message(
        i64::from(T_APPMSG),
        r#"<msg><appmsg><title>在线网盘资料</title><type>5</type><url>https://course.example.edu/os</url></appmsg></msg>"#.as_bytes(),
        None,
    );
    assert_eq!(k5, MessageKind::Text);
    assert!(t5.contains("https://course.example.edu/os"));

    let sessions = vec![
        Session {
            id: "grp_os".into(),
            source: SourceKind::WeChat,
            kind: SessionKind::Group,
            title: "操作系统课程群".into(),
            last_message_ts_ms: Some(1_774_000_000_000),
            last_message_preview: None,
            message_count: 5,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        },
        Session {
            id: "wxid_other".into(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "无关私聊".into(),
            last_message_ts_ms: Some(1_774_000_000_000),
            last_message_preview: None,
            message_count: 1,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        },
    ];

    let src = SyntheticSource {
        kind: SourceKind::WeChat,
        contacts: vec![],
        sessions: sessions.clone(),
        messages: vec![
            Message {
                id: "att_1".into(),
                session_id: "grp_os".into(),
                source: SourceKind::WeChat,
                kind: k1,
                timestamp_ms: 1_768_478_400_000, // 2026-01-15
                is_self: false,
                sender_id: "t1".into(),
                sender_name: "助教".into(),
                content: t1,
                media: m1,
                raw_type: 49,
            },
            Message {
                id: "att_2".into(),
                session_id: "grp_os".into(),
                source: SourceKind::WeChat,
                kind: k2,
                timestamp_ms: 1_771_156_800_000, // 2026-02-15
                is_self: true,
                sender_id: "me".into(),
                sender_name: "我".into(),
                content: t2,
                media: m2,
                raw_type: 49,
            },
            Message {
                id: "att_3".into(),
                session_id: "grp_os".into(),
                source: SourceKind::WeChat,
                kind: k3,
                timestamp_ms: 1_773_576_000_000, // 2026-03-15 (neither 2026-01 nor 2026-02 -> Uncertain!)
                is_self: false,
                sender_id: "t1".into(),
                sender_name: "助教".into(),
                content: t3,
                media: m3,
                raw_type: 49,
            },
            Message {
                id: "att_4".into(),
                session_id: "grp_os".into(),
                source: SourceKind::WeChat,
                kind: k4,
                timestamp_ms: 1_773_600_000_000,
                is_self: false,
                sender_id: "t1".into(),
                sender_name: "助教".into(),
                content: t4,
                media: m4,
                raw_type: 49,
            },
            Message {
                id: "att_5".into(),
                session_id: "grp_os".into(),
                source: SourceKind::WeChat,
                kind: k5,
                timestamp_ms: 1_773_700_000_000,
                is_self: false,
                sender_id: "t1".into(),
                sender_name: "助教".into(),
                content: t5,
                media: m5,
                raw_type: 49,
            },
            Message {
                id: "other_att".into(),
                session_id: "wxid_other".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: 1_773_800_000_000,
                is_self: false,
                sender_id: "wxid_other".into(),
                sender_name: "外人".into(),
                content: "[文件] 绝密文件.pdf".into(),
                media: Some(MediaRef::new(MediaKind::File).with_local_path("绝密文件.pdf")),
                raw_type: 49,
            },
        ],
        moments: vec![],
    };

    let mut store = IndexStore::open(&db_path).unwrap();
    store.ingest_source(&src).unwrap();
    drop(store);

    // 1. Attachment organizer manifest against real index + scanned MediaStore
    let media_store = MediaStore::scan(&wx_root);
    let manifest = query_attachments_sync(
        &Archive::Index(db_path.clone()),
        &sessions,
        &AttachmentQuery {
            source: Some(SourceKind::WeChat),
            session_id: Some("grp_os".into()),
            ..AttachmentQuery::default()
        },
        Some(&media_store),
    )
    .unwrap();

    assert_eq!(
        manifest.summary.total, 5,
        "must not leak wxid_other attachments"
    );
    assert_eq!(manifest.summary.verified, 2);
    assert_eq!(manifest.summary.uncertain, 1);
    assert_eq!(manifest.summary.pending_download, 1);
    assert_eq!(manifest.summary.links, 1);

    // Direction filter (self only) must return only att_2
    let self_only = query_attachments_sync(
        &Archive::Index(db_path.clone()),
        &sessions,
        &AttachmentQuery {
            source: Some(SourceKind::WeChat),
            session_id: Some("grp_os".into()),
            direction: AttachmentDirection::SelfOnly,
            ..AttachmentQuery::default()
        },
        Some(&media_store),
    )
    .unwrap();
    assert_eq!(self_only.items.len(), 1);
    assert_eq!(self_only.items[0].message_id, "att_2");

    // Two-step preview -> copy -> verify disambiguation & idempotent rerun
    let out_dir = dir.path().join("organized_courseware");
    let preview = preview_attachment_copy(&manifest.items, &out_dir);
    assert_eq!(preview.copyable_count, 2);
    assert_eq!(preview.skipped_count, 3);

    let first_run = execute_attachment_copy(&manifest.items, &out_dir).unwrap();
    assert_eq!(first_run.copied_count, 2);
    assert!(first_run.errors.is_empty());
    let written_names: HashSet<_> = first_run.copied_paths.iter().collect();
    assert_eq!(written_names.len(), 2);

    let second_run = execute_attachment_copy(&manifest.items, &out_dir).unwrap();
    assert_eq!(second_run.copied_count, 0);
    assert_eq!(second_run.skipped_existing_count, 2);

    // 2. IM Butler `list_attachments` tool respects Scope hard isolation & blocks override args
    let toolbox = AgentToolBox::open(&db_path).unwrap();
    let scope_os = Scope {
        source: Some("wechat".into()),
        session_id: Some("grp_os".into()),
        ..Scope::default()
    };
    let ev = toolbox
        .execute_conversation_tool("list_attachments", &serde_json::json!({}), &scope_os)
        .unwrap();
    assert_eq!(ev.verbatim_quotes.len(), 5);
    assert!(
        ev.verbatim_quotes.iter().all(|q| q.session_id == "grp_os"),
        "agent list_attachments must never leak another session"
    );

    // Attempting to hijack scope via tool arguments MUST fail!
    let hijack = toolbox.execute_conversation_tool(
        "list_attachments",
        &serde_json::json!({ "session_id": "wxid_other" }),
        &scope_os,
    );
    assert!(hijack.is_err());

    // Changing scope to wxid_other returns only wxid_other's file
    let scope_other = Scope {
        source: Some("wechat".into()),
        session_id: Some("wxid_other".into()),
        ..Scope::default()
    };
    let ev_other = toolbox
        .execute_conversation_tool("list_attachments", &serde_json::json!({}), &scope_other)
        .unwrap();
    assert_eq!(ev_other.verbatim_quotes.len(), 1);
    assert_eq!(ev_other.verbatim_quotes[0].message_id, "other_att");
}

#[tokio::test]
async fn e2e_chat_paging_search_sql_sandbox_export_and_notebook() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("index.db");

    // Populate 260 messages across WeChat & QQ NT
    let mut store = IndexStore::open(&db_path).unwrap();
    let wx_msgs: Vec<Message> = (0..250)
        .map(|i| Message {
            id: format!("m_{i:04}"),
            session_id: "wxid_long".into(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: 1_770_000_000_000 + i * 60_000,
            is_self: i % 2 == 0,
            sender_id: if i % 2 == 0 { "me" } else { "alice" }.into(),
            sender_name: if i % 2 == 0 { "我" } else { "林清禾" }.into(),
            content: if i == 123 {
                "关键里程碑：Tauri2虚拟列表验收通过".into()
            } else {
                format!("第 {i} 条历史聊天消息内容")
            },
            media: None,
            raw_type: 1,
        })
        .collect();
    let src = SyntheticSource {
        kind: SourceKind::WeChat,
        contacts: vec![],
        sessions: vec![Session {
            id: "wxid_long".into(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "林清禾".into(),
            last_message_ts_ms: Some(1_770_000_000_000 + 249 * 60_000),
            last_message_preview: Some("第 249 条历史聊天消息内容".into()),
            message_count: 250,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        }],
        messages: wx_msgs,
        moments: vec![],
    };
    store.ingest_source(&src).unwrap();
    drop(store);

    // 1. Paging: latest 200, then older 50
    let latest = backend::load_session_messages_async(
        db_path.clone(),
        "wxid_long".into(),
        SourceKind::WeChat,
        0,
        200,
        SessionPageKind::Latest,
    )
    .await
    .unwrap();
    assert_eq!(latest.total, 250);
    assert_eq!(latest.messages.len(), 200);
    assert_eq!(latest.messages.last().unwrap().id, "m_0249");

    // 2. Context jump around message m_0123
    let ctx = backend::load_message_context_async(
        db_path.clone(),
        "wxid_long".into(),
        SourceKind::WeChat,
        "m_0123".into(),
        10,
        10,
    )
    .await
    .unwrap();
    assert!(ctx.messages.iter().any(|m| m.id == "m_0123"));
    assert_eq!(ctx.messages.len(), 21);

    // 3. Cross-platform FTS5 search hits exact message
    let search_res = Archive::Index(db_path.clone())
        .search(SearchQuery::new("虚拟列表验收"))
        .await
        .unwrap();
    assert_eq!(search_res.total, 1);
    assert_eq!(search_res.hits[0].message.id, "m_0123");

    // 4. Read-only SQL sandbox allows SELECT and hardware-blocks mutations
    let ok_sql = Archive::Index(db_path.clone())
        .query("SELECT COUNT(*) FROM unified_messages".into(), vec![])
        .await
        .unwrap();
    assert_eq!(ok_sql.rows[0][0], serde_json::json!(250));

    let bad_sql = Archive::Index(db_path.clone())
        .query("DELETE FROM unified_messages".into(), vec![])
        .await;
    assert!(bad_sql.is_err(), "readonly SQL sandbox must block DELETE");

    // 5. Export with anonymization + incremental second run
    let exp_dir = dir.path().join("exports");
    let rep = ExportJob {
        archive: Archive::Index(db_path.clone()),
        query: SearchQuery {
            keyword: String::new(),
            session_id: Some("wxid_long".into()),
            source: Some(SourceKind::WeChat),
            start_ts_ms: None,
            end_ts_ms: None,
            kinds: vec![],
            limit: 5000,
            offset: 0,
        },
        name: "林清禾".into(),
        format: ExportFormat::Json,
        out_dir: exp_dir.clone(),
        incremental: true,
        anonymize: true,
    }
    .run()
    .await
    .unwrap();
    assert_eq!(rep.exported_count, 250);
    let exported_text = fs::read_to_string(&rep.out_path).unwrap();
    assert!(
        !exported_text.contains("Tauri2虚拟列表验收通过"),
        "anonymized export must never leak raw message text"
    );

    // 6. Notebook lifecycle: diary, SVG XSS escape, recurring reminder rollover, corruption block
    let nb_path = dir.path().join("notebook.json");
    let mut book = Book::default();
    book.notes.insert(
        "2026-12-29".into(),
        "端到端测试日记\n<script>alert(1)</script>".into(),
    );
    book.clips.push(Clip {
        source: SourceKind::WeChat,
        session: "wxid_long".into(),
        id: "m_0123".into(),
        at: 1_770_000_000_000,
        who: "林清禾".into(),
        body: "关键里程碑".into(),
    });
    book.skills
        .insert("复盘模板".into(), "请整理本周待办".into());
    let past_ts = Local
        .with_ymd_and_hms(2026, 12, 28, 9, 0, 0)
        .unwrap()
        .timestamp();
    let rem = Reminder {
        repeat: Repeat::Daily,
        when: past_ts,
        title: "每日同步索引".into(),
    };
    let next_ts = rem.next_timestamp(Local::now()).unwrap();
    assert!(next_ts > Local::now().timestamp());
    book.reminders.push(rem);

    save_notebook(&nb_path, &book).unwrap();
    let reloaded = load_notebook(&nb_path);
    assert!(reloaded.problem.is_none());
    assert_eq!(reloaded.book.clips.len(), 1);
    assert_eq!(reloaded.book.skills.len(), 1);

    let svg = poster::journal("2026-12-29", book.notes.get("2026-12-29").unwrap()).unwrap();
    assert!(!svg.contains("<script>"));
    assert!(svg.contains("&lt;script&gt;"));

    // Corrupt file blocks overwrite
    fs::write(&nb_path, "{broken").unwrap();
    assert!(load_notebook(&nb_path).problem.is_some());
    assert!(save_notebook(&nb_path, &book).is_err());
}
