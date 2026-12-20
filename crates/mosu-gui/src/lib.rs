//! Pure-Rust cross-platform native desktop GUI for Mosu built on Iced 0.14.
//!
//! Zero WebView, Node.js, or Python runtime dependencies.

pub mod backend;
pub mod demo;
mod services;
pub mod state;
pub mod theme;
pub mod views;

pub use state::{Message, MosuApp, NavTab, SourceFilter, WindowKind};
pub use theme::{DesignTokens, ThemeMode, default_cjk_font, load_system_cjk_font_bytes};

/// Launches the native Iced 0.14 desktop application with native IME support.
pub fn run() -> iced::Result {
    let mut app = iced::daemon(MosuApp::boot, MosuApp::update, MosuApp::view)
        .title(MosuApp::title)
        .theme(MosuApp::theme)
        .subscription(MosuApp::subscription)
        .default_font(default_cjk_font());

    for font_bytes in load_system_cjk_font_bytes() {
        app = app.font(font_bytes);
    }

    app.run()
}

#[cfg(test)]
mod tests {
    mod flows;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::backend::{SessionMessagePage, SessionPageKind};
    use mosu_agent::LANE_COLORS;
    use mosu_index::{IndexStore, ReadOnlySqlSandbox};
    use mosu_model::{
        ChatDataSource, Contact, MediaKind, MediaRef, Message as ChatMessage, MessageKind,
        MessageQuery, Moment, MomentComment, ResolvedMedia, Result, SearchHit, Session,
        SessionKind, SourceKind,
    };

    use crate::demo;
    use crate::state::{
        Message, MosuApp, NavTab, SourceFilter, WindowKind, build_sample_branch_tree,
        builtin_emoji_tokens, strip_builtin_emoji_tokens,
    };
    use crate::state::{SessionKey, search::Event as SearchEvent};
    use crate::theme::{DesignTokens, ThemeMode, hex_color};
    use crate::views::agent::layout_branch_tree;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempWorkDir(PathBuf);

    impl TempWorkDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("mosu_gui_test_{tag}_{}_{seq}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn db_path(&self) -> PathBuf {
            self.0.join("unified.db")
        }

        fn runs_dir(&self) -> PathBuf {
            self.0.join("runs")
        }
    }

    impl Drop for TempWorkDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // Drive real Iced tasks in tests without starting a display server or touching
    // the system clipboard. Queued completions run through the same root reducer.
    async fn dispatch(app: &mut MosuApp, message: Message) {
        use futures_util::StreamExt;
        let mut pending = vec![app.update(message)];
        while let Some(task) = pending.pop() {
            if let Some(mut stream) = iced_runtime::task::into_stream(task) {
                while let Some(action) = stream.next().await {
                    if let iced_runtime::Action::Output(message) = action {
                        pending.push(app.update(message));
                    }
                }
            }
        }
    }

    struct MockSource {
        kind: SourceKind,
        contacts: Vec<Contact>,
        sessions: Vec<Session>,
        messages: Vec<ChatMessage>,
    }

    impl ChatDataSource for MockSource {
        fn source_kind(&self) -> SourceKind {
            self.kind
        }

        fn list_sessions(&self) -> Result<Vec<Session>> {
            Ok(self.sessions.clone())
        }

        fn list_contacts(&self) -> Result<Vec<Contact>> {
            Ok(self.contacts.clone())
        }

        fn query_messages(&self, query: &MessageQuery) -> Result<Vec<ChatMessage>> {
            Ok(self
                .messages
                .iter()
                .filter(|m| query.source.is_none_or(|s| m.source == s))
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
    }

    struct MomentSource(Vec<Moment>);

    impl ChatDataSource for MomentSource {
        fn source_kind(&self) -> SourceKind {
            SourceKind::WeChat
        }

        fn list_sessions(&self) -> Result<Vec<Session>> {
            Ok(Vec::new())
        }

        fn list_contacts(&self) -> Result<Vec<Contact>> {
            Ok(Vec::new())
        }

        fn query_messages(&self, _query: &MessageQuery) -> Result<Vec<ChatMessage>> {
            Ok(Vec::new())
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
            Ok(self.0.clone())
        }
    }

    fn seed_real_index_db(db_path: &std::path::Path) {
        let mut store = IndexStore::open(db_path).expect("open IndexStore");
        let wechat = MockSource {
            kind: SourceKind::WeChat,
            contacts: vec![Contact {
                id: "wxid_alice".into(),
                source: SourceKind::WeChat,
                nickname: "Alice".into(),
                remark: Some("爱丽丝".into()),
                alias: None,
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "wxid_alice".into(),
                source: SourceKind::WeChat,
                kind: SessionKind::Direct,
                title: "爱丽丝".into(),
                last_message_ts_ms: Some(1_740_000_200_000),
                last_message_preview: Some("分布式架构全文检索".into()),
                message_count: 2,
                unread_count: 0,
                is_pinned: true,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![
                ChatMessage {
                    id: "wx_1".into(),
                    session_id: "wxid_alice".into(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_740_000_100_000,
                    is_self: false,
                    sender_id: "wxid_alice".into(),
                    sender_name: "爱丽丝".into(),
                    content: "今天讨论分布式架构和全文检索索引".into(),
                    media: None,
                    raw_type: 1,
                },
                ChatMessage {
                    id: "wx_2".into(),
                    session_id: "wxid_alice".into(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_740_000_200_000,
                    is_self: true,
                    sender_id: "wxid_me".into(),
                    sender_name: "我".into(),
                    content: "下午一起喝咖啡测试 Rust GUI".into(),
                    media: None,
                    raw_type: 1,
                },
            ],
        };

        let qq = MockSource {
            kind: SourceKind::QqNt,
            contacts: vec![Contact {
                id: "qq_bob".into(),
                source: SourceKind::QqNt,
                nickname: "Bob".into(),
                remark: Some("鲍勃".into()),
                alias: None,
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "qq_group_1".into(),
                source: SourceKind::QqNt,
                kind: SessionKind::Group,
                title: "Rust 研发群".into(),
                last_message_ts_ms: Some(1_740_000_300_000),
                last_message_preview: Some("分布式架构压测".into()),
                message_count: 1,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![ChatMessage {
                id: "qq_1".into(),
                session_id: "qq_group_1".into(),
                source: SourceKind::QqNt,
                kind: MessageKind::Text,
                timestamp_ms: 1_740_000_300_000,
                is_self: false,
                sender_id: "qq_bob".into(),
                sender_name: "鲍勃".into(),
                content: "QQ 群里也在做分布式架构压测".into(),
                media: None,
                raw_type: 1,
            }],
        };

        store.ingest_source(&wechat).expect("ingest wechat");
        store.ingest_source(&qq).expect("ingest qq");
    }

    #[test]
    fn design_tokens_light_dark_and_eight_color_lane_palette() {
        let light = DesignTokens::light();
        let dark = DesignTokens::dark();

        assert_eq!(light.mode, ThemeMode::Light);
        assert_eq!(dark.mode, ThemeMode::Dark);
        assert_ne!(light.bg_canvas, dark.bg_canvas);
        assert_ne!(light.text_primary, dark.text_primary);
        assert_ne!(light.bubble_self_bg, dark.bubble_self_bg);

        assert_eq!(light.lane_palette.len(), 8);
        for (idx, hex) in LANE_COLORS.iter().enumerate() {
            assert_eq!(light.lane_color(idx), hex_color(hex));
            assert_eq!(dark.lane_color(idx), hex_color(hex));
        }
        // Modulo wrap-around
        assert_eq!(light.lane_color(8), light.lane_color(0));
        assert_eq!(dark.lane_color(9), dark.lane_color(1));

        // Text roles remain readable across the bespoke rail, hero and card
        // surfaces in both themes.
        let contrast = |a: iced::Color, b: iced::Color| {
            let linear = |channel: f32| {
                if channel <= 0.04045 {
                    channel / 12.92
                } else {
                    ((channel + 0.055) / 1.055).powf(2.4)
                }
            };
            let luminance = |color: iced::Color| {
                0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
            };
            let (hi, lo) = {
                let l1 = luminance(a);
                let l2 = luminance(b);
                (l1.max(l2) + 0.05, l1.min(l2) + 0.05)
            };
            hi / lo
        };
        for tokens in [light, dark] {
            assert!(contrast(tokens.text_primary, tokens.bg_card) >= 4.5);
            assert!(contrast(tokens.text_muted, tokens.bg_card) >= 3.0);
            assert!(contrast(tokens.text_on_rail, tokens.bg_rail) >= 4.5);
            assert!(contrast(tokens.text_on_hero, tokens.bg_hero) >= 4.5);
            assert!(contrast(iced::Color::WHITE, tokens.accent_action) >= 4.5);
        }
    }

    #[test]
    fn archive_counts_use_grouping_and_remain_exact() {
        assert_eq!(crate::views::format_count(0), "0");
        assert_eq!(crate::views::format_count(999), "999");
        assert_eq!(crate::views::format_count(1_000), "1,000");
        assert_eq!(crate::views::format_count(677_742), "677,742");
        assert_eq!(crate::views::format_count(12_345_678), "12,345,678");
    }

    #[test]
    fn embedded_app_icon_decodes_at_128_square() {
        let icon = crate::state::window_icon().expect("embedded Mosu icon must decode");
        let (rgba, size) = icon.into_raw();
        assert_eq!(size.width, 128);
        assert_eq!(size.height, 128);
        assert_eq!(rgba.len(), 128 * 128 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
    }

    #[test]
    fn demo_masker_preserves_length_structure_and_tags() {
        // Disabled -> exact passthrough
        assert_eq!(demo::mask_name("张伟", false), "张伟");
        assert_eq!(
            demo::mask_path("/home/alice/unified.db", false),
            "/home/alice/unified.db"
        );
        assert_eq!(demo::mask_content("喝咖啡 [旺柴]", false), "喝咖啡 [旺柴]");

        // Equal-length deterministic name redaction
        let m1 = demo::mask_name("张伟Alice", true);
        let m2 = demo::mask_name("张伟Alice", true);
        assert_eq!(m1, m2);
        assert_eq!(m1.chars().count(), "张伟Alice".chars().count());
        assert_ne!(m1, "张伟Alice");

        // Path redaction preserves separators and extension
        let masked_path = demo::mask_path("/home/baimo/mosu/unified.db", true);
        assert!(masked_path.starts_with('/'));
        assert!(masked_path.ends_with(".db"));
        assert_eq!(masked_path.matches('/').count(), 4);
        assert!(!masked_path.contains("baimo"));

        // Content redaction preserves [旺柴] tag and exact char count
        let raw_msg = "周末去喝咖啡聊架构，太棒了！[旺柴]";
        let masked_msg = demo::mask_content(raw_msg, true);
        assert_eq!(masked_msg.chars().count(), raw_msg.chars().count());
        assert!(masked_msg.ends_with("[旺柴]"));
        assert!(masked_msg.contains('，'));
        assert!(masked_msg.contains('！'));
        assert_ne!(masked_msg, raw_msg);
    }

    #[test]
    fn app_state_machine_navigation_theme_and_demo_toggle() {
        let tmp = TempWorkDir::new("nav");
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());

        assert_eq!(app.active_tab, NavTab::Home);
        assert_eq!(app.theme_mode, ThemeMode::Light);
        let main_id = iced::window::Id::unique();
        app.windows.insert(main_id, WindowKind::Main);
        app.demo_mode = true;
        app.reply_draft = "不应在演示截图泄露的草稿".to_string();
        app.search.query = "私人关键词".to_string();
        app.bot_input = "私人输入".to_string();
        app.bot_draft_reply = "私人候选回复".to_string();
        app.clone_session_id = "private-session-id".to_string();
        app.agent_question = "私人问题".to_string();
        app.memory_input = "私人记忆".to_string();
        app.agent_action_target = "private:123456".to_string();
        app.agent_action_text = "私人外发正文".to_string();
        app.agent_action_media_path = "/home/private/file.png".to_string();

        for tab in NavTab::ALL {
            let _ = app.update(Message::SelectTab(tab));
            assert_eq!(app.active_tab, tab);
            assert!(app.title(main_id).contains(tab.label()));
            assert_eq!(app.windows.len(), 1);
            let _ = app.view(main_id);
        }

        let _ = app.update(Message::ToggleTheme);
        assert_eq!(app.theme_mode, ThemeMode::Dark);
        let _ = app.update(Message::ToggleTheme);
        assert_eq!(app.theme_mode, ThemeMode::Light);

        let before_demo = app.demo_mode;
        let _ = app.update(Message::ToggleDemoMode);
        assert_eq!(app.demo_mode, !before_demo);
    }

    #[test]
    fn builtin_emoji_token_extraction_and_stripping() {
        let content = "好玩[旺柴] [图片] [礼物]";
        let tokens = builtin_emoji_tokens(content);
        assert_eq!(tokens, vec!["旺柴".to_string(), "礼物".to_string()]);
        let known: std::collections::HashSet<String> = tokens.into_iter().collect();
        assert_eq!(strip_builtin_emoji_tokens(content, &known), "好玩 [图片] ");
    }

    #[test]
    fn browse_pagination_and_search_jump_state() {
        let tmp = TempWorkDir::new("browse_state");
        assert_eq!(crate::state::DEFAULT_BROWSE_PAGE_SIZE, 200);
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        app.using_demo_fallback = false;
        app.selected_session = Some(SessionKey {
            id: "wxid_alice".into(),
            source: SourceKind::WeChat,
        });
        app.session_messages_loading = true;
        app.session_message_total = 60;
        app.session_messages = vec![browse_message("wx_3", 3), browse_message("wx_4", 4)];

        let page = SessionMessagePage {
            session_id: "wxid_alice".into(),
            source: SourceKind::WeChat,
            messages: vec![browse_message("wx_1", 1), browse_message("wx_2", 2)],
            total: 60,
            kind: SessionPageKind::Older,
        };
        let _ = app.update(Message::SessionMessagesLoaded(
            app.browse_request,
            Box::new(page),
        ));
        let ids: Vec<&str> = app.session_messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["wx_1", "wx_2", "wx_3", "wx_4"]);
        assert_eq!(app.session_message_total, 60);

        let hit = SearchHit {
            message: browse_message("wx_4", 4),
            snippet: None,
            score: None,
        };
        let _ = app.update(Message::OpenSearchHit(Box::new(hit)));
        assert_eq!(app.active_tab, NavTab::Browse);
        assert_eq!(
            app.selected_session.as_ref().map(|s| s.id.as_str()),
            Some("wxid_alice")
        );
        assert_eq!(
            app.selected_session.as_ref().map(|s| s.source),
            Some(SourceKind::WeChat)
        );
        assert_eq!(app.highlighted_message_id.as_deref(), Some("wx_4"));
        assert!(app.session_messages.is_empty());
        assert!(app.session_messages_loading);

        let mut qq_hit_msg = browse_message("qq_5", 5);
        qq_hit_msg.source = SourceKind::QqNt;
        qq_hit_msg.session_id = "qq_group_1".into();
        let _ = app.update(Message::OpenSearchHit(Box::new(SearchHit {
            message: qq_hit_msg,
            snippet: None,
            score: None,
        })));
        assert_eq!(
            app.selected_session.as_ref().map(|s| s.id.as_str()),
            Some("qq_group_1")
        );
        assert_eq!(
            app.selected_session.as_ref().map(|s| s.source),
            Some(SourceKind::QqNt)
        );
    }

    #[tokio::test]
    async fn session_pagination_is_source_aware_and_200_wide() {
        let tmp = TempWorkDir::new("page200");
        let session_id = "shared_session".to_string();
        let make_source = |source: SourceKind, base_ts: i64, tag: &str| {
            let messages = (0..450)
                .map(|idx| ChatMessage {
                    id: format!("m_{idx:04}"),
                    session_id: session_id.clone(),
                    source,
                    kind: MessageKind::Text,
                    timestamp_ms: base_ts + i64::from(idx) * 1_000,
                    is_self: false,
                    sender_id: format!("{tag}_sender"),
                    sender_name: tag.to_string(),
                    content: format!("{tag} message {idx}"),
                    media: None,
                    raw_type: 1,
                })
                .collect::<Vec<_>>();
            MockSource {
                kind: source,
                contacts: Vec::new(),
                sessions: vec![Session {
                    id: session_id.clone(),
                    source,
                    kind: SessionKind::Direct,
                    title: tag.to_string(),
                    last_message_ts_ms: messages.last().map(|m| m.timestamp_ms),
                    last_message_preview: messages.last().map(|m| m.content.clone()),
                    message_count: messages.len() as u64,
                    unread_count: 0,
                    is_pinned: false,
                    is_muted: false,
                    avatar: None,
                }],
                messages,
            }
        };

        let mut store = IndexStore::open(tmp.db_path()).expect("open index");
        store
            .ingest_source(&make_source(
                SourceKind::WeChat,
                1_740_000_000_000,
                "wechat",
            ))
            .expect("ingest wechat");
        store
            .ingest_source(&make_source(SourceKind::QqNt, 1_750_000_000_000, "qq"))
            .expect("ingest qq");
        drop(store);

        let latest = crate::backend::load_session_messages_async(
            tmp.db_path(),
            session_id.clone(),
            SourceKind::QqNt,
            0,
            200,
            SessionPageKind::Latest,
        )
        .await
        .expect("load latest qq page");
        assert_eq!(latest.total, 450);
        assert_eq!(latest.source, SourceKind::QqNt);
        assert_eq!(latest.messages.len(), 200);
        assert!(latest.messages.iter().all(|m| m.source == SourceKind::QqNt));
        assert!(
            latest
                .messages
                .windows(2)
                .all(|pair| pair[0].timestamp_ms <= pair[1].timestamp_ms)
        );
        assert_eq!(
            latest.messages.first().unwrap().timestamp_ms,
            1_750_000_250_000
        );
        assert_eq!(
            latest.messages.last().unwrap().timestamp_ms,
            1_750_000_449_000
        );

        let older = crate::backend::load_session_messages_async(
            tmp.db_path(),
            session_id,
            SourceKind::QqNt,
            200,
            200,
            SessionPageKind::Older,
        )
        .await
        .expect("load older qq page");
        assert_eq!(older.messages.len(), 200);
        assert!(older.messages.iter().all(|m| m.source == SourceKind::QqNt));
        assert_eq!(
            older.messages.first().unwrap().timestamp_ms,
            1_750_000_050_000
        );
        assert_eq!(
            older.messages.last().unwrap().timestamp_ms,
            1_750_000_249_000
        );

        let combined: std::collections::HashSet<_> = latest
            .messages
            .iter()
            .chain(older.messages.iter())
            .map(|m| m.id.clone())
            .collect();
        assert_eq!(combined.len(), 400, "pages must not repeat messages");

        let wechat = crate::backend::load_session_messages_async(
            tmp.db_path(),
            "shared_session".into(),
            SourceKind::WeChat,
            0,
            200,
            SessionPageKind::Latest,
        )
        .await
        .expect("load wechat page");
        assert!(
            wechat
                .messages
                .iter()
                .all(|m| m.source == SourceKind::WeChat)
        );
        assert_eq!(
            wechat.messages.first().unwrap().timestamp_ms,
            1_740_000_250_000
        );
    }

    #[test]
    #[ignore = "requires a local MOSU_REAL_INDEX_DB and matching source data"]
    fn real_index_session_pages_are_200_and_non_overlapping_when_configured() {
        let path = PathBuf::from(
            std::env::var_os("MOSU_REAL_INDEX_DB")
                .expect("set MOSU_REAL_INDEX_DB for real-data checks"),
        );
        assert!(path.is_file(), "the requested index must exist");
        let store = IndexStore::open_readonly(&path).expect("open real index");
        let sandbox = ReadOnlySqlSandbox::open(&path).expect("open read-only sandbox");
        for (source_name, source) in [("wechat", SourceKind::WeChat), ("qqnt", SourceKind::QqNt)] {
            let sql = format!(
                "SELECT source, session_id, COUNT(*) AS n \
                 FROM unified_messages \
                 WHERE source = '{source_name}' \
                 GROUP BY source, session_id \
                 HAVING n >= 450 \
                 ORDER BY RANDOM() LIMIT 10"
            );
            let result = sandbox
                .execute_readonly_sql(&sql, 10)
                .expect("sample real sessions");
            assert_eq!(
                result.rows.len(),
                10,
                "need 10 {source_name} sessions with >=450 messages"
            );

            for row in result.rows {
                let row_source = match row[0].as_str().unwrap_or_default() {
                    "qqnt" => SourceKind::QqNt,
                    "wechat" => SourceKind::WeChat,
                    other => panic!("unknown source {other}"),
                };
                assert_eq!(row_source, source);
                let session_id = row[1].as_str().expect("session id").to_owned();
                let first = store
                    .messages_for_session(source, &session_id, 200, 0)
                    .expect("first real page");
                let second = store
                    .messages_for_session(source, &session_id, 200, 200)
                    .expect("second real page");
                assert_eq!(first.len(), 200, "{source:?}/{session_id} first page");
                assert_eq!(second.len(), 200, "{source:?}/{session_id} second page");
                assert!(
                    first
                        .windows(2)
                        .all(|pair| pair[0].timestamp_ms <= pair[1].timestamp_ms),
                    "{source:?}/{session_id} first page order"
                );
                assert!(
                    second
                        .windows(2)
                        .all(|pair| pair[0].timestamp_ms <= pair[1].timestamp_ms),
                    "{source:?}/{session_id} second page order"
                );
                let first_ids: std::collections::HashSet<_> =
                    first.iter().map(|message| message.id.as_str()).collect();
                assert!(
                    second
                        .iter()
                        .all(|message| !first_ids.contains(message.id.as_str())),
                    "{source:?}/{session_id} pages overlap"
                );
                assert!(
                    second.last().unwrap().timestamp_ms <= first.first().unwrap().timestamp_ms,
                    "{source:?}/{session_id} older page boundary"
                );
                println!("{source_name} {session_id}: two 200-message pages OK");
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a local MOSU_REAL_INDEX_DB and matching source data"]
    async fn real_media_samples_resolve_when_configured() {
        let path = PathBuf::from(
            std::env::var_os("MOSU_REAL_INDEX_DB")
                .expect("set MOSU_REAL_INDEX_DB for real-data checks"),
        );
        assert!(path.is_file(), "the requested index must exist");
        for source in [SourceKind::WeChat, SourceKind::QqNt] {
            let report = crate::backend::verify_real_media_samples(path.clone(), source, 10)
                .await
                .expect("real media verification");
            println!("{source:?}: {report:?}");
            assert_eq!(report.sessions, 10, "{source:?} sampled sessions");
            // WeChat media is fully local and must resolve 10/10. QQ references can
            // point at images not downloaded by the client, so the hard floor is 1
            // locally present sample while missing references remain explicit.
            let minimum = if source == SourceKind::WeChat { 10 } else { 1 };
            assert!(
                report.resolved >= minimum,
                "{source:?} resolved only {}/{} (minimum {minimum}): {:?}",
                report.resolved,
                report.sessions,
                report.errors
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a local MOSU_REAL_INDEX_DB and matching source data"]
    async fn real_wechat_voice_silk_samples_decode_when_configured() {
        let path = PathBuf::from(
            std::env::var_os("MOSU_REAL_INDEX_DB")
                .expect("set MOSU_REAL_INDEX_DB for real-data checks"),
        );
        assert!(path.is_file(), "the requested index must exist");
        let report = crate::backend::verify_real_voice_samples(path, 10)
            .await
            .expect("real voice verification");
        println!("voice: {report:?}");
        assert_eq!(report.samples, 10);
        assert!(
            report.decoded >= 8,
            "decoded only {}/{}: {:?}",
            report.decoded,
            report.samples,
            report.errors
        );
        assert!(report.pcm_bytes > 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a local MOSU_REAL_INDEX_DB and matching source data"]
    async fn real_analytics_session_filter_when_configured() {
        let path = PathBuf::from(
            std::env::var_os("MOSU_REAL_INDEX_DB")
                .expect("set MOSU_REAL_INDEX_DB for real-data checks"),
        );
        assert!(path.is_file(), "the requested index must exist");
        let sandbox = ReadOnlySqlSandbox::open(&path).unwrap();
        let result = sandbox
            .execute_readonly_sql(
                "SELECT source, session_id, COUNT(*) AS n FROM unified_messages \
                 GROUP BY source, session_id HAVING n >= 500 ORDER BY RANDOM() LIMIT 1",
                1,
            )
            .unwrap();
        let row = &result.rows[0];
        let source = if row[0].as_str() == Some("qqnt") {
            SourceKind::QqNt
        } else {
            SourceKind::WeChat
        };
        let session_id = row[1].as_str().unwrap().to_string();
        let snapshot = crate::backend::compute_analytics_async(
            path,
            Some(source),
            Some(session_id.clone()),
            None,
            None,
            vec![MessageKind::Text, MessageKind::Quote],
        )
        .await
        .expect("real analytics");
        println!("analytics {source:?}/{session_id}: {snapshot:?}");
        assert!(snapshot.sampled_messages >= 200);
        assert_eq!(
            snapshot.overview.total_messages as usize,
            snapshot.sampled_messages
        );
        assert!(snapshot.user_profile.is_some());
    }

    fn browse_message(id: &str, minute: i64) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            session_id: "wxid_alice".into(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: 1_740_000_000_000 + minute * 60_000,
            is_self: false,
            sender_id: "wxid_alice".into(),
            sender_name: "爱丽丝".into(),
            content: format!("message {id}"),
            media: None,
            raw_type: 1,
        }
    }

    #[tokio::test]
    async fn app_readonly_sql_sandbox_allows_select_and_blocks_writes() {
        let tmp = TempWorkDir::new("sql");
        seed_real_index_db(&tmp.db_path());

        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        assert!(!app.using_demo_fallback);
        assert_eq!(app.overview.total_messages, 3);

        // Allowed read-only SELECT
        let _ = app.update(Message::SqlInputChanged(
            "SELECT source, COUNT(*) AS cnt FROM unified_messages GROUP BY source ORDER BY cnt DESC"
                .to_string(),
        ));
        dispatch(&mut app, Message::ExecuteSql).await;
        assert!(app.sql_error.is_none(), "SELECT should succeed");
        let res = app.sql_result.as_ref().expect("sql result present");
        assert_eq!(res.columns, vec!["source", "cnt"]);
        assert_eq!(res.row_count, 2);

        // Forbidden write SQL must be rejected by SQLite Authorizer
        for forbidden in [
            "DELETE FROM unified_messages",
            "UPDATE unified_messages SET content = 'pwned'",
            "DROP TABLE unified_messages",
            "PRAGMA query_only = OFF",
        ] {
            let _ = app.update(Message::SqlInputChanged(forbidden.to_string()));
            dispatch(&mut app, Message::ExecuteSql).await;
            assert!(
                app.sql_result.is_none(),
                "write SQL must not return rows: {forbidden}"
            );
            let err = app
                .sql_error
                .as_deref()
                .expect("write SQL must set sql_error");
            assert!(
                err.contains("Authorizer"),
                "error should report Authorizer denial: {err}"
            );
        }
    }

    #[tokio::test]
    async fn app_fts5_cross_platform_search_and_source_filtering() {
        let tmp = TempWorkDir::new("fts");
        seed_real_index_db(&tmp.db_path());

        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());

        // Cross-platform search hits both WeChat and QQ NT
        let _ = app.update(Message::Search(SearchEvent::Input(
            "分布式架构".to_string(),
        )));
        dispatch(&mut app, Message::Search(SearchEvent::Execute)).await;
        assert_eq!(app.search.result.total, 2);
        assert_eq!(app.search.result.hits.len(), 2);

        // Filter to QQ NT only
        dispatch(
            &mut app,
            Message::Search(SearchEvent::Source(SourceFilter::QqNt)),
        )
        .await;
        assert_eq!(app.search.result.total, 1);
        assert_eq!(app.search.result.hits[0].message.source, SourceKind::QqNt);

        // Filter to WeChat only
        dispatch(
            &mut app,
            Message::Search(SearchEvent::Source(SourceFilter::WeChat)),
        )
        .await;
        assert_eq!(app.search.result.total, 1);
        assert_eq!(app.search.result.hits[0].message.source, SourceKind::WeChat);
    }

    #[test]
    fn branch_tree_canvas_layout_preserves_lanes_hierarchy_and_states() {
        let tree = build_sample_branch_tree();
        let laid_out = layout_branch_tree(&tree, 900.0, 220.0);

        // 3 roots + 2 children = 5 nodes
        assert_eq!(laid_out.len(), 5);
        // Must contain adopted, delivered, and unsettled nodes
        assert!(laid_out.iter().any(|n| n.adopted));
        assert!(laid_out.iter().any(|n| n.delivered && !n.adopted));
        assert!(laid_out.iter().any(|n| !n.settled));

        // Child nodes must sit to the right of their parents and inherit parent's lane
        for node in &laid_out {
            if let Some(pi) = node.parent_index {
                let parent = &laid_out[pi];
                assert!(
                    node.x > parent.x,
                    "child x ({}) must be > parent x ({})",
                    node.x,
                    parent.x
                );
                assert_eq!(node.lane, parent.lane, "child must inherit parent lane");
            }
        }
    }

    #[test]
    fn bot_style_checker_and_dual_model_routing_updates() {
        let tmp = TempWorkDir::new("bot_settings");
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());

        // AI-tone banned phrase must be rejected
        let _ = app.update(Message::BotDraftChanged(
            "很高兴为您服务！总而言之，希望这对你有帮助！".to_string(),
        ));
        let bad = app.bot_check_result.as_ref().expect("check result");
        assert!(!bad.passed);
        assert!(!bad.violations.is_empty());

        // Natural short reply passes
        let _ = app.update(Message::BotDraftChanged("行 先歇会儿明天再聊".to_string()));
        let good = app.bot_check_result.as_ref().expect("check result");
        assert!(good.passed);

        // Same collect & write model triggers self-review status
        let _ = app.update(Message::CollectModelChanged("deepseek-chat".to_string()));
        let _ = app.update(Message::WriteModelChanged("deepseek-chat".to_string()));
        let _ = app.update(Message::ApplyStageRouting);
        assert!(app.stage_routing.same_model_configured());
        assert!(!app.stage_routing.distinct_configured_model());

        // Distinct models trigger heterogeneous cross-check
        let _ = app.update(Message::WriteModelChanged("claude-sonnet-4".to_string()));
        let _ = app.update(Message::ApplyStageRouting);
        assert!(app.stage_routing.distinct_configured_model());
    }

    #[test]
    fn config_roundtrip_preserves_cli_and_unknown_fields() {
        let tmp = TempWorkDir::new("config_roundtrip");
        let cfg_path = tmp.0.join("config.json");
        let raw = r#"{
  "db_path": "/data/wechat",
  "qqnt_db_path": "/data/nt_msg.db",
  "index_path": "/data/index.db",
  "dispatch_token": "tok-123",
  "custom_cli_flag": true,
  "llm": {
    "base_url": "https://api.example.com/v1",
    "api_key": "sk-test",
    "model": "deepseek-chat",
    "protocol": "anthropic_messages",
    "bot_model": "gpt-4o-mini",
    "legacy_llm_opt": 42
  }
}"#;
        std::fs::write(&cfg_path, raw).expect("write config");

        let cfg = crate::backend::GuiConfig::load_from(&cfg_path).expect("load config");
        assert_eq!(cfg.db_path.as_deref(), Some("/data/wechat"));
        assert_eq!(cfg.qqnt_db_path.as_deref(), Some("/data/nt_msg.db"));
        assert_eq!(
            cfg.extra.get("custom_cli_flag"),
            Some(&serde_json::json!(true))
        );
        let llm = cfg.llm.as_ref().expect("llm section");
        assert_eq!(llm.protocol, mosu_agent::ApiProtocol::AnthropicMessages);
        assert_eq!(llm.bot_model.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(
            llm.extra.get("legacy_llm_opt"),
            Some(&serde_json::json!(42))
        );

        let saved_path = tmp.0.join("saved.json");
        cfg.save_to(&saved_path).expect("save config");
        let reloaded = crate::backend::GuiConfig::load_from(&saved_path).expect("reload");
        assert_eq!(reloaded, cfg);
    }

    #[test]
    fn legacy_camel_case_llm_config_hydrates_gateway_roles() {
        let tmp = TempWorkDir::new("legacy_llm_config");
        let cfg_path = tmp.0.join("config.json");
        let raw = r#"{
  "current": "default",
  "accounts": {"default": {"dbPath": "/legacy/wechat"}},
  "llm": {
    "baseUrl": "http://127.0.0.1:3008/v1",
    "apiKey": "local-zcode-key",
    "model": "deepseek-v4.1-flash",
    "protocol": "openai_chat",
    "write_model": "deepseek-v4.1-flash",
    "reply_model": "deepseek-v4.1-flash"
  }
}"#;
        std::fs::write(&cfg_path, raw).expect("write config");

        let cfg = crate::backend::GuiConfig::load_from(&cfg_path).expect("load legacy config");
        let llm = cfg.llm.expect("llm section");
        assert_eq!(llm.base_url.as_deref(), Some("http://127.0.0.1:3008/v1"));
        assert_eq!(llm.api_key.as_deref(), Some("local-zcode-key"));
        assert_eq!(llm.model.as_deref(), Some("deepseek-v4.1-flash"));
        assert_eq!(llm.write_model.as_deref(), Some("deepseek-v4.1-flash"));
        assert_eq!(llm.reply_model.as_deref(), Some("deepseek-v4.1-flash"));
    }

    #[test]
    fn dsh_protocol_switch_and_model_role_assignment() {
        let tmp = TempWorkDir::new("dsh_protocol");
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());

        for proto in mosu_agent::ApiProtocol::ALL {
            let _ = app.update(Message::LlmProtocolChanged(proto));
            assert_eq!(app.llm_protocol, proto);
        }

        let detected = vec![
            mosu_agent::DetectedModel {
                id: "deepseek-reasoner".to_string(),
                family: Some(mosu_agent::ModelFamilyId::DeepSeek),
                display_name: "deepseek-reasoner".to_string(),
            },
            mosu_agent::DetectedModel {
                id: "claude-sonnet-4".to_string(),
                family: Some(mosu_agent::ModelFamilyId::Claude),
                display_name: "claude-sonnet-4".to_string(),
            },
            mosu_agent::DetectedModel {
                id: "gpt-4o-mini".to_string(),
                family: Some(mosu_agent::ModelFamilyId::Gpt),
                display_name: "gpt-4o-mini".to_string(),
            },
        ];
        let _ = app.update(Message::LlmBaseUrlChanged(
            "https://example.invalid/v1".into(),
        ));
        let _ = app.update(Message::DetectModels);
        let _ = app.update(Message::ModelsDetected(1, Ok(detected)));
        assert_eq!(app.detected_models.len(), 3);
        assert_eq!(app.model_catalog.total_models, 3);

        let _ = app.update(Message::AssignCollectModel("deepseek-reasoner".to_string()));
        let _ = app.update(Message::AssignWriteModel("claude-sonnet-4".to_string()));
        let _ = app.update(Message::AssignBotModel("gpt-4o-mini".to_string()));
        assert_eq!(app.collect_model_input, "deepseek-reasoner");
        assert_eq!(app.write_model_input, "claude-sonnet-4");
        assert_eq!(app.bot_model_input, "gpt-4o-mini");
        assert!(app.stage_routing.distinct_configured_model());
    }

    #[test]
    fn all_eleven_tabs_navigation_and_moments_fallback() {
        let tmp = TempWorkDir::new("tabs_moments");
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        assert_eq!(NavTab::ALL.len(), 13);
        let main_id = iced::window::Id::unique();
        app.windows.insert(main_id, WindowKind::Main);

        for tab in NavTab::ALL {
            let _ = app.update(Message::SelectTab(tab));
            assert_eq!(app.active_tab, tab);
            assert_eq!(
                app.windows.len(),
                1,
                "rail navigation stays in the main shell"
            );
            let _ = app.view(main_id);
        }

        // Sample fallback populates moments
        assert!(!app.moments.is_empty());
        // Missing DB returns empty from load_moments_from_db without error
        assert!(crate::backend::load_moments_from_db(&tmp.db_path()).is_empty());
    }

    #[tokio::test]
    async fn export_center_queries_full_database_and_tracks_incremental_state() {
        let tmp = TempWorkDir::new("export_center");
        seed_real_index_db(&tmp.db_path());
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());

        let export_dir = tmp.0.join("exports");
        let _ = app.update(Message::ExportDirChanged(export_dir.display().to_string()));
        let _ = app.update(Message::ExportFormatChanged(
            mosu_analytics::ExportFormat::Html,
        ));
        let _ = app.update(Message::StartExportCenter);
        assert!(app.export_exporting);
        let report = crate::backend::export_chat_records_async(
            tmp.db_path(),
            "__all__".to_string(),
            None,
            "全部会话".to_string(),
            mosu_analytics::ExportFormat::Html,
            export_dir.clone(),
            false,
            None,
            None,
            Vec::new(),
        )
        .await
        .expect("export all");
        assert_eq!(report.exported_count, 3);
        let _ = app.update(Message::ExportCompleted(Ok(report)));
        assert!(!app.export_exporting);
        let status = app.export_status.as_deref().unwrap_or("");
        assert!(
            status.contains("已导出 3 条消息"),
            "unexpected status: {status}"
        );
        let html = export_dir.join("mosu_全部会话.html");
        assert!(html.exists());
        assert!(
            std::fs::read_to_string(&html)
                .expect("read html")
                .contains("今天讨论分布式架构")
        );

        // Incremental export creates .mosu_export_state.json
        let report = crate::backend::export_chat_records_async(
            tmp.db_path(),
            "__all__".to_string(),
            None,
            "全部会话".to_string(),
            mosu_analytics::ExportFormat::Json,
            export_dir.clone(),
            true,
            None,
            None,
            Vec::new(),
        )
        .await
        .expect("incremental export");
        assert_eq!(report.exported_count, 3);
        assert!(export_dir.join(".mosu_export_state.json").exists());
        assert!(export_dir.join("mosu_全部会话.json").exists());
    }

    #[tokio::test]
    async fn bulk_export_and_advanced_search_do_not_use_preview_cache() {
        let tmp = TempWorkDir::new("bulk_export_search");
        let base_ts = 1_740_000_000_000i64;
        let messages = (0..550)
            .map(|index| ChatMessage {
                id: format!("bulk_{index}"),
                session_id: "bulk_session".to_string(),
                source: SourceKind::WeChat,
                kind: if index % 5 == 0 {
                    MessageKind::Image
                } else {
                    MessageKind::Text
                },
                timestamp_ms: base_ts + index * 1_000,
                is_self: index % 2 == 0,
                sender_id: "wxid_bulk".to_string(),
                sender_name: "批量测试".to_string(),
                content: format!("项目批量消息 {index}"),
                media: None,
                raw_type: 1,
            })
            .collect::<Vec<_>>();
        {
            let mut store = IndexStore::open(tmp.db_path()).expect("open index");
            store
                .ingest_source(&MockSource {
                    kind: SourceKind::WeChat,
                    contacts: Vec::new(),
                    sessions: vec![Session {
                        id: "bulk_session".to_string(),
                        source: SourceKind::WeChat,
                        kind: SessionKind::Direct,
                        title: "批量会话".to_string(),
                        last_message_ts_ms: Some(base_ts + 549_000),
                        last_message_preview: Some("项目批量消息 549".to_string()),
                        message_count: 550,
                        unread_count: 0,
                        is_pinned: false,
                        is_muted: false,
                        avatar: None,
                    }],
                    messages,
                })
                .expect("ingest bulk");
        }

        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        assert_eq!(app.sessions.len(), 1);
        assert!(
            app.all_messages.len() < 550,
            "startup cache should stay bounded"
        );

        let export_dir = tmp.0.join("bulk_exports");
        let report = crate::backend::export_chat_records_async(
            tmp.db_path(),
            "bulk_session".to_string(),
            Some(SourceKind::WeChat),
            "批量会话".to_string(),
            mosu_analytics::ExportFormat::Txt,
            export_dir.clone(),
            false,
            None,
            None,
            Vec::new(),
        )
        .await
        .expect("export full session");
        assert_eq!(report.exported_count, 550);
        let exported = std::fs::read_to_string(export_dir.join("mosu_批量会话.txt"))
            .expect("read exported txt");
        assert_eq!(exported.matches("项目批量消息").count(), 550);

        let range_report = crate::backend::export_chat_records_async(
            tmp.db_path(),
            "bulk_session".to_string(),
            Some(SourceKind::WeChat),
            "批量会话".to_string(),
            mosu_analytics::ExportFormat::Txt,
            tmp.0.join("range_exports"),
            false,
            Some(base_ts + 10_000),
            Some(base_ts + 29_999),
            Vec::new(),
        )
        .await
        .expect("export date range");
        assert_eq!(range_report.exported_count, 20);

        let kind_report = crate::backend::export_chat_records_async(
            tmp.db_path(),
            "__all__".to_string(),
            Some(SourceKind::WeChat),
            "仅图片".to_string(),
            mosu_analytics::ExportFormat::Txt,
            tmp.0.join("kind_exports"),
            false,
            None,
            None,
            vec![MessageKind::Image],
        )
        .await
        .expect("export media kind filter");
        assert_eq!(kind_report.exported_count, 110);

        let _ = app.update(Message::Search(SearchEvent::Input("项目".to_string())));
        dispatch(&mut app, Message::Search(SearchEvent::Execute)).await;
        assert_eq!(app.search.result.total, 550);
        assert_eq!(app.search.result.hits.len(), 50);
        assert!(app.search.result.truncated);
        dispatch(&mut app, Message::Search(SearchEvent::More)).await;
        assert_eq!(app.search.result.hits.len(), 100);

        dispatch(
            &mut app,
            Message::Search(SearchEvent::Kind(crate::state::AnalyticsKindFilter::Media)),
        )
        .await;
        assert_eq!(app.search.result.total, 110);
        assert!(
            app.search
                .result
                .hits
                .iter()
                .all(|hit| hit.message.kind == MessageKind::Image)
        );

        let _ = app.update(Message::Search(SearchEvent::Start(
            "not-a-date".to_string(),
        )));
        dispatch(&mut app, Message::Search(SearchEvent::Execute)).await;
        assert!(app.search.error.is_some());
        assert!(app.search.result.hits.is_empty());
    }

    #[test]
    fn moments_loader_preserves_media_and_preview_state() {
        let tmp = TempWorkDir::new("moments_media");
        seed_real_index_db(&tmp.db_path());
        let moment = Moment {
            id: "moment_1".to_string(),
            source: SourceKind::WeChat,
            author_id: "wxid_alice".to_string(),
            author_name: "爱丽丝".to_string(),
            timestamp_ms: 1_740_000_500_000,
            content: "带图动态".to_string(),
            media: vec![
                MediaRef::new(MediaKind::Image).with_md5("4e437d6e900b5fb8213068d1d4131393"),
            ],
            likes: vec!["Bob".to_string()],
            comments: vec![MomentComment {
                author_id: "bob".to_string(),
                author_name: Some("Bob".to_string()),
                content: "好看".to_string(),
                timestamp_ms: Some(1_740_000_510_000),
            }],
        };
        {
            let mut store = IndexStore::open(tmp.db_path()).expect("open index");
            store
                .ingest_source(&MomentSource(vec![moment]))
                .expect("ingest moments");
        }

        let loaded = crate::backend::load_moments_from_db(&tmp.db_path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].media.len(), 1);
        assert_eq!(
            loaded[0].media[0].md5.as_deref(),
            Some("4e437d6e900b5fb8213068d1d4131393")
        );

        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        assert_eq!(app.moments.len(), 1);
        let _ = app.update(Message::MomentFilterChanged("带图".to_string()));
        let _ = app.update(Message::ToggleMomentMediaOnly);
        let _ = crate::views::moments::view(&app, app.theme_mode.tokens());
        let _ = app.update(Message::OpenMomentMedia {
            key: crate::state::MediaKey::moment(&app.moments[0], 0),
            kind: MediaKind::Image,
            caption: "带图动态".to_string(),
        });
        assert_eq!(
            app.media_preview
                .as_ref()
                .map(|preview| (preview.key.id.as_str(), preview.key.moment_index)),
            Some(("moment_1", Some(0)))
        );
    }

    #[test]
    fn annual_report_html_is_offline_and_can_be_anonymized() {
        let tmp = TempWorkDir::new("annual_report");
        let snapshot = crate::backend::AnalyticsSnapshot {
            overview: mosu_analytics::OverviewStats {
                total_messages: 12_345,
                my_messages: 6_000,
                total_sessions: 42,
                total_contacts: 88,
                first_ts_ms: None,
                last_ts_ms: None,
                by_source: mosu_analytics::SourceDistribution {
                    wechat: 7_000,
                    qqnt: 5_345,
                },
            },
            time_distribution: mosu_analytics::TimeDistribution {
                hourly: (0..24)
                    .map(|hour| mosu_analytics::HourBucket {
                        hour,
                        count: if hour == 20 { 9_999 } else { 100 },
                    })
                    .collect(),
                weekday: vec![
                    mosu_analytics::WeekdayBucket {
                        weekday: 0,
                        name: "周日".to_string(),
                        count: 500,
                    },
                    mosu_analytics::WeekdayBucket {
                        weekday: 1,
                        name: "周一".to_string(),
                        count: 9_000,
                    },
                ],
                monthly: vec![
                    mosu_analytics::MonthBucket {
                        month: "2026-01".to_string(),
                        count: 1_000,
                    },
                    mosu_analytics::MonthBucket {
                        month: "2026-12".to_string(),
                        count: 11_345,
                    },
                ],
                total: 12_345,
            },
            top_sessions: vec![mosu_analytics::SessionRank {
                session_id: "private-session".to_string(),
                source: SourceKind::WeChat,
                title: "私密会话标题".to_string(),
                message_count: 10_000,
                my_message_count: 5_000,
                last_ts_ms: None,
            }],
            top_keywords: vec![mosu_analytics::KeywordCount {
                word: "私密关键词".to_string(),
                count: 321,
            }],
            sentiment_summary: mosu_analytics::SentimentSummary {
                avg_score: 0.42,
                positive: 80,
                negative: 5,
                neutral: 15,
                positive_rate: 0.8,
                negative_rate: 0.05,
                top_positive_words: Vec::new(),
                top_negative_words: Vec::new(),
            },
            user_profile: None,
            sampled_messages: 12_345,
        };

        let raw_path =
            crate::backend::export_annual_report_html("2026", &snapshot, &tmp.0.join("raw"), false)
                .expect("export raw annual report");
        let raw = std::fs::read_to_string(raw_path).expect("read raw report");
        assert!(raw.contains("2026 年度回顾"));
        assert!(raw.contains("12345"));
        assert!(raw.contains("私密会话标题"));
        assert!(raw.contains("私密关键词"));
        assert!(!raw.contains("<script"));
        assert!(!raw.contains("https://"));

        let masked_path = crate::backend::export_annual_report_html(
            "2026",
            &snapshot,
            &tmp.0.join("masked"),
            true,
        )
        .expect("export masked annual report");
        let masked = std::fs::read_to_string(masked_path).expect("read masked report");
        assert!(masked.contains("演示脱敏版"));
        assert!(!masked.contains("私密会话标题"));
        assert!(!masked.contains("私密关键词"));
        assert!(!masked.contains("private-session"));
    }

    #[test]
    fn agent_run_markdown_export_contains_audit_and_supports_redaction() {
        let tmp = TempWorkDir::new("agent_export");
        let branches = mosu_agent::BranchTree::default();
        let audit = mosu_agent::NumberAuditReport::default();
        let contract = mosu_agent::ContractReport::default();
        let record = mosu_agent::RunRecord {
            context_notices: vec![],
            id: "run-test-20261216".to_string(),
            question: "私密问题：统计某联系人".to_string(),
            raw_answer: "私密回答正文".to_string(),
            answer: "私密回答正文".to_string(),
            status: mosu_agent::RunStatus::Completed,
            source: "unit-test".to_string(),
            created_at_ms: 1_740_000_000_000,
            saved_at_ms: 1_740_000_001_000,
            elapsed_ms: 1_250,
            model_routing: mosu_agent::StageModelRouting::single_model("deepseek-test"),
            steps: Vec::new(),
            evidence: Vec::new(),
            primary_numbers: std::collections::BTreeSet::new(),
            relay_numbers: std::collections::BTreeSet::new(),
            branches,
            settlement: mosu_agent::SettlementReport::default(),
            number_audit: audit,
            contract,
            error: None,
        };
        let raw_path = crate::backend::export_run_markdown(&record, &tmp.0.join("raw"), false)
            .expect("raw markdown");
        let raw = std::fs::read_to_string(raw_path).expect("read raw markdown");
        assert!(raw.contains("# Mosu IM 管家运行记录"));
        assert!(raw.contains("私密问题：统计某联系人"));
        assert!(raw.contains("私密回答正文"));
        assert!(raw.contains("deepseek-test"));
        assert!(raw.contains("## 证据清单"));

        let masked_path = crate::backend::export_run_markdown(&record, &tmp.0.join("masked"), true)
            .expect("masked markdown");
        let masked = std::fs::read_to_string(masked_path).expect("read masked markdown");
        assert!(masked.contains("演示脱敏版"));
        assert!(!masked.contains("私密问题"));
        assert!(!masked.contains("私密回答正文"));
    }

    #[test]
    fn annual_report_action_locks_global_year_scope() {
        let tmp = TempWorkDir::new("annual_state");
        seed_real_index_db(&tmp.db_path());
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        app.analytics_source = SourceFilter::WeChat;
        app.analytics_scope = crate::state::AnalyticsScope::Session;
        app.analytics_session_id = "private-session".to_string();
        app.analytics_kind_filter = crate::state::AnalyticsKindFilter::Media;
        app.annual_report_year = "2026".to_string();
        let _ = app.update(Message::GenerateAnnualReport);
        assert_eq!(app.annual_report_active_year.as_deref(), Some("2026"));
        assert_eq!(app.analytics_scope, crate::state::AnalyticsScope::Global);
        assert_eq!(app.analytics_source, SourceFilter::All);
        assert_eq!(
            app.analytics_kind_filter,
            crate::state::AnalyticsKindFilter::All
        );
        assert_eq!(app.analytics_start_date, "2026-01-01");
        assert_eq!(app.analytics_end_date, "2026-12-31");
        assert!(app.analytics_request.is_running());
        let _ = app.update(Message::RunAnalytics);
        assert!(app.annual_report_active_year.is_none());
    }

    #[test]
    fn source_scan_preserves_existing_valid_paths() {
        let tmp = TempWorkDir::new("source_scan");
        seed_real_index_db(&tmp.db_path());
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        let valid_dir = tmp.0.join("valid_wechat");
        let valid_db = tmp.0.join("valid_nt_msg.db");
        std::fs::create_dir_all(&valid_dir).expect("create valid wechat dir");
        std::fs::write(&valid_db, b"placeholder").expect("create qq db placeholder");
        app.wechat_data_path = valid_dir.display().to_string();
        app.qqnt_data_path = valid_db.display().to_string();

        let _ = app.update(Message::ScanWeChatDirs);
        let _ = app.update(Message::ScanQqNtDbs);
        assert_eq!(app.wechat_data_path, valid_dir.display().to_string());
        assert_eq!(app.qqnt_data_path, valid_db.display().to_string());
    }

    #[test]
    fn shell_shortcuts_layout_and_chat_draft_reset() {
        let tmp = TempWorkDir::new("shell_controls");
        seed_real_index_db(&tmp.db_path());
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        let main_id = iced::window::Id::unique();
        app.windows.insert(main_id, WindowKind::Main);

        let _ = app.update(Message::SelectTab(NavTab::Browse));
        assert_eq!(app.active_tab, NavTab::Browse);

        let _ = app.update(Message::OpenCommand);
        assert!(app.command_open);
        let _ = app.update(Message::CommandFilterChanged("agent".to_string()));
        assert_eq!(app.command_target(), NavTab::Agent);
        let _ = app.update(Message::CloseCommand);
        assert!(!app.command_open);

        assert!(app.layout.context_open);
        let _ = app.update(Message::ToggleLayoutContext);
        assert!(!app.layout.context_open);
        assert_eq!(app.layout.panes.len(), 1);
        let _ = app.update(Message::ToggleLayoutContext);
        assert!(app.layout.context_open);
        assert_eq!(app.layout.panes.len(), 2);

        let _ = app.update(Message::ToggleReplyPanel);
        let _ = app.update(Message::UseReplySuggestion("稍后回复".to_string()));
        assert!(!app.reply_panel_open);
        assert_eq!(app.reply_draft, "稍后回复");
        let next = app
            .sessions
            .iter()
            .find(|session| {
                app.selected_session
                    .as_ref()
                    .is_none_or(|key| key.id != session.id || key.source != session.source)
            })
            .expect("a second session to switch to");
        let _ = app.update(Message::SelectSession {
            session_id: next.id.clone(),
            source: next.source,
        });
        assert!(!app.reply_panel_open);
        assert!(app.reply_draft.is_empty());
        assert!(app.reply_suggestions.is_empty());

        app.agent_loading = true;
        let _ = app.update(Message::StopAgent);
        assert!(!app.agent_loading);
        assert!(
            app.agent_stream_status
                .as_deref()
                .is_some_and(|status| status.contains("已停止"))
        );
        let _ = app.view(main_id);
    }
}
