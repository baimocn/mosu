//! Pure-Rust cross-platform native desktop GUI for Mosu built on Iced 0.13.
//!
//! Zero WebView, Node.js, or Python runtime dependencies.

pub mod backend;
pub mod demo;
pub mod state;
pub mod theme;
pub mod views;

use iced::Size;

pub use state::{Message, MosuApp, NavTab, SourceFilter};
pub use theme::{DesignTokens, ThemeMode, default_cjk_font, load_system_cjk_font_bytes};

/// Launches the native Iced 0.13 desktop application.
pub fn run() -> iced::Result {
    let mut app = iced::application(MosuApp::title, MosuApp::update, MosuApp::view)
        .theme(MosuApp::theme)
        .default_font(default_cjk_font())
        .window_size(Size::new(1280.0, 820.0));

    for font_bytes in load_system_cjk_font_bytes() {
        app = app.font(font_bytes);
    }

    app.run_with(MosuApp::boot)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::backend::{SessionMessagePage, SessionPageKind};
    use mosu_agent::LANE_COLORS;
    use mosu_index::IndexStore;
    use mosu_model::{
        ChatDataSource, Contact, MediaRef, Message as ChatMessage, MessageKind, MessageQuery,
        ResolvedMedia, Result, SearchHit, Session, SessionKind, SourceKind,
    };

    use crate::demo;
    use crate::state::{
        Message, MosuApp, NavTab, SourceFilter, build_sample_branch_tree, builtin_emoji_tokens,
        strip_builtin_emoji_tokens,
    };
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

        for tab in NavTab::ALL {
            let _ = app.update(Message::SelectTab(tab));
            assert_eq!(app.active_tab, tab);
            assert!(app.title().contains(tab.label()));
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
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
        app.selected_session_id = Some("wxid_alice".into());
        app.session_message_total = 60;
        app.session_messages = vec![browse_message("wx_3", 3), browse_message("wx_4", 4)];

        let page = SessionMessagePage {
            session_id: "wxid_alice".into(),
            messages: vec![browse_message("wx_1", 1), browse_message("wx_2", 2)],
            total: 60,
            kind: SessionPageKind::Older,
        };
        let _ = app.update(Message::SessionMessagesLoaded(Box::new(page)));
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
        assert_eq!(app.selected_session_id.as_deref(), Some("wxid_alice"));
        assert_eq!(app.highlighted_message_id.as_deref(), Some("wx_4"));
        assert!(app.session_messages.is_empty());
        assert!(app.session_messages_loading);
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

    #[test]
    fn app_readonly_sql_sandbox_allows_select_and_blocks_writes() {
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
        let _ = app.update(Message::ExecuteSql);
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
            let _ = app.update(Message::ExecuteSql);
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

    #[test]
    fn app_fts5_cross_platform_search_and_source_filtering() {
        let tmp = TempWorkDir::new("fts");
        seed_real_index_db(&tmp.db_path());

        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());

        // Cross-platform search hits both WeChat and QQ NT
        let _ = app.update(Message::SearchInputChanged("分布式架构".to_string()));
        let _ = app.update(Message::ExecuteSearch);
        assert_eq!(app.search_result.total, 2);
        assert_eq!(app.search_result.hits.len(), 2);

        // Filter to QQ NT only
        let _ = app.update(Message::SearchSourceChanged(SourceFilter::QqNt));
        assert_eq!(app.search_result.total, 1);
        assert_eq!(app.search_result.hits[0].message.source, SourceKind::QqNt);

        // Filter to WeChat only
        let _ = app.update(Message::SearchSourceChanged(SourceFilter::WeChat));
        assert_eq!(app.search_result.total, 1);
        assert_eq!(app.search_result.hits[0].message.source, SourceKind::WeChat);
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
        let _ = app.update(Message::ModelsDetected(Ok(detected)));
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
        assert_eq!(NavTab::ALL.len(), 11);

        for tab in NavTab::ALL {
            let _ = app.update(Message::SelectTab(tab));
            assert_eq!(app.active_tab, tab);
            let _ = app.view();
        }

        // Sample fallback populates moments
        assert!(!app.moments.is_empty());
        // Missing DB returns empty from load_moments_from_db without error
        assert!(crate::backend::load_moments_from_db(&tmp.db_path()).is_empty());
    }

    #[test]
    fn export_center_html_and_incremental_state() {
        let tmp = TempWorkDir::new("export_center");
        seed_real_index_db(&tmp.db_path());
        let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());

        let export_dir = tmp.0.join("exports");
        let _ = app.update(Message::ExportDirChanged(export_dir.display().to_string()));
        let _ = app.update(Message::ExportFormatChanged(
            mosu_analytics::ExportFormat::Html,
        ));
        let _ = app.update(Message::StartExportCenter);
        let status = app.export_status.as_deref().unwrap_or("");
        assert!(
            status.contains("已导出 3 条消息"),
            "unexpected status: {status}"
        );
        assert!(export_dir.join("mosu_全部会话.html").exists());

        // Incremental export creates .mosu_export_state.json
        let _ = app.update(Message::ToggleExportIncremental);
        let _ = app.update(Message::ExportFormatChanged(
            mosu_analytics::ExportFormat::Json,
        ));
        let _ = app.update(Message::StartExportCenter);
        assert!(export_dir.join(".mosu_export_state.json").exists());
        assert!(export_dir.join("mosu_全部会话.json").exists());
    }
}
