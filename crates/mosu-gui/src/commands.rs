//! Complete Tauri 2 IPC command surface bridging the React workbench to `mosu-desktop-core`.

use std::fs;
use std::path::PathBuf;

use chrono::{Local, TimeZone};
use mosu_agent::{ApiProtocol, CancellationHandle, DetectedModel, RunRecord, RunStore, RunSummary};
use mosu_ai::{AiStore, Conversation, Scope, TaskRecord, Turn};
use mosu_analytics::{ExportFormat, ExportReport};
use mosu_bot::{BotReply, ChatMessage as BotChatMessage};
use mosu_channels::agent_wechat;
use mosu_desktop_core::LoadedSnapshot;
use mosu_desktop_core::attachments::{
    AttachmentEntry, AttachmentManifest, AttachmentQuery, CopyExecutionReport, CopyPlanPreview,
    execute_attachment_copy as core_execute_copy, preview_attachment_copy as core_preview_copy,
    query_attachments_async,
};
use mosu_desktop_core::backend::{
    self, AgentActionChannel, AgentActionMediaKind, AgentActionRequest, AgentConversationRequest,
    AnalyticsSnapshot, CloneProfileReport, GuiConfig, MomentPage, RebuildReport, SandboxContext,
    SessionMessagePage, SessionPageKind, SourceSyncResult,
};
use mosu_desktop_core::demo;
use mosu_desktop_core::notebook::{
    self, Clip, NotebookLoadResult, Reminder, Repeat, load_notebook, save_notebook,
};
use mosu_desktop_core::services::{export::ExportJob, poster, snapshot::load_snapshot};
use mosu_index::{SourceFreshness, SqlQueryResult};
use mosu_model::{
    MediaRef, Message as ChatMessage, MessageKind, SearchQuery, SearchResult, SourceKind,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::agent_session::ActiveTurn;
use crate::model_routes;
use crate::state::{
    AppRuntimeState, GlobalUiState, ai_db_path, exports_dir, resolve_index_path, runs_dir,
};
use crate::sync_watcher::{self, LiveSyncController, LiveSyncStatus};
use crate::windows::{self, DetachedWindowRequest};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub ui: GlobalUiState,
    pub snapshot: LoadedSnapshot,
    pub notebook: NotebookLoadResult,
    pub config: GuiConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationDetail {
    pub conversation: Conversation,
    pub turns: Vec<Turn>,
    pub tasks: Vec<TaskRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSourceScan {
    pub wechat_dirs: Vec<String>,
    pub qqnt_dbs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpInfoPayload {
    pub config_snippet: String,
    pub mosu_home: String,
    pub tools: Vec<McpToolItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolItem {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentWeChatStatusPayload {
    pub configured: bool,
    pub dir: String,
    pub status: Option<agent_wechat::Status>,
    pub message: Option<String>,
}

fn parse_protocol(raw: &str) -> Option<ApiProtocol> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "openai" | "openai_chat" | "open_ai_chat" | "openai-chat" | "chat" => {
            Some(ApiProtocol::OpenAiChat)
        }
        "openai_responses" | "open_ai_responses" | "openai-responses" | "responses" => {
            Some(ApiProtocol::OpenAiResponses)
        }
        "anthropic" | "anthropic_messages" | "claude" => Some(ApiProtocol::AnthropicMessages),
        "gemini" | "gemini_native" | "google" => Some(ApiProtocol::GeminiNative),
        _ => None,
    }
}

fn open_ai_store() -> Result<AiStore, String> {
    AiStore::open(ai_db_path()).map_err(|e| format!("打开管家会话库失败：{e}"))
}

#[tauri::command]
pub async fn bootstrap_app(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
) -> Result<BootstrapPayload, String> {
    let _ = app.emit(
        "mosu:bootstrap-stage",
        serde_json::json!({ "stage": "opening", "label": "正在打开本地只读索引…", "progress": 22 }),
    );
    let db_path = resolve_index_path();
    let rdir = runs_dir();
    let stage_app = app.clone();
    let (snapshot, archive_error) = tokio::task::spawn_blocking(move || {
        let _ = stage_app.emit(
            "mosu:bootstrap-stage",
            serde_json::json!({ "stage": "sessions", "label": "正在装载会话目录与时间轴…", "progress": 56 }),
        );
        match load_snapshot(&db_path, &rdir, false) {
            Ok(snap) => {
                let _ = stage_app.emit(
                    "mosu:bootstrap-stage",
                    serde_json::json!({ "stage": "analytics", "label": "正在整理记忆概览与工作台…", "progress": 88 }),
                );
                (snap, None)
            }
            Err(err) => (LoadedSnapshot::unavailable(), Some(err)),
        }
    })
    .await
    .map_err(|e| format!("初始化任务中断：{e}"))?;

    state.update_from_snapshot(&snapshot, archive_error);
    let nb_path = notebook::notebook_path(&backend::mosu_home(), snapshot.using_demo_fallback);
    let nb = load_notebook(&nb_path);
    let config = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    let ui = state.global_ui_state();
    let _ = app.emit(
        "mosu:bootstrap-stage",
        serde_json::json!({ "stage": "ready", "label": "墨韵已备，进入工作台", "progress": 100 }),
    );

    Ok(BootstrapPayload {
        ui,
        snapshot,
        notebook: nb,
        config,
    })
}

#[tauri::command]
pub async fn reload_snapshot(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
) -> Result<BootstrapPayload, String> {
    let payload = bootstrap_app(app.clone(), state).await?;
    let _ = app.emit("mosu:index-reloaded", &payload.ui);
    Ok(payload)
}

#[tauri::command]
pub fn get_global_ui_state(state: State<'_, AppRuntimeState>) -> GlobalUiState {
    state.global_ui_state()
}

#[tauri::command]
pub fn set_theme_mode(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    theme: String,
) -> GlobalUiState {
    let updated = state.set_theme(theme);
    windows::broadcast_ui_state(&app, &updated);
    updated
}

#[tauri::command]
pub fn set_demo_mode(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    enabled: bool,
) -> GlobalUiState {
    let updated = state.set_demo_mode(enabled);
    if enabled {
        crate::pi::approval::cancel_all_for_lock(&app);
    }
    windows::broadcast_ui_state(&app, &updated);
    updated
}

#[tauri::command]
pub fn toggle_privacy_lock(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    locked: Option<bool>,
) -> GlobalUiState {
    let updated = state.toggle_privacy_lock(locked);
    if updated.privacy_locked {
        crate::pi::approval::cancel_all_for_lock(&app);
    }
    windows::broadcast_ui_state(&app, &updated);
    updated
}

#[tauri::command]
pub fn open_detached_window(
    app: AppHandle,
    request: DetachedWindowRequest,
) -> Result<String, String> {
    windows::open_or_focus_window(&app, request)
}

#[tauri::command]
pub fn quit_app(app: AppHandle, state: State<'_, AppRuntimeState>) {
    state.mark_quitting();
    app.exit(0);
}

#[tauri::command]
pub async fn load_session_messages(
    state: State<'_, AppRuntimeState>,
    session_id: String,
    source: SourceKind,
    offset: usize,
    limit: usize,
    kind: SessionPageKind,
) -> Result<SessionMessagePage, String> {
    if state.using_demo_fallback() {
        let mut msgs: Vec<ChatMessage> = state
            .sample_messages()
            .into_iter()
            .filter(|m| m.source == source && m.session_id == session_id)
            .collect();
        msgs.sort_by(|a, b| {
            a.timestamp_ms
                .cmp(&b.timestamp_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        let total = msgs.len();
        return Ok(SessionMessagePage {
            session_id,
            source,
            messages: msgs,
            total,
            kind,
        });
    }
    let db_path = state.db_path();
    backend::load_session_messages_async(db_path, session_id, source, offset, limit, kind).await
}

#[tauri::command]
pub async fn load_message_context(
    state: State<'_, AppRuntimeState>,
    session_id: String,
    source: SourceKind,
    message_id: String,
    before: Option<usize>,
    after: Option<usize>,
) -> Result<SessionMessagePage, String> {
    if state.using_demo_fallback() {
        let mut msgs: Vec<ChatMessage> = state
            .sample_messages()
            .into_iter()
            .filter(|m| m.source == source && m.session_id == session_id)
            .collect();
        msgs.sort_by(|a, b| {
            a.timestamp_ms
                .cmp(&b.timestamp_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        let total = msgs.len();
        return Ok(SessionMessagePage {
            session_id,
            source,
            messages: msgs,
            total,
            kind: SessionPageKind::Context,
        });
    }
    let db_path = state.db_path();
    backend::load_message_context_async(
        db_path,
        session_id,
        source,
        message_id,
        before.unwrap_or(60),
        after.unwrap_or(60),
    )
    .await
}

#[tauri::command]
pub async fn load_session_date(
    state: State<'_, AppRuntimeState>,
    session_id: String,
    source: SourceKind,
    start_ts_ms: i64,
    end_ts_ms: i64,
    limit: Option<usize>,
) -> Result<SessionMessagePage, String> {
    if state.using_demo_fallback() {
        let msgs: Vec<ChatMessage> = state
            .sample_messages()
            .into_iter()
            .filter(|m| {
                m.source == source
                    && m.session_id == session_id
                    && m.timestamp_ms >= start_ts_ms
                    && m.timestamp_ms < end_ts_ms
            })
            .collect();
        let total = msgs.len();
        return Ok(SessionMessagePage {
            session_id,
            source,
            messages: msgs,
            total,
            kind: SessionPageKind::Context,
        });
    }
    let db_path = state.db_path();
    backend::load_session_date_async(
        db_path,
        session_id,
        source,
        start_ts_ms,
        end_ts_ms,
        limit.unwrap_or(200),
    )
    .await
}

#[tauri::command]
pub async fn search_messages(
    state: State<'_, AppRuntimeState>,
    query: SearchQuery,
) -> Result<SearchResult, String> {
    state.archive().search(query).await
}

#[tauri::command]
pub async fn suggest_replies(
    state: State<'_, AppRuntimeState>,
    session_id: String,
    source: SourceKind,
    selected_message_id: Option<String>,
    style: String,
) -> Result<Vec<String>, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止向外发送聊天上下文。".to_string());
    }
    if state.using_demo_fallback() {
        return Err("演示数据模式不支持调用外部模型生成回复建议，请先接入真实索引。".to_string());
    }
    let llm = model_routes::for_role("reply_model")?;
    backend::suggest_replies_async(
        state.db_path(),
        session_id,
        source,
        selected_message_id,
        style,
        llm.base_url,
        llm.api_key,
        llm.model,
        llm.protocol,
    )
    .await
}

#[tauri::command]
pub async fn open_media_external(
    state: State<'_, AppRuntimeState>,
    source: SourceKind,
    media: MediaRef,
    file_name_hint: String,
) -> Result<String, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止打开本地媒体文件。".to_string());
    }
    backend::open_media_external_async(source, media, file_name_hint).await
}

fn inspect_dropped_path_inner(path: &str) -> Result<&'static str, String> {
    let target = std::path::Path::new(path);
    if !target.is_absolute() {
        return Err("仅接受本机绝对路径".into());
    }
    let metadata = fs::metadata(target).map_err(|_| "文件或目录不存在或无法访问".to_string())?;
    if metadata.is_file() {
        Ok("file")
    } else if metadata.is_dir() {
        Ok("directory")
    } else {
        Err("仅支持本机常规文件或目录".into())
    }
}

#[tauri::command]
pub fn inspect_dropped_path(
    state: State<'_, AppRuntimeState>,
    path: String,
) -> Result<&'static str, String> {
    if state.demo_mode() || state.using_demo_fallback() {
        return Err("当前模式不支持拖放本机文件或目录".into());
    }
    inspect_dropped_path_inner(&path)
}

#[tauri::command]
pub async fn open_external_url(
    state: State<'_, AppRuntimeState>,
    url: String,
) -> Result<(), String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止打开外部链接。".to_string());
    }
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("仅允许在系统浏览器中打开 http(s) 链接。".to_string());
    }
    #[cfg(target_os = "linux")]
    let status = std::process::Command::new("xdg-open")
        .arg(trimmed)
        .spawn()
        .map_err(|e| format!("无法调用系统浏览器打开链接：{e}"))?;
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open")
        .arg(trimmed)
        .spawn()
        .map_err(|e| format!("无法调用系统浏览器打开链接：{e}"))?;
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd")
        .args(["/C", "start", "", trimmed])
        .spawn()
        .map_err(|e| format!("无法调用系统浏览器打开链接：{e}"))?;
    let _ = status;
    Ok(())
}

#[tauri::command]
pub async fn execute_readonly_sql(
    state: State<'_, AppRuntimeState>,
    sql: String,
) -> Result<SqlQueryResult, String> {
    let archive = state.archive();
    let sample_sessions = state.sample_sessions();
    archive.query(sql, sample_sessions).await
}

#[tauri::command]
pub fn list_agent_conversations() -> Result<Vec<Conversation>, String> {
    let store = open_ai_store()?;
    store
        .list_conversations()
        .map_err(|e| format!("读取管家会话列表失败：{e}"))
}

#[tauri::command]
pub fn create_agent_conversation(
    title: Option<String>,
    scope: Option<Scope>,
    draft: Option<String>,
) -> Result<Conversation, String> {
    let store = open_ai_store()?;
    let id = format!("conv_{}", Uuid::new_v4().simple());
    let title = title
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "新会话".to_string());
    let mut conv = store
        .create_conversation(&id, &title)
        .map_err(|e| format!("新建管家会话失败：{e}"))?;
    if let Some(sc) = scope {
        store
            .set_scope(&conv.id, &sc)
            .map_err(|e| format!("保存会话范围失败：{e}"))?;
        conv.scope = sc;
    }
    if let Some(d) = draft {
        store
            .set_draft(&conv.id, &d)
            .map_err(|e| format!("保存会话草稿失败：{e}"))?;
        conv.draft = d;
    }
    Ok(conv)
}

#[tauri::command]
pub fn get_agent_conversation_detail(
    conversation_id: String,
) -> Result<ConversationDetail, String> {
    let store = open_ai_store()?;
    let conversation = store
        .get_conversation(&conversation_id)
        .map_err(|e| format!("读取管家会话失败：{e}"))?
        .ok_or_else(|| "找不到指定的管家会话。".to_string())?;
    let turns = store
        .list_turns(&conversation_id)
        .map_err(|e| format!("读取对话轮次失败：{e}"))?;
    let tasks = store
        .list_tasks(&conversation_id)
        .map_err(|e| format!("读取任务进度失败：{e}"))?;
    Ok(ConversationDetail {
        conversation,
        turns,
        tasks,
    })
}

#[tauri::command]
pub fn update_agent_draft(conversation_id: String, draft: String) -> Result<(), String> {
    let store = open_ai_store()?;
    store
        .set_draft(&conversation_id, &draft)
        .map_err(|e| format!("保存草稿失败：{e}"))
}

#[tauri::command]
pub fn update_agent_scope(conversation_id: String, scope: Scope) -> Result<(), String> {
    let store = open_ai_store()?;
    store
        .set_scope(&conversation_id, &scope)
        .map_err(|e| format!("保存范围失败：{e}"))
}

#[tauri::command]
pub fn rename_agent_conversation(conversation_id: String, title: String) -> Result<(), String> {
    let store = open_ai_store()?;
    store
        .set_title(&conversation_id, title.trim())
        .map_err(|e| format!("重命名会话失败：{e}"))
}

#[tauri::command]
pub fn set_agent_conversation_archived(
    conversation_id: String,
    archived: bool,
) -> Result<Conversation, String> {
    let store = open_ai_store()?;
    store
        .set_archived(&conversation_id, archived)
        .map_err(|e| format!("更新会话归档状态失败：{e}"))
}

#[tauri::command]
pub fn set_agent_conversation_pinned(
    conversation_id: String,
    pinned: bool,
) -> Result<Conversation, String> {
    let store = open_ai_store()?;
    store
        .set_pinned(&conversation_id, pinned)
        .map_err(|e| format!("更新会话固定状态失败：{e}"))
}

#[tauri::command]
pub fn delete_agent_conversation(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    conversation_id: String,
) -> Result<(), String> {
    crate::pi::approval::cancel_for_conversation(&app, &conversation_id);
    let _ = state.cancel_conversation(&conversation_id);
    let store = open_ai_store()?;
    store
        .delete_conversation(&conversation_id)
        .map_err(|e| format!("删除管家会话失败：{e}"))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn send_agent_turn(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    conversation_id: String,
    question: String,
    scope: Scope,
    scope_changed: bool,
    workspace: Option<String>,
    access: Option<crate::pi::workspaces::TurnAccess>,
) -> Result<Turn, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止向外部模型发送请求。".to_string());
    }
    if state.using_demo_fallback() {
        return Err(
            "当前为内置示例数据，请先在「数据与工具」接入真实索引后再向 IM 管家提问。".to_string(),
        );
    }
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("请输入想追问的问题。".to_string());
    }
    let llm = model_routes::agent(&model_routes::config()?)?;
    let active =
        ActiveTurn::acquire(&ai_db_path()).map_err(|e| format!("保护执行轮次失败：{e}"))?;
    let store = open_ai_store()?;
    store
        .set_scope(&conversation_id, &scope)
        .map_err(|e| format!("保存范围失败：{e}"))?;
    store
        .set_draft(&conversation_id, "")
        .map_err(|e| format!("清空草稿失败：{e}"))?;
    let turn_id = format!("turn_{}", Uuid::new_v4().simple());
    let turn = store
        .create_turn(&conversation_id, &turn_id, &question)
        .map_err(|e| format!("创建轮次失败：{e}"))?;

    launch_agent_stream(
        app,
        &state,
        AgentConversationRequest {
            conversation_id,
            turn_id: turn.id.clone(),
            generation: turn.generation,
            question,
            scope,
            scope_changed,
            resume: false,
        },
        llm,
        active,
        workspace,
        access.unwrap_or_default(),
    );

    Ok(turn)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn retry_agent_turn(
    app: AppHandle,
    workspace: Option<String>,
    state: State<'_, AppRuntimeState>,
    conversation_id: String,
    turn_id: String,
    previous_generation: u64,
    scope: Scope,
    resume: bool,
    access: Option<crate::pi::workspaces::TurnAccess>,
) -> Result<Turn, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止向外部模型发送请求。".to_string());
    }
    if state.using_demo_fallback() {
        return Err(
            "当前为内置示例数据，请先在「数据与工具」接入真实索引后再重试 IM 管家。".to_string(),
        );
    }
    let llm = model_routes::agent(&model_routes::config()?)?;
    let active =
        ActiveTurn::acquire(&ai_db_path()).map_err(|e| format!("保护执行轮次失败：{e}"))?;
    let store = open_ai_store()?;
    let turn = store
        .retry_turn(&conversation_id, &turn_id, previous_generation)
        .map_err(|e| format!("准备重试轮次失败：{e}"))?;

    launch_agent_stream(
        app,
        &state,
        AgentConversationRequest {
            conversation_id,
            turn_id: turn.id.clone(),
            generation: turn.generation,
            question: turn.user_text.clone(),
            scope,
            scope_changed: false,
            resume,
        },
        llm,
        active,
        workspace,
        access.unwrap_or_default(),
    );

    Ok(turn)
}

fn launch_agent_stream(
    app: AppHandle,
    state: &State<'_, AppRuntimeState>,
    request: AgentConversationRequest,
    llm: model_routes::AgentRoutes,
    active: ActiveTurn,
    workspace: Option<String>,
    access: crate::pi::workspaces::TurnAccess,
) {
    let cancel = CancellationHandle::new();
    state.register_cancellation(request.conversation_id.clone(), cancel.clone());
    let db_path = state.db_path();
    let rdir = runs_dir();
    let aidb = ai_db_path();
    let conv_id = request.conversation_id.clone();
    let tools_conv_id = request.conversation_id.clone();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let app_for_emit = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(update) = rx.recv().await {
            let _ = app_for_emit.emit("mosu:agent-stream", &update);
        }
    });

    tauri::async_runtime::spawn(async move {
        backend::stream_agent_ask_with_host(
            db_path,
            rdir,
            aidb,
            llm.collect.base_url,
            llm.collect.api_key,
            llm.collect.model,
            Some(llm.write.base_url),
            Some(llm.write.api_key),
            llm.write.model,
            llm.collect.protocol,
            llm.runtime,
            request,
            cancel,
            tx,
            Some(std::sync::Arc::new(crate::pi::DesktopTools::new(
                app.clone(),
                tools_conv_id,
                workspace,
                access,
            ))),
        )
        .await;
        crate::pi::approval::cancel_for_conversation(&app, &conv_id);
        let state = app.state::<AppRuntimeState>();
        state.clear_cancellation(&conv_id);
        drop(active);
    });
}

#[tauri::command]
pub fn stop_agent_turn(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    conversation_id: String,
) -> bool {
    crate::pi::approval::cancel_for_conversation(&app, &conversation_id);
    state.cancel_conversation(&conversation_id)
}

#[tauri::command]
pub fn load_agent_run_record(run_id: String) -> Result<RunRecord, String> {
    RunStore::new(runs_dir())
        .load(&run_id)
        .map_err(|e| format!("读取运行记录失败：{e}"))?
        .ok_or_else(|| format!("找不到运行记录：{run_id}"))
}

#[tauri::command]
pub fn list_agent_legacy_runs(limit: Option<usize>) -> Result<Vec<RunSummary>, String> {
    RunStore::new(runs_dir())
        .list(limit.unwrap_or(30))
        .map_err(|e| format!("读取历史运行记录失败：{e}"))
}

#[tauri::command]
pub fn export_agent_run_markdown(
    state: State<'_, AppRuntimeState>,
    run_id: String,
) -> Result<String, String> {
    let record = RunStore::new(runs_dir())
        .load(&run_id)
        .map_err(|e| format!("读取运行记录失败：{e}"))?
        .ok_or_else(|| format!("找不到运行记录：{run_id}"))?;
    let path = backend::export_run_markdown(&record, &exports_dir(None)?, state.demo_mode())?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub async fn execute_agent_action(
    state: State<'_, AppRuntimeState>,
    channel: AgentActionChannel,
    target: String,
    text: String,
    media_path: Option<String>,
    media_kind: AgentActionMediaKind,
) -> Result<String, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止执行外部通道发送动作。".to_string());
    }
    let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    let req = AgentActionRequest {
        channel,
        target,
        text,
        media_path,
        media_kind,
        onebot: cfg.onebot.unwrap_or_default(),
        state_dir: backend::mosu_home(),
    };
    backend::execute_agent_action_async(req).await
}

#[tauri::command]
pub async fn query_attachments(
    state: State<'_, AppRuntimeState>,
    sessions: Vec<mosu_model::Session>,
    query: AttachmentQuery,
) -> Result<AttachmentManifest, String> {
    let archive = state.archive();
    query_attachments_async(archive, sessions, query).await
}

#[tauri::command]
pub fn preview_attachment_copy(
    entries: Vec<AttachmentEntry>,
    target_dir: String,
) -> Result<CopyPlanPreview, String> {
    let trimmed = target_dir.trim();
    if trimmed.is_empty() {
        return Err("请先选择或填写目标整理目录。".to_string());
    }
    Ok(core_preview_copy(&entries, &PathBuf::from(trimmed)))
}

#[tauri::command]
pub async fn execute_attachment_copy(
    state: State<'_, AppRuntimeState>,
    entries: Vec<AttachmentEntry>,
    target_dir: String,
) -> Result<CopyExecutionReport, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止向磁盘复制真实附件。".to_string());
    }
    let trimmed = target_dir.trim().to_string();
    if trimmed.is_empty() {
        return Err("请先选择或填写目标整理目录。".to_string());
    }
    tokio::task::spawn_blocking(move || core_execute_copy(&entries, &PathBuf::from(trimmed)))
        .await
        .map_err(|e| format!("附件复制任务中断：{e}"))?
}

#[tauri::command]
pub async fn compute_analytics(
    state: State<'_, AppRuntimeState>,
    source: Option<SourceKind>,
    session_id: Option<String>,
    start_ts_ms: Option<i64>,
    end_ts_ms: Option<i64>,
    kinds: Vec<MessageKind>,
) -> Result<AnalyticsSnapshot, String> {
    if state.using_demo_fallback() {
        let filtered: Vec<ChatMessage> = state
            .sample_messages()
            .into_iter()
            .filter(|m| source.is_none_or(|s| m.source == s))
            .filter(|m| {
                session_id
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .is_none_or(|id| m.session_id == id)
            })
            .filter(|m| start_ts_ms.is_none_or(|ts| m.timestamp_ms >= ts))
            .filter(|m| end_ts_ms.is_none_or(|ts| m.timestamp_ms <= ts))
            .filter(|m| kinds.is_empty() || kinds.contains(&m.kind))
            .collect();
        return Ok(backend::analyze_messages(&filtered));
    }
    backend::compute_analytics_async(
        state.db_path(),
        source,
        session_id.filter(|s| !s.trim().is_empty()),
        start_ts_ms,
        end_ts_ms,
        kinds,
    )
    .await
}

#[tauri::command]
pub async fn summarize_analytics(
    state: State<'_, AppRuntimeState>,
    snapshot: AnalyticsSnapshot,
    scope_label: String,
) -> Result<String, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止请求模型摘要。".to_string());
    }
    let llm = model_routes::for_role("analytics_model")?;
    backend::summarize_analytics_async(
        llm.base_url,
        llm.api_key,
        llm.model,
        llm.protocol,
        snapshot,
        scope_label,
    )
    .await
}

#[tauri::command]
pub fn export_annual_report(
    state: State<'_, AppRuntimeState>,
    year: String,
    snapshot: AnalyticsSnapshot,
    out_dir: Option<String>,
) -> Result<String, String> {
    let dir = exports_dir(out_dir)?;
    let path = backend::export_annual_report_html(&year, &snapshot, &dir, state.demo_mode())?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub async fn load_moments_page(
    state: State<'_, AppRuntimeState>,
    offset: usize,
) -> Result<MomentPage, String> {
    if state.using_demo_fallback() {
        let sample = mosu_desktop_core::samples::build_sample_snapshot();
        return Ok(sample.moments);
    }
    let db_path = state.db_path();
    tokio::task::spawn_blocking(move || backend::read_moments_page(&db_path, offset))
        .await
        .map_err(|e| format!("读取朋友圈任务中断：{e}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Maintain the existing named IPC parameters.
pub async fn query_moments(
    state: State<'_, AppRuntimeState>,
    author: Option<String>,
    keyword: Option<String>,
    year: Option<i32>,
    media_only: bool,
    pending_only: Option<bool>,
    limit: Option<usize>,
    offset: usize,
) -> Result<MomentPage, String> {
    if state.using_demo_fallback() {
        let sample = mosu_desktop_core::samples::build_sample_snapshot();
        let a = author.as_deref().unwrap_or("").trim().to_lowercase();
        let k = keyword.as_deref().unwrap_or("").trim().to_lowercase();
        let items: Vec<_> = sample
            .moments
            .items
            .into_iter()
            .filter(|m| a.is_empty() || m.author_name.to_lowercase().contains(&a))
            .filter(|m| k.is_empty() || m.content.to_lowercase().contains(&k))
            .filter(|m| !media_only || !m.media.is_empty())
            .collect();
        let total = items.len();
        return Ok(MomentPage {
            items,
            offset: 0,
            has_more: false,
            total,
        });
    }
    let db_path = state.db_path();
    let lim = limit.unwrap_or(backend::MOMENT_PAGE_SIZE);
    tokio::task::spawn_blocking(move || {
        use mosu_desktop_core::moments_archive::{check_display_paths, pending_moments_page};
        let home = backend::mosu_home();
        if pending_only.unwrap_or(false) {
            return pending_moments_page(
                &db_path,
                &home,
                author.as_deref(),
                keyword.as_deref(),
                year,
                lim,
                offset,
            );
        }
        let mut page = backend::query_moments_filtered(
            &db_path,
            author.as_deref(),
            keyword.as_deref(),
            year,
            media_only,
            lim,
            offset,
        )?;
        for m in &mut page.items {
            check_display_paths(&home, m);
        }
        Ok(page)
    })
    .await
    .map_err(|e| format!("查询朋友圈任务中断：{e}"))?
}

#[tauri::command]
pub async fn open_moments_vault(state: State<'_, AppRuntimeState>) -> Result<(), String> {
    if state.is_media_blocked() || state.using_demo_fallback() {
        return Err("当前模式无法打开朋友圈媒体目录".into());
    }
    let root = mosu_desktop_core::moments_media_root(&backend::mosu_home());
    if !root.is_dir() {
        return Err("尚未保存朋友圈媒体".into());
    }
    #[cfg(target_os = "linux")]
    let launcher = "xdg-open";
    #[cfg(target_os = "macos")]
    let launcher = "open";
    #[cfg(target_os = "windows")]
    let launcher = "explorer.exe";
    tokio::task::spawn_blocking(move || std::process::Command::new(launcher).arg(root).status())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn get_moments_vault_stats(
    state: State<'_, AppRuntimeState>,
) -> Result<mosu_desktop_core::MomentsVaultStats, String> {
    let mosu_home = backend::mosu_home();
    if state.using_demo_fallback() {
        return Ok(mosu_desktop_core::MomentsVaultStats {
            total_moments: 2,
            moments_with_media: 0,
            total_media_items: 0,
            archived_media_items: 0,
            pending_media_items: 0,
            auto_save_enabled: false,
            scheduled_items: 0,
            waiting_items: 0,
            preview_only_items: 0,
            source_only_items: 0,
            vault_dir: mosu_desktop_core::moments_media_root(&mosu_home)
                .display()
                .to_string(),
            years: vec![
                Local::now()
                    .format("%Y")
                    .to_string()
                    .parse()
                    .unwrap_or(2026),
            ],
        });
    }
    let db_path = state.db_path();
    tokio::task::spawn_blocking(move || {
        mosu_desktop_core::compute_moments_vault_stats(&db_path, &mosu_home)
    })
    .await
    .map_err(|e| format!("统计朋友圈媒体仓中断：{e}"))?
}

#[tauri::command]
pub async fn archive_moments_media(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    allow_remote: Option<bool>,
    max_moments: Option<usize>,
) -> Result<mosu_desktop_core::MomentsArchiveReport, String> {
    if state.is_media_blocked() {
        return Err("演示模式或隐私锁已阻止保存朋友圈媒体。".to_string());
    }
    if state.using_demo_fallback() {
        return Err("当前为内置示例数据，请先同步真实微信索引后再固化朋友圈媒体。".to_string());
    }
    let cfg = GuiConfig::load_from(backend::default_config_path())?;
    let allow = allow_remote.unwrap_or(true) && cfg.moments_download_media;
    let report = mosu_desktop_core::archive_moments_media_async(
        state.db_path(),
        backend::mosu_home(),
        allow,
        max_moments.unwrap_or(500),
    )
    .await?;
    let _ = app.emit("mosu:moments-archived", &report);
    Ok(report)
}

#[tauri::command]
pub async fn export_moments_html_album(
    state: State<'_, AppRuntimeState>,
    author: Option<String>,
    keyword: Option<String>,
    year: Option<i32>,
    media_only: bool,
) -> Result<String, String> {
    let demo_mode = state.demo_mode();
    let mosu_home = backend::mosu_home();
    let out_dir = exports_dir(None)?;
    if state.using_demo_fallback() {
        let sample = mosu_desktop_core::samples::build_sample_snapshot();
        let path = mosu_desktop_core::export_moments_html_album(
            &sample.moments.items,
            &mosu_home,
            &out_dir,
            demo_mode,
        )?;
        return Ok(path.display().to_string());
    }
    let db_path = state.db_path();
    tokio::task::spawn_blocking(move || {
        let page = backend::query_moments_filtered(
            &db_path,
            author.as_deref(),
            keyword.as_deref(),
            year,
            media_only,
            2000,
            0,
        )?;
        let path = mosu_desktop_core::export_moments_html_album(
            &page.items,
            &mosu_home,
            &out_dir,
            demo_mode,
        )?;
        Ok::<String, String>(path.display().to_string())
    })
    .await
    .map_err(|e| format!("导出朋友圈相册中断：{e}"))?
}

#[tauri::command]
pub fn get_live_sync_status(ctrl: State<'_, LiveSyncController>) -> LiveSyncStatus {
    ctrl.snapshot()
}

#[tauri::command]
pub async fn trigger_live_sync_now(
    app: AppHandle,
    ctrl: State<'_, LiveSyncController>,
) -> Result<LiveSyncStatus, String> {
    let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    let has_wc = cfg
        .db_path
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let has_qq = cfg
        .qqnt_db_path
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    if !has_wc && !has_qq {
        return Err(
            "尚未配置微信或 QQ NT 数据路径，请先在「数据与工具」填写路径与密钥。".to_string(),
        );
    }
    sync_watcher::run_sync_pass(&app, ctrl.inner(), &cfg, has_wc, has_qq).await
}

#[tauri::command]
pub fn export_moments_markdown(
    state: State<'_, AppRuntimeState>,
    markdown: String,
) -> Result<String, String> {
    let dir = exports_dir(None)?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败：{e}"))?;
    let ts = Local::now().format("%Y%m%d-%H%M%S");
    let path = dir.join(format!("moments-{ts}.md"));
    let body = if state.demo_mode() {
        demo::mask_content(&markdown, true)
    } else {
        markdown
    };
    fs::write(&path, body).map_err(|e| format!("写入朋友圈 Markdown 失败：{e}"))?;
    Ok(path.display().to_string())
}

fn current_notebook_path(state: &State<'_, AppRuntimeState>) -> PathBuf {
    notebook::notebook_path(&backend::mosu_home(), state.using_demo_fallback())
}

fn emit_notebook_changed(app: &AppHandle, nb: &NotebookLoadResult) {
    let _ = app.emit("mosu:notebook-changed", nb);
}

#[tauri::command]
pub fn get_notebook(state: State<'_, AppRuntimeState>) -> NotebookLoadResult {
    load_notebook(&current_notebook_path(&state))
}

#[tauri::command]
pub fn append_diary_note(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    date: String,
    body: String,
) -> Result<NotebookLoadResult, String> {
    if state.is_media_blocked() {
        return Err("当前模式已阻止追加日记".to_owned());
    }
    mosu_desktop_core::diary::parse_day(&date)?;
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    let note = loaded.book.notes.entry(date).or_default();
    if !note.is_empty() {
        note.push_str("\n\n");
    }
    note.push_str(&body);
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn save_diary_note(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    date: String,
    body: String,
    expected: String,
) -> Result<NotebookLoadResult, String> {
    mosu_desktop_core::diary::parse_day(&date)?;
    if state.is_media_blocked() {
        return Err("当前模式下不能修改日记".into());
    }
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    if loaded.book.notes.get(&date).map_or("", String::as_str) != expected {
        return Err("日记正文已变动，请刷新后再保存".into());
    }
    loaded.book.notes.insert(date, body);
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn delete_diary_note(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    date: String,
) -> Result<NotebookLoadResult, String> {
    if state.is_media_blocked() {
        return Err("当前模式下不能删除日记".into());
    }
    mosu_desktop_core::diary::parse_day(&date)?;
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    loaded.book.notes.remove(&date);
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn export_diary_svg(
    state: State<'_, AppRuntimeState>,
    date: String,
    note: String,
) -> Result<String, String> {
    let day = date
        .strip_prefix("week-")
        .or_else(|| date.strip_prefix("month-"))
        .unwrap_or(&date);
    mosu_desktop_core::diary::parse_day(day)?;
    let content = if state.demo_mode() {
        demo::mask_content(&note, true)
    } else {
        note
    };
    let svg = poster::journal(&date, &content)?;
    let dir = exports_dir(None)?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败：{e}"))?;
    let path = dir.join(format!("diary-{date}.svg"));
    fs::write(&path, svg).map_err(|e| format!("写入日记 SVG 失败：{e}"))?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub fn export_diary_markdown(
    state: State<'_, AppRuntimeState>,
    date: String,
    note: String,
) -> Result<String, String> {
    let day = date
        .strip_prefix("week-")
        .or_else(|| date.strip_prefix("month-"))
        .unwrap_or(&date);
    mosu_desktop_core::diary::parse_day(day)?;
    let content = if state.demo_mode() {
        demo::mask_content(&note, true)
    } else {
        note
    };
    let dir = exports_dir(None)?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败：{e}"))?;
    let path = dir.join(format!("diary-{date}.md"));
    fs::write(&path, format!("# {date} 墨溯日记\n\n{content}\n"))
        .map_err(|e| format!("写入日记 Markdown 失败：{e}"))?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub fn add_clip(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    clip: Clip,
) -> Result<NotebookLoadResult, String> {
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    if !loaded
        .book
        .clips
        .iter()
        .any(|c| c.source == clip.source && c.session == clip.session && c.id == clip.id)
    {
        loaded.book.clips.insert(0, clip);
    }
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn remove_clip(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    source: SourceKind,
    session: String,
    id: String,
) -> Result<NotebookLoadResult, String> {
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    loaded
        .book
        .clips
        .retain(|c| !(c.source == source && c.session == session && c.id == id));
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn save_skill_template(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    name: String,
    body: String,
) -> Result<NotebookLoadResult, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("模板名称不能为空。".to_string());
    }
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    loaded.book.skills.insert(name, body);
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn delete_skill_template(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    name: String,
) -> Result<NotebookLoadResult, String> {
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    loaded.book.skills.remove(&name);
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn add_reminder(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    title: String,
    when_ts_secs: i64,
    repeat: Repeat,
) -> Result<NotebookLoadResult, String> {
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err("请输入提醒内容。".to_string());
    }
    if Local.timestamp_opt(when_ts_secs, 0).single().is_none() {
        return Err("提醒时间无效。".to_string());
    }
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    loaded.book.reminders.push(Reminder {
        repeat,
        when: when_ts_secs,
        title,
    });
    loaded.book.reminders.sort_by_key(|r| r.when);
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn complete_reminder(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    index: usize,
) -> Result<NotebookLoadResult, String> {
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    if index >= loaded.book.reminders.len() {
        return Err("找不到对应的提醒项。".to_string());
    }
    let item = loaded.book.reminders.remove(index);
    if let Some(next_when) = item.next_timestamp(Local::now()) {
        loaded.book.reminders.push(Reminder {
            repeat: item.repeat,
            when: next_when,
            title: item.title,
        });
        loaded.book.reminders.sort_by_key(|r| r.when);
    }
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub fn delete_reminder(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    index: usize,
) -> Result<NotebookLoadResult, String> {
    let path = current_notebook_path(&state);
    let mut loaded = load_notebook(&path);
    if let Some(p) = loaded.problem {
        return Err(p);
    }
    if index >= loaded.book.reminders.len() {
        return Err("找不到对应的提醒项。".to_string());
    }
    loaded.book.reminders.remove(index);
    save_notebook(&path, &loaded.book)?;
    emit_notebook_changed(&app, &loaded);
    Ok(loaded)
}

#[tauri::command]
pub async fn build_clone_profile(
    state: State<'_, AppRuntimeState>,
    session_id: String,
    source: SourceKind,
    start_ts_ms: Option<i64>,
    end_ts_ms: Option<i64>,
) -> Result<CloneProfileReport, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止向外发送消息构建风格画像。".to_string());
    }
    if state.using_demo_fallback() {
        return Err("请先接入真实聊天索引后再构建风格画像。".to_string());
    }
    let llm = model_routes::for_role("clone_model")?;
    backend::build_clone_profile_async(
        state.db_path(),
        session_id,
        source,
        start_ts_ms,
        end_ts_ms,
        llm.base_url,
        llm.api_key,
        llm.model,
        llm.protocol,
    )
    .await
}

#[tauri::command]
pub async fn chat_bot_sandbox(
    state: State<'_, AppRuntimeState>,
    persona_id: String,
    query: String,
    history: Vec<BotChatMessage>,
    profile: Option<String>,
) -> Result<BotReply, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止调用外部模型进行沙盒对话。".to_string());
    }
    let llm = model_routes::for_role("bot_model")?;
    backend::chat_bot_live_async(
        llm.base_url,
        llm.api_key,
        llm.model,
        llm.protocol,
        persona_id,
        query,
        SandboxContext { history, profile },
    )
    .await
}

#[tauri::command]
pub fn get_agent_wechat_status() -> AgentWeChatStatusPayload {
    let dir = backend::mosu_home().join("agent-wechat");
    let dir_str = dir.display().to_string();
    if !dir.join("config.json").exists() {
        return AgentWeChatStatusPayload {
            configured: false,
            dir: dir_str,
            status: None,
            message: Some("尚未配置个人微信独立通道（默认关闭自动实发）。".to_string()),
        };
    }
    match agent_wechat::status(&dir) {
        Ok(st) => AgentWeChatStatusPayload {
            configured: true,
            dir: dir_str,
            status: Some(st),
            message: None,
        },
        Err(fault) => AgentWeChatStatusPayload {
            configured: true,
            dir: dir_str,
            status: None,
            message: Some(format!("读取个人微信通道状态失败：{fault:?}")),
        },
    }
}

#[tauri::command]
pub fn set_agent_wechat_paused(paused: bool) -> Result<AgentWeChatStatusPayload, String> {
    let dir = backend::mosu_home().join("agent-wechat");
    if !dir.join("config.json").exists() {
        return Err("尚未配置个人微信通道目录。".to_string());
    }
    agent_wechat::set_paused(&dir, paused)
        .map_err(|e| format!("更新个人微信通道暂停状态失败：{e:?}"))?;
    Ok(get_agent_wechat_status())
}

#[tauri::command]
pub fn get_source_freshness(
    state: State<'_, AppRuntimeState>,
) -> Result<Vec<SourceFreshness>, String> {
    if state.using_demo_fallback() {
        return Ok(mosu_desktop_core::samples::build_sample_snapshot().freshness);
    }
    backend::load_source_freshness(&state.db_path())
}

#[tauri::command]
pub fn scan_local_sources() -> LocalSourceScan {
    LocalSourceScan {
        wechat_dirs: backend::scan_wechat_dirs()
            .into_iter()
            .map(|p| p.display().to_string())
            .collect(),
        qqnt_dbs: backend::scan_qqnt_dbs()
            .into_iter()
            .map(|p| p.display().to_string())
            .collect(),
    }
}

#[tauri::command]
pub fn inspect_qqnt_db(db_path: String, key_text: String) -> Result<String, String> {
    backend::inspect_qqnt_db(&db_path, &key_text)
}

#[tauri::command]
pub async fn sync_wechat_source(
    app: AppHandle,
    data_dir: String,
    db_key: String,
    img_key_hex: String,
) -> Result<SourceSyncResult, String> {
    let index_path = resolve_index_path();
    let res = backend::sync_wechat_source_async(data_dir, db_key, img_key_hex, index_path).await?;
    app.state::<LiveSyncController>().notify_moments_archive();
    let _ = app.emit("mosu:freshness-changed", "wechat");
    Ok(res)
}

#[tauri::command]
pub async fn sync_qqnt_source(
    app: AppHandle,
    db_path: String,
    key_text: String,
) -> Result<SourceSyncResult, String> {
    let index_path = resolve_index_path();
    let res = backend::sync_qqnt_source_async(db_path, key_text, index_path).await?;
    let _ = app.emit("mosu:freshness-changed", "qqnt");
    Ok(res)
}

#[tauri::command]
pub async fn rebuild_index(
    app: AppHandle,
    wechat_data_dir: String,
    wechat_key: String,
    wechat_img_key: String,
    qqnt_db_path: String,
    qqnt_key: String,
) -> Result<RebuildReport, String> {
    let index_path = resolve_index_path();
    let res = backend::rebuild_index_async(
        wechat_data_dir,
        wechat_key,
        wechat_img_key,
        qqnt_db_path,
        qqnt_key,
        index_path,
    )
    .await?;
    app.state::<LiveSyncController>().notify_moments_archive();
    let _ = app.emit("mosu:freshness-changed", "all");
    Ok(res)
}

#[tauri::command]
pub async fn run_chat_export(
    state: State<'_, AppRuntimeState>,
    query: SearchQuery,
    name: String,
    format: ExportFormat,
    out_dir: Option<String>,
    incremental: bool,
    anonymize: bool,
) -> Result<ExportReport, String> {
    let dir = exports_dir(out_dir)?;
    let job = ExportJob {
        archive: state.archive(),
        query,
        name,
        format,
        out_dir: dir,
        incremental,
        anonymize: anonymize || state.demo_mode(),
    };
    job.run().await
}

#[tauri::command]
pub fn get_config() -> Result<GuiConfig, String> {
    GuiConfig::load()
}

#[tauri::command]
pub fn save_config(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    ctrl: State<'_, LiveSyncController>,
    config: GuiConfig,
    expected: GuiConfig,
) -> Result<GlobalUiState, String> {
    if config.export_dir != expected.export_dir
        && let Some(dir) = &config.export_dir
    {
        exports_dir(Some(dir.clone()))?;
    }
    config.save_checked_to(&backend::default_config_path(), &expected)?;
    ctrl.notify_config_changed();
    let _ = app.emit("mosu:config-changed", ());
    let updated = state.global_ui_state();
    windows::broadcast_ui_state(&app, &updated);
    Ok(updated)
}

#[tauri::command]
pub async fn detect_llm_models(
    state: State<'_, AppRuntimeState>,
    base_url: String,
    api_key: String,
    protocol: String,
) -> Result<Vec<DetectedModel>, String> {
    if state.demo_mode() {
        return Err("演示脱敏模式已阻止向外部模型端点发起探测请求。".to_string());
    }
    let proto = parse_protocol(&protocol).ok_or("请先选择支持的模型协议")?;
    backend::detect_models_async(base_url, api_key, proto).await
}

#[tauri::command]
pub fn get_mcp_info(state: State<'_, AppRuntimeState>) -> McpInfoPayload {
    let demo_mode = state.demo_mode();
    let snippet = demo::mcp_config(demo_mode);
    let home = if demo_mode {
        "<本地归档目录>".to_string()
    } else {
        backend::mosu_home().display().to_string()
    };
    McpInfoPayload {
        config_snippet: snippet,
        mosu_home: home,
        tools: mosu_agent::AgentToolBox::tool_definitions()
            .into_iter()
            .map(|t| McpToolItem {
                name: t.name,
                description: t.description,
            })
            .collect(),
    }
}

#[tauri::command]
pub async fn get_cache_storage_stats(
    state: State<'_, AppRuntimeState>,
) -> Result<mosu_desktop_core::CacheStorageStats, String> {
    let demo_mode = state.demo_mode();
    let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    let wc_dir = cfg
        .db_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let home = backend::mosu_home();
    tokio::task::spawn_blocking(move || {
        mosu_desktop_core::compute_cache_storage_stats(&home, wc_dir.as_deref(), demo_mode)
    })
    .await
    .map_err(|e| format!("统计本地缓存失败：{e}"))
}

#[tauri::command]
pub async fn cleanup_stale_caches(
    include_avatars: bool,
) -> Result<mosu_desktop_core::CacheCleanupReport, String> {
    let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    let wc_dir = cfg
        .db_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let home = backend::mosu_home();
    tokio::task::spawn_blocking(move || {
        mosu_desktop_core::cleanup_stale_caches(&home, wc_dir.as_deref(), include_avatars)
    })
    .await
    .map_err(|e| format!("清理本地缓存失败：{e}"))
}

#[tauri::command]
pub async fn run_system_diagnostics(
    state: State<'_, AppRuntimeState>,
) -> Result<mosu_desktop_core::DiagnosticReport, String> {
    let demo_mode = state.demo_mode();
    let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    let index_path = resolve_index_path();
    Ok(mosu_desktop_core::run_system_diagnostics_async(index_path, cfg, demo_mode).await)
}

#[tauri::command]
pub async fn wechat_sticker_cached(
    state: State<'_, AppRuntimeState>,
    md5: String,
    refresh: bool,
) -> Result<bool, String> {
    if state.is_media_blocked() || state.using_demo_fallback() {
        return Err("当前模式下无法检查本地表情".into());
    }
    tokio::task::spawn_blocking(move || backend::wechat_sticker_cached(&md5, refresh))
        .await
        .map_err(|_| "检查表情缓存失败".to_string())?
}

#[tauri::command]
pub async fn load_session_media_gallery(
    state: State<'_, AppRuntimeState>,
    source: SourceKind,
    session_id: String,
    limit: Option<usize>,
) -> Result<Vec<mosu_desktop_core::MediaGalleryItem>, String> {
    let archive = state.archive();
    let cap = limit.unwrap_or(240);
    tokio::task::spawn_blocking(move || {
        mosu_desktop_core::load_session_media_gallery(&archive, source, &session_id, cap)
    })
    .await
    .map_err(|e| format!("加载媒体画廊失败：{e}"))?
}

#[tauri::command]
pub async fn compute_duo_report(
    state: State<'_, AppRuntimeState>,
    source: SourceKind,
    session_id: String,
    session_title: String,
) -> Result<mosu_desktop_core::DuoInteractionReport, String> {
    let archive = state.archive();
    let demo_mode = state.demo_mode();
    tokio::task::spawn_blocking(move || {
        mosu_desktop_core::compute_duo_report(
            &archive,
            source,
            &session_id,
            &session_title,
            demo_mode,
        )
    })
    .await
    .map_err(|e| format!("计算双人互动报告失败：{e}"))?
}

#[tauri::command]
pub async fn export_duo_report_html(
    report: mosu_desktop_core::DuoInteractionReport,
    out_dir: Option<String>,
) -> Result<String, String> {
    let dir = exports_dir(out_dir)?;
    tokio::task::spawn_blocking(move || mosu_desktop_core::export_duo_report_html(&report, &dir))
        .await
        .map_err(|e| format!("导出双人纪念页失败：{e}"))?
        .map(|p| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::inspect_dropped_path_inner;

    #[test]
    fn inspect_dropped_path_validates_absolute_file_and_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file_path = dir.path().join("note.txt");
        std::fs::write(&file_path, "hello").expect("write temp file");

        assert_eq!(
            inspect_dropped_path_inner(file_path.to_str().unwrap()),
            Ok("file")
        );
        assert_eq!(
            inspect_dropped_path_inner(dir.path().to_str().unwrap()),
            Ok("directory")
        );
        assert!(inspect_dropped_path_inner("relative/note.txt").is_err());
        let missing = dir.path().join("missing.txt");
        assert!(inspect_dropped_path_inner(missing.to_str().unwrap()).is_err());
    }
}
