//! Exercise the actual reducer and effects without issuing model requests,
//! opening a desktop window or changing the user's clipboard.
use super::*;
use futures_util::StreamExt;

async fn clipboard_output(app: &mut MosuApp, event: Message) -> String {
    let mut stream = iced_runtime::task::into_stream(app.update(event)).expect("clipboard task");
    match stream.next().await {
        Some(iced_runtime::Action::Clipboard(iced_runtime::clipboard::Action::Write {
            contents,
            ..
        })) => contents,
        other => panic!("expected an Iced write effect, got {other:?}"),
    }
}

#[tokio::test]
async fn every_copy_action_respects_privacy_without_changing_source_text() {
    let tmp = TempWorkDir::new("private_copy");
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    let mut msg = app.all_messages[0].clone();
    let secret = "私人会议[Secret42] 日本語한글 Café 123456";
    msg.content = secret.into();
    msg.sender_name = "HiddenContact".into();
    app.session_messages = vec![msg.clone()];
    app.selected_message_ids.insert(msg.id.clone());
    app.reply_draft = secret.into();
    app.analytics_ai_summary = Some(secret.into());
    for action in [
        Message::CopyMessage(msg.id),
        Message::CopySelectedMessages,
        Message::CopyReplyDraft,
        Message::CopyAnalyticsSummary,
    ] {
        app.demo_mode = false;
        let raw = clipboard_output(&mut app, action.clone()).await;
        assert!(raw.contains(secret));
        app.demo_mode = true;
        let masked = clipboard_output(&mut app, action).await;
        assert_eq!(masked, demo::mask_content(&raw, true));
        for token in [
            "私人会议",
            "Secret42",
            "한글",
            "Café",
            "123456",
            "HiddenContact",
        ] {
            assert!(!masked.contains(token));
        }
    }
    assert_eq!(app.reply_draft, secret);
    assert_eq!(app.session_messages[0].content, secret);
    let masked = clipboard_output(&mut app, Message::CopyMcpConfig).await;
    let json: serde_json::Value = serde_json::from_str(&masked).unwrap();
    assert_eq!(
        json["mcpServers"]["mosu"]["env"]["MOSU_HOME"],
        "<本地归档目录>"
    );
    app.demo_mode = false;
    assert_eq!(
        clipboard_output(&mut app, Message::CopyMcpConfig).await,
        demo::mcp_config(false)
    );
}

#[test]
fn private_mode_rejects_external_effects_at_the_reducer_boundary() {
    let tmp = TempWorkDir::new("privacy_gate");
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    app.demo_mode = true;
    for event in [
        Message::AskAgent,
        Message::AskBotLive,
        Message::BuildCloneProfile,
        Message::SummarizeAnalytics,
        Message::GenerateReplySuggestions,
        Message::DetectModels,
        Message::PrepareAgentAction,
        Message::ConfirmAgentAction,
        Message::PlayVoice("v".into()),
        Message::OpenMediaExternal("v".into()),
        Message::OpenMomentMediaExternal {
            source: SourceKind::WeChat,
            moment_id: "m".into(),
            media_index: 0,
        },
    ] {
        app.status_banner = None;
        assert!(iced_runtime::task::into_stream(app.update(event)).is_none());
        assert!(
            app.status_banner
                .as_deref()
                .is_some_and(|s| s.contains("已阻止"))
        );
    }
}

#[test]
fn real_index_starts_without_invented_agent_or_bot_results() {
    let tmp = TempWorkDir::new("clean_index");
    seed_real_index_db(&tmp.db_path());
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    assert!(!app.using_demo_fallback);
    let _ = app.update(Message::ApplyStageRouting);
    assert!(app.agent_answer.is_empty() && app.agent_submitted_question.is_empty());
    assert!(app.contract_report.is_none() && app.branch_tree.roots.is_empty());
    assert!(app.number_audit.entries.is_empty());
    assert!(
        app.bot_chat_log.is_empty() && app.bot_input.is_empty() && app.bot_draft_reply.is_empty()
    );
    assert!(app.clone_profile.is_none() && app.bot_check_result.is_none());
}

#[tokio::test]
async fn missing_or_corrupt_index_never_silently_substitutes_sample_rows() {
    let tmp = TempWorkDir::new("missing_db");
    seed_real_index_db(&tmp.db_path());
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    std::fs::remove_file(tmp.db_path()).unwrap();
    dispatch(&mut app, Message::Search(SearchEvent::Execute)).await;
    assert!(app.search.error.is_some() && app.search.result.hits.is_empty());
    dispatch(&mut app, Message::ExecuteSql).await;
    assert!(app.sql_error.is_some() && app.sql_result.is_none());
    assert!(!tmp.db_path().exists());
    dispatch(&mut app, Message::ReloadData).await;
    assert!(!app.using_demo_fallback && !tmp.db_path().exists());
    assert_eq!(app.overview.total_messages, 3);
    assert!(app.status_banner.as_ref().unwrap().contains("找不到索引"));
    std::fs::write(tmp.db_path(), b"not a database").unwrap();
    dispatch(&mut app, Message::ReloadData).await;
    assert!(!app.using_demo_fallback);
    assert_eq!(app.overview.total_messages, 3);
    assert!(app.status_banner.as_ref().unwrap().contains("失败"));
    let mut unusable = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    assert!(!unusable.using_demo_fallback && unusable.archive_error.is_some());
    assert!(unusable.all_messages.is_empty());
    std::fs::remove_file(tmp.db_path()).unwrap();
    seed_real_index_db(&tmp.db_path());
    dispatch(&mut unusable, Message::ReloadData).await;
    assert!(unusable.archive_error.is_none());
    assert_eq!(unusable.overview.total_messages, 3);
}

#[tokio::test]
async fn sample_sql_reports_the_same_total_as_the_overview_and_search() {
    let tmp = TempWorkDir::new("sample_sql");
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    let _ = app.update(Message::SqlInputChanged(
        "SELECT COUNT(*) FROM unified_messages".into(),
    ));
    dispatch(&mut app, Message::ExecuteSql).await;
    dispatch(&mut app, Message::Search(SearchEvent::Execute)).await;
    let count = app.overview.total_messages;
    assert_eq!(app.sql_result.as_ref().unwrap().rows[0][0], count);
    assert_eq!(app.search.result.total as u64, count);
    assert_eq!(app.report().time_distribution.total, count);
    assert!(!tmp.db_path().exists());
}

#[tokio::test]
async fn timeline_pages_are_distinct_even_at_identical_timestamps() {
    let tmp = TempWorkDir::new("timeline");
    let store = IndexStore::open(tmp.db_path()).unwrap();
    for i in 0..205 {
        store.connection().execute("INSERT INTO unified_moments (source,id,author_id,author_name,timestamp_ms,content) VALUES ('wechat',?1,'a','A',123,'hello')",[format!("item{i:03}")]).unwrap();
    }
    drop(store);
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    assert!(!app.using_demo_fallback);
    assert_eq!(app.moments.len(), 200);
    assert!(app.moment_has_more);
    assert_eq!(app.moments[199].id, "item199");
    dispatch(&mut app, Message::MomentPageChanged(200)).await;
    assert!(!app.moment_has_more);
    assert_eq!(app.moments.len(), 5);
    assert_eq!(app.moments[0].id, "item200");
    dispatch(&mut app, Message::RefreshMoments).await;
    assert_eq!(app.moment_offset, 0);
    assert_eq!(app.moments[0].id, "item000");
}

#[test]
fn stale_replies_and_profile_jobs_do_not_replace_new_edits() {
    let tmp = TempWorkDir::new("stale_ai");
    seed_real_index_db(&tmp.db_path());
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    app.demo_mode = false;
    // Deliberately do not poll model futures.
    let _first = app.update(Message::GenerateReplySuggestions);
    let _ = app.update(Message::ReplyStyleChanged("简短".into()));
    let _second = app.update(Message::GenerateReplySuggestions);
    let _ = app.update(Message::ReplySuggestionsReady(
        1,
        Ok(vec!["expired".into()]),
    ));
    assert!(app.reply_request.is_running() && app.reply_suggestions.is_empty());
    let _ = app.update(Message::ReplySuggestionsReady(
        2,
        Ok(vec!["current".into()]),
    ));
    assert_eq!(app.reply_suggestions, ["current"]);
    assert!(app.reply_draft.is_empty());

    let _ = app.update(Message::UseCurrentCloneSession);
    let _job = app.update(Message::BuildCloneProfile);
    assert!(app.clone_request.is_running());
    let _ = app.update(Message::CloneStartChanged("2026-01-01".into()));
    let _ = app.update(Message::CloneProfileReady(1, Err("old error".into())));
    assert!(!app.clone_request.is_running() && app.clone_error.is_none());

    let _ = app.update(Message::BotInputChanged("first".into()));
    let _job = app.update(Message::AskBotLive);
    let _ = app.update(Message::BotDraftChanged("manual".into()));
    let _ = app.update(Message::BotLiveCompleted(
        1,
        Ok(mosu_bot::BotReply {
            reply: "old".into(),
            tries: 1,
            passed: true,
            violations: vec![],
            retrieved_count: 0,
        }),
    ));
    assert_eq!(app.bot_draft_reply, "manual");
    assert!(app.bot_chat_log.is_empty());
}

#[tokio::test]
async fn superseded_discovery_is_dropped_before_contacting_an_endpoint() {
    let tmp = TempWorkDir::new("detect");
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    app.demo_mode = false;
    let _ = app.update(Message::LlmBaseUrlChanged(
        "https://first.invalid/v1".into(),
    ));
    let task = app.update(Message::DetectModels);
    let _ = app.update(Message::LlmBaseUrlChanged(
        "https://second.invalid/v1".into(),
    ));
    assert!(
        iced_runtime::task::into_stream(task)
            .unwrap()
            .next()
            .await
            .is_none()
    );
    let _current = app.update(Message::DetectModels);
    let _ = app.update(Message::ModelsDetected(1, Err("old".into())));
    assert!(app.detect_request.is_running());
    assert!(app.detected_models.is_empty());
    assert_eq!(app.model_catalog.total_models, 0);
    let _ = app.update(Message::ToggleDemoMode);
    assert!(!app.detect_request.is_running());
    let _ = app.update(Message::ModelsDetected(2, Err("cancelled".into())));
    assert!(app.detect_status.is_none());
}

#[test]
fn saving_settings_preserves_invalid_files_and_clears_replaced_credentials() {
    let tmp = TempWorkDir::new("settings_save");
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    app.config_path = tmp.0.join("config.json");
    std::fs::write(&app.config_path, b"{invalid").unwrap();
    let _ = app.update(Message::SaveConfig);
    assert_eq!(std::fs::read(&app.config_path).unwrap(), b"{invalid");
    std::fs::write(&app.config_path,r#"{"key_hex":"old","current":"example","accounts":{"example":{"keyHex":"v1"}},"llm":{"apiKey":"legacy","timeout":37},"flag":true}"#).unwrap();
    app.wechat_key_input = "new-passphrase".into();
    app.llm_api_key.clear();
    let _ = app.update(Message::SaveConfig);
    let saved = crate::backend::GuiConfig::load_from(&app.config_path).unwrap();
    assert!(saved.key_hex.is_none());
    assert_eq!(saved.passphrase.as_deref(), Some("new-passphrase"));
    assert_eq!(saved.extra["flag"], true);
    let llm = saved.llm.unwrap();
    assert!(llm.api_key.is_none());
    assert_eq!(llm.extra["timeout"], 37);
}

#[tokio::test]
async fn blank_search_pages_have_stable_boundaries_for_equal_timestamps() {
    let tmp = TempWorkDir::new("blank_search");
    let store = IndexStore::open(tmp.db_path()).unwrap();
    for source in ["wechat", "qqnt"] {
        for i in (0..55).rev() {
            store.connection().execute("INSERT INTO unified_messages (source,id,session_id,kind,timestamp_ms,sender_id,sender_name,content) VALUES (?1,?2,'s','text',123,'a','a','sample')",[source,&format!("id{i:02}")]).unwrap();
        }
    }
    drop(store);
    let mut app = MosuApp::with_paths(tmp.db_path(), tmp.runs_dir());
    dispatch(&mut app, Message::Search(SearchEvent::Execute)).await;
    assert_eq!(app.search.result.hits.len(), 50);
    dispatch(&mut app, Message::Search(SearchEvent::More)).await;
    dispatch(&mut app, Message::Search(SearchEvent::More)).await;
    assert_eq!(app.search.result.hits.len(), 110);
    assert!(!app.search.result.truncated);
    let keys: Vec<_> = app
        .search
        .result
        .hits
        .iter()
        .map(|hit| (hit.message.source.as_str(), &hit.message.id))
        .collect();
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn failed_config_replace_leaves_no_private_temporary_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("directory");
    std::fs::create_dir(&path).unwrap();
    assert!(crate::backend::GuiConfig::default().save_to(&path).is_err());
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    assert!(path.is_dir());
}
