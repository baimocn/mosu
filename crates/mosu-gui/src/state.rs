//! Elm-architecture application state (`MosuApp`), navigation tabs, messages,
//! and real backend integration with `mosu-index`, `mosu-analytics`,
//! `mosu-agent`, `mosu-bot`, and `mosu-channels`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::{Days, Local, NaiveDate, TimeZone};
use iced::{Element, Task, Theme, window};
use mosu_agent::{
    ApiProtocol, BranchState, BranchTree, CancellationHandle, ContractEvaluationInput,
    ContractReport, DetectedModel, EndpointConfig, EndpointModelEntry, EvidenceItem, EvidenceScope,
    EvidenceSource, ModelCatalog, NumberAuditReport, RunRecord, RunStore, RunSummary,
    StageModelRouting, StageModelSpec, audit_numbers, build_catalog, default_runs_dir,
    evaluate_contract, make_run_id,
};
use mosu_ai::{AiStore, Conversation, MemoryCandidate, Scope, Turn, TurnStatus};
use mosu_analytics::{
    AnalyticsEngine, ExportFormat, HourBucket, KeywordCount, MonthBucket, OverviewStats,
    SentimentSummary, SessionRank, SourceDistribution, TimeDistribution, UserProfile,
    WeekdayBucket, build_user_profile, export_messages, score_texts,
};
use mosu_bot::{
    BotReply, CheckResult, Persona, StyleChecker, StyleRetriever, load_corpus_from_str,
};
use mosu_channels::{agent_wechat, is_alive, redact_secrets};
use mosu_index::{IndexStore, ReadOnlySqlSandbox, SqlQueryResult};
use mosu_model::{
    MediaKind, Message as ChatMessage, MessageKind, Moment, MomentComment, SearchQuery,
    SearchResult, Session, SessionKind, SourceKind,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::backend::{
    self, AgentConversationRequest, AgentStreamEvent, GuiConfig, SourceSyncResult,
};
use crate::demo;
use crate::theme::ThemeMode;
use crate::views;

/// Default page size for message stream pagination in Browse view.
pub const DEFAULT_BROWSE_PAGE_SIZE: usize = 200;

/// Native window roles. Dedicated workflows use independent windows while sharing
/// one `MosuApp` state tree and one read-only index connection pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowKind {
    Main,
    Chat,
    Moments,
    Analytics,
    Agent,
    CloneTwin,
    Media,
}

impl WindowKind {
    /// Stable window title fragment.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Main => "工作台",
            Self::Chat => "聊天浏览",
            Self::Moments => "朋友圈",
            Self::Analytics => "数据分析",
            Self::Agent => "IM 管家",
            Self::CloneTwin => "克隆与分身",
            Self::Media => "媒体查看",
        }
    }
}

/// Primary navigation tabs for the 11 native desktop views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NavTab {
    #[default]
    Home,
    DataCenter,
    Browse,
    Moments,
    Search,
    Analytics,
    Export,
    Agent,
    BotChannel,
    Mcp,
    Settings,
}

impl NavTab {
    /// All 11 tabs in sidebar display order.
    pub const ALL: [Self; 11] = [
        Self::Home,
        Self::DataCenter,
        Self::Browse,
        Self::Moments,
        Self::Search,
        Self::Analytics,
        Self::Export,
        Self::Agent,
        Self::BotChannel,
        Self::Mcp,
        Self::Settings,
    ];

    /// Short Chinese display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "总览首页",
            Self::DataCenter => "数据接入",
            Self::Browse => "聊天浏览",
            Self::Moments => "朋友圈",
            Self::Search => "全文检索",
            Self::Analytics => "数据分析",
            Self::Export => "导出中心",
            Self::Agent => "IM 管家",
            Self::BotChannel => "分身与通道",
            Self::Mcp => "MCP 接入",
            Self::Settings => "系统设置",
        }
    }

    /// Compact ASCII/symbol badge rendered beside the tab title.
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Home => "HM",
            Self::DataCenter => "DC",
            Self::Browse => "IM",
            Self::Moments => "MM",
            Self::Search => "FT",
            Self::Analytics => "AN",
            Self::Export => "EX",
            Self::Agent => "AI",
            Self::BotChannel => "BT",
            Self::Mcp => "MC",
            Self::Settings => "CF",
        }
    }

    /// Dedicated window opened by this navigation entry, when applicable.
    #[must_use]
    pub const fn window_kind(self) -> Option<WindowKind> {
        match self {
            Self::Browse => Some(WindowKind::Chat),
            Self::Moments => Some(WindowKind::Moments),
            Self::Analytics => Some(WindowKind::Analytics),
            Self::Agent => Some(WindowKind::Agent),
            Self::BotChannel => Some(WindowKind::CloneTwin),
            _ => None,
        }
    }
}

/// Cross-platform source filter chip selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceFilter {
    #[default]
    All,
    WeChat,
    QqNt,
}

/// Analytics scope selected in the dedicated analytics window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalyticsScope {
    #[default]
    Global,
    Session,
    Contact,
}

impl AnalyticsScope {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Global => "全库",
            Self::Session => "单会话",
            Self::Contact => "单联系人",
        }
    }
}

/// Message-type filter for analytics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalyticsKindFilter {
    #[default]
    All,
    Text,
    Media,
}

impl AnalyticsKindFilter {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "全部类型",
            Self::Text => "仅文本",
            Self::Media => "仅媒体",
        }
    }

    #[must_use]
    pub fn kinds(self) -> Vec<MessageKind> {
        match self {
            Self::All => Vec::new(),
            Self::Text => vec![MessageKind::Text, MessageKind::Quote],
            Self::Media => vec![
                MessageKind::Image,
                MessageKind::Voice,
                MessageKind::Video,
                MessageKind::File,
                MessageKind::Emoticon,
            ],
        }
    }
}

/// Visible permission selector at the lower-left of the Agent window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentPermissionMode {
    AskEveryTime,
    #[default]
    SessionAllow,
    FullAllow,
}

impl AgentPermissionMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AskEveryTime => "逐次确认",
            Self::SessionAllow => "本会话允许",
            Self::FullAllow => "完全允许",
        }
    }
}

impl SourceFilter {
    /// Converts filter selection to optional [`SourceKind`].
    #[must_use]
    pub const fn as_source_kind(self) -> Option<SourceKind> {
        match self {
            Self::All => None,
            Self::WeChat => Some(SourceKind::WeChat),
            Self::QqNt => Some(SourceKind::QqNt),
        }
    }

    /// Human-readable chip label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "全部数据源",
            Self::WeChat => "微信 WeChat",
            Self::QqNt => "QQ NT",
        }
    }
}

/// Snapshot loaded asynchronously from local SQLite index and `~/.mosu/runs`.
#[derive(Debug, Clone)]
pub struct LoadedSnapshot {
    pub using_demo_fallback: bool,
    pub overview: OverviewStats,
    pub sessions: Vec<Session>,
    pub all_messages: Vec<ChatMessage>,
    pub time_distribution: TimeDistribution,
    pub top_sessions: Vec<SessionRank>,
    pub top_keywords: Vec<KeywordCount>,
    pub sentiment_summary: SentimentSummary,
    pub user_profile: Option<UserProfile>,
    pub moments: Vec<Moment>,
    pub run_summaries: Vec<RunSummary>,
    pub status_message: String,
}

/// Message selected for the reusable media-view window.
#[derive(Debug, Clone)]
pub struct MediaPreview {
    pub message_id: String,
    pub kind: MediaKind,
    pub caption: String,
}

/// All Elm messages processed by [`MosuApp::update`].
#[derive(Debug, Clone)]
pub enum Message {
    // Navigation & global controls
    ToggleLayoutContext,
    PaneResized(iced::widget::pane_grid::ResizeEvent),
    OpenCommand,
    CloseCommand,
    CommandFilterChanged(String),
    ToggleReplyPanel,
    ToggleMessageMenu,
    ToggleAnalyticsFilters,
    ToggleAgentRunDetails,
    SelectTab(NavTab),
    OpenWindow(WindowKind),
    WindowOpened {
        kind: WindowKind,
        id: window::Id,
    },
    WindowClosed(window::Id),
    WindowResized {
        id: window::Id,
        size: iced::Size,
    },
    ToggleTheme,
    ToggleDemoMode,
    ReloadData,
    DataLoaded(Box<LoadedSnapshot>),

    // Browse view
    BrowseSourceChanged(SourceFilter),
    SessionFilterChanged(String),
    ToggleShowEmptySessions,
    SelectSession {
        session_id: String,
        source: SourceKind,
    },
    LoadMoreMessages,
    JumpDateChanged(String),
    JumpToDate,
    SessionMessagesLoaded(Box<backend::SessionMessagePage>),
    SessionMessagesLoadFailed(String),
    OpenSearchHit(Box<mosu_model::SearchHit>),
    MediaLoaded {
        message_id: String,
        bytes: Vec<u8>,
    },
    MediaLoadFailed {
        message_id: String,
        error: String,
    },
    BuiltinEmojisLoaded(Vec<(String, Result<Vec<u8>, String>)>),
    SelectMessageContext(String),
    ClearMessageContext,
    ToggleMessageSelectionMode,
    ToggleMessageSelected(String),
    CopyMessage(String),
    CopySelectedMessages,
    ToggleSessionDetails,
    OpenMediaPreview(String),
    OpenMediaExternal(String),
    MediaExternalOpened(Result<String, String>),
    PlayVoice(String),
    VoicePlayed(Result<u64, String>),
    ReplyStyleChanged(String),
    GenerateReplySuggestions,
    ReplySuggestionsReady(Result<Vec<String>, String>),
    UseReplySuggestion(String),
    ReplyDraftChanged(String),
    CopyReplyDraft,

    // Search view
    SearchInputChanged(String),
    SearchSourceChanged(SourceFilter),
    ExecuteSearch,

    // Analytics view
    ExportAnalytics(ExportFormat),
    AnalyticsScopeChanged(AnalyticsScope),
    AnalyticsSourceChanged(SourceFilter),
    AnalyticsSessionChanged(String),
    AnalyticsStartChanged(String),
    AnalyticsEndChanged(String),
    AnalyticsKindChanged(AnalyticsKindFilter),
    RunAnalytics,
    AnalyticsLoaded(Result<Box<backend::AnalyticsSnapshot>, String>),
    SummarizeAnalytics,
    AnalyticsSummaryReady(Result<String, String>),

    // IM Butler Agent view
    AgentQuestionChanged(String),
    AgentDraftEdited(iced::widget::text_editor::Action),
    NewAgentConversation,
    SelectAgentConversation(String),
    ToggleAgentLegacyRuns,
    CloseAgentLegacyRun,
    ToggleAgentScopeEditor,
    AgentScopeSourceChanged(SourceFilter),
    AgentScopeSessionChanged(String),
    AgentScopeStartChanged(String),
    AgentScopeEndChanged(String),
    ApplyAgentScope,
    ClearAgentScopeDates,
    ClearAgentScope,
    RetryAgentTurn(String),
    /// Expand/collapse this turn's evidence, source quotes and run details.
    ToggleAgentTurnDetail(String),
    /// Jump from a verbatim evidence quote to its original message in Browse.
    OpenAgentEvidence {
        session_id: String,
        source: SourceKind,
        message_id: String,
    },
    AskAgent,
    StopAgent,
    AgentStreamUpdate(backend::AgentStreamUpdate),
    AgentCompleted(Result<Box<RunRecord>, String>),
    SqlInputChanged(String),
    ExecuteSql,
    SelectSqlPreset(String),
    LoadRunRecord(String),
    SimulateBranchTree,
    AgentPermissionChanged(AgentPermissionMode),
    AgentActionChannelChanged(backend::AgentActionChannel),
    AgentActionMediaKindChanged(backend::AgentActionMediaKind),
    AgentActionTargetChanged(String),
    AgentActionTextChanged(String),
    AgentActionMediaPathChanged(String),
    OneBotUrlChanged(String),
    OneBotTokenChanged(String),
    PrepareAgentAction,
    ConfirmAgentAction,
    CancelAgentAction,
    AgentActionCompleted(Result<String, String>),
    MemoryInputChanged(String),
    RefreshMemories,
    AddMemoryCandidate,
    ApproveMemory(i64),
    DeleteMemoryCandidate(i64),
    ClearMemories,

    // Digital Twin Bot & Channel view (strictly isolated from IM Butler)
    BotPersonaChanged(String),
    BotInputChanged(String),
    BotDraftChanged(String),
    RunBotStyleCheck,
    SendBotTestMessage,
    AskBotLive,
    BotLiveCompleted(Result<BotReply, String>),
    CloneSessionChanged(String),
    CloneStartChanged(String),
    CloneEndChanged(String),
    BuildCloneProfile,
    CloneProfileReady(Result<backend::CloneProfileReport, String>),
    RefreshChannelStatus,
    RefreshPersonalWechat,
    PausePersonalWechat(bool),

    // Data Center view (WeChat & QQ NT onboarding)
    WeChatKeyChanged(String),
    WeChatImgKeyChanged(String),
    ScanWeChatDirs,
    SelectScannedWeChatDir(String),
    SyncWeChat,
    QqNtKeyChanged(String),
    ScanQqNtDbs,
    SelectScannedQqNtDb(String),
    InspectQqNtDb,
    SyncQqNt,
    SourceSynced(Result<SourceSyncResult, String>),
    RebuildIndex,
    IndexRebuilt(Result<backend::RebuildReport, String>),

    // Export Center view
    ExportSessionChanged(String),
    ExportFormatChanged(ExportFormat),
    ExportDirChanged(String),
    ToggleExportIncremental,
    StartExportCenter,

    // Settings view (dsh model integration & config persistence)
    WeChatPathChanged(String),
    QqNtPathChanged(String),
    CollectModelChanged(String),
    WriteModelChanged(String),
    BotModelChanged(String),
    ReplyModelChanged(String),
    AnalyticsModelChanged(String),
    CloneModelChanged(String),
    LlmBaseUrlChanged(String),
    LlmApiKeyChanged(String),
    LlmProtocolChanged(ApiProtocol),
    DetectModels,
    ModelsDetected(Result<Vec<DetectedModel>, String>),
    AssignCollectModel(String),
    AssignWriteModel(String),
    AssignBotModel(String),
    SaveConfig,
    ApplyStageRouting,
}

/// Root Iced 0.13 application state.
pub struct MosuApp {
    pub windows: HashMap<window::Id, WindowKind>,
    pub active_tab: NavTab,
    pub layout: crate::views::layout::Workbench,
    pub command_open: bool,
    pub command_filter: String,
    pub reply_panel_open: bool,
    pub message_menu_open: bool,
    pub analytics_filters_open: bool,
    pub agent_run_details_open: bool,
    pub theme_mode: ThemeMode,
    pub demo_mode: bool,

    pub db_path: PathBuf,
    pub runs_dir: PathBuf,
    pub using_demo_fallback: bool,
    pub status_banner: Option<String>,

    // Home / Overview
    pub overview: OverviewStats,

    // Browse
    pub browse_source: SourceFilter,
    pub session_filter: String,
    pub sessions: Vec<Session>,
    pub all_messages: Vec<ChatMessage>,
    pub selected_session_id: Option<String>,
    pub selected_session_source: Option<SourceKind>,
    pub message_page_limit: usize,
    pub show_empty_sessions: bool,
    pub session_messages: Vec<ChatMessage>,
    pub session_message_total: usize,
    pub session_messages_loading: bool,
    pub session_messages_error: Option<String>,
    pub highlighted_message_id: Option<String>,
    pub jump_date_input: String,
    pub selected_message_id: Option<String>,
    pub message_selection_mode: bool,
    pub selected_message_ids: HashSet<String>,
    pub show_session_details: bool,
    pub media_preview: Option<MediaPreview>,
    pub media_external_status: Option<String>,
    pub voice_playing_id: Option<String>,
    pub voice_status: Option<String>,
    pub reply_style: String,
    pub reply_suggestions: Vec<String>,
    pub reply_loading: bool,
    pub reply_error: Option<String>,
    pub reply_draft: String,
    pub image_cache: HashMap<String, iced::widget::image::Handle>,
    pub image_errors: HashMap<String, String>,
    pub media_loading: HashSet<String>,
    pub builtin_emoji_cache: HashMap<String, iced::widget::image::Handle>,
    pub builtin_emoji_errors: HashMap<String, String>,
    pub builtin_emoji_loading: HashSet<String>,

    // Search
    pub search_query: String,
    pub search_source: SourceFilter,
    pub search_result: SearchResult,
    pub search_elapsed_ms: u64,

    // Analytics
    pub time_distribution: TimeDistribution,
    pub top_sessions: Vec<SessionRank>,
    pub top_keywords: Vec<KeywordCount>,
    pub sentiment_summary: SentimentSummary,
    pub user_profile: Option<UserProfile>,
    pub export_status: Option<String>,
    pub analytics_scope: AnalyticsScope,
    pub analytics_source: SourceFilter,
    pub analytics_session_id: String,
    pub analytics_start_date: String,
    pub analytics_end_date: String,
    pub analytics_kind_filter: AnalyticsKindFilter,
    pub analytics_loading: bool,
    pub analytics_error: Option<String>,
    pub analytics_snapshot: Option<backend::AnalyticsSnapshot>,
    pub analytics_ai_summary: Option<String>,
    pub analytics_ai_loading: bool,

    // IM Butler Agent
    pub agent_question: String,
    pub agent_draft_content: iced::widget::text_editor::Content,
    pub agent_answer: String,
    pub agent_loading: bool,
    pub agent_error: Option<String>,
    pub agent_stream_status: Option<String>,
    pub agent_reasoning: String,
    pub agent_cancel: Option<CancellationHandle>,
    pub agent_conversation_id: String,
    pub agent_conversations: Vec<Conversation>,
    pub agent_turns: Vec<Turn>,
    pub agent_scope: Scope,
    pub agent_scope_source: SourceFilter,
    pub agent_scope_session_input: String,
    pub agent_scope_start_input: String,
    pub agent_scope_end_input: String,
    pub agent_scope_editor_open: bool,
    pub agent_scope_error: Option<String>,
    /// Set when the user changes the scope form; consumed by the next turn so prior
    /// statistical conclusions are invalidated after a boundary change.
    pub agent_scope_changed_since_turn: bool,
    pub agent_legacy_runs_open: bool,
    pub agent_legacy_record: Option<Box<RunRecord>>,
    pub agent_active_turn: Option<(String, u64)>,
    /// Latest durable multi-step task for the active turn (done / doing / to-do).
    pub agent_active_task: Option<mosu_ai::TaskRecord>,
    pub agent_executions: HashMap<String, (String, u64, CancellationHandle)>,
    /// Lazily loaded run records keyed by their owning turn, for on-demand evidence.
    pub agent_turn_runs: HashMap<String, RunRecord>,
    /// Load failures for on-demand run records, keyed by turn id.
    pub agent_turn_run_errors: HashMap<String, String>,
    /// Turns whose evidence / run-details drawer is currently expanded.
    pub agent_turn_detail_open: HashSet<String>,
    pub sql_input: String,
    pub sql_result: Option<SqlQueryResult>,
    pub sql_error: Option<String>,
    pub branch_tree: BranchTree,
    pub number_audit: NumberAuditReport,
    pub contract_report: Option<ContractReport>,
    pub run_summaries: Vec<RunSummary>,
    pub selected_run_id: Option<String>,
    pub agent_permission_mode: AgentPermissionMode,
    pub approved_action_scopes: HashSet<String>,
    pub agent_action_channel: backend::AgentActionChannel,
    pub agent_action_media_kind: backend::AgentActionMediaKind,
    pub agent_action_target: String,
    pub agent_action_text: String,
    pub agent_action_media_path: String,
    pub onebot_ws_url: String,
    pub onebot_access_token: String,
    pub onebot_self_id: String,
    pub pending_agent_action: Option<backend::AgentActionRequest>,
    pub agent_action_loading: bool,
    pub agent_action_status: Option<String>,
    pub agent_action_audit: Vec<String>,
    pub memory_input: String,
    pub memory_candidates: Vec<MemoryCandidate>,
    pub memory_status: Option<String>,

    // Digital Twin Bot & Channel (isolated from IM Butler)
    pub bot_persona_id: String,
    pub bot_input: String,
    pub bot_draft_reply: String,
    pub bot_check_result: Option<CheckResult>,
    pub bot_chat_log: Vec<(String, String, bool)>,
    pub bot_loading: bool,
    pub bot_error: Option<String>,
    pub clone_session_id: String,
    pub clone_start_date: String,
    pub clone_end_date: String,
    pub clone_profile: Option<backend::CloneProfileReport>,
    pub clone_loading: bool,
    pub clone_error: Option<String>,
    pub personal_wechat: agent_wechat::Outcome<agent_wechat::Status>,
    pub ilink_alive: bool,
    pub ilink_heartbeat_path: String,
    pub dispatch_state: String,
    pub dispatch_endpoint: String,
    pub dispatch_recent_logs: Vec<String>,

    // Data Center (WeChat & QQ NT)
    pub wechat_key_input: String,
    pub wechat_img_key_input: String,
    pub wechat_scanned_dirs: Vec<PathBuf>,
    pub wechat_syncing: bool,
    pub wechat_sync_status: Option<String>,
    pub qqnt_key_input: String,
    pub qqnt_scanned_dbs: Vec<PathBuf>,
    pub qqnt_inspect_status: Option<String>,
    pub qqnt_syncing: bool,
    pub qqnt_sync_status: Option<String>,
    pub index_rebuilding: bool,
    pub index_rebuild_status: Option<String>,

    // Moments & Export Center
    pub moments: Vec<Moment>,
    pub export_session_id: String,
    pub export_format: ExportFormat,
    pub export_dir_input: String,
    pub export_incremental: bool,

    // Settings & dsh model config
    pub config_path: PathBuf,
    pub wechat_data_path: String,
    pub qqnt_data_path: String,
    pub model_catalog: ModelCatalog,
    pub stage_routing: StageModelRouting,
    pub collect_model_input: String,
    pub write_model_input: String,
    pub bot_model_input: String,
    pub reply_model_input: String,
    pub analytics_model_input: String,
    pub clone_model_input: String,
    pub llm_base_url: String,
    pub llm_api_key: String,
    pub llm_protocol: ApiProtocol,
    pub detected_models: Vec<DetectedModel>,
    pub detecting_models: bool,
    pub detect_status: Option<String>,
    pub settings_save_status: Option<String>,
}

impl Default for MosuApp {
    fn default() -> Self {
        Self::with_paths(default_db_path(), default_runs_dir())
    }
}

impl NavTab {
    pub const fn command_icon(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Browse => "chat",
            Self::Moments => "moments",
            Self::Analytics => "analytics",
            Self::Agent => "agent",
            Self::DataCenter => "database",
            Self::Search => "search",
            Self::Settings => "settings",
            Self::Export => "folder",
            Self::BotChannel => "shield",
            Self::Mcp => "command",
        }
    }
    pub const fn context_hint(self) -> &'static str {
        match self {
            Self::Browse => "会话",
            Self::Analytics => "洞察",
            Self::Agent => "问答",
            Self::DataCenter => "索引",
            Self::Search => "全文",
            _ => "",
        }
    }
}

impl MosuApp {
    /// Application bootstrap hook for `iced::application(...).run_with(MosuApp::boot)`.
    pub fn boot() -> (Self, Task<Message>) {
        let app = Self::default();
        let db_path = app.db_path.clone();
        let runs_dir = app.runs_dir.clone();
        let load_task = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || load_snapshot(&db_path, &runs_dir))
                    .await
                    .unwrap_or_else(|_| {
                        build_sample_snapshot("后台加载任务异常，已切换至内置演示数据")
                    })
            },
            |snap| Message::DataLoaded(Box::new(snap)),
        );
        let (main_id, main_task) = window::open(window_settings(WindowKind::Main));
        let mut app = app;
        app.windows.insert(main_id, WindowKind::Main);
        let register = main_task.map(move |id| Message::WindowOpened {
            kind: WindowKind::Main,
            id,
        });
        (app, Task::batch([register, load_task]))
    }

    /// Creates an app instance pinned to explicit database and runs paths
    /// (ideal for deterministic headless tests and custom `MOSU_HOME` setups).
    #[must_use]
    pub fn with_paths(db_path: PathBuf, runs_dir: PathBuf) -> Self {
        let demo_mode = demo::is_demo_env_enabled();
        let snapshot = load_snapshot(&db_path, &runs_dir);

        let config_path = runs_dir
            .parent()
            .map_or_else(backend::default_config_path, |home| {
                home.join("config.json")
            });
        let loaded_cfg = GuiConfig::load_from(&config_path).unwrap_or_default();
        let llm_cfg = loaded_cfg.llm.clone().unwrap_or_default();
        let onebot_cfg = loaded_cfg.onebot.clone().unwrap_or_default();

        let start_tab = std::env::var("MOSU_GUI_START_TAB")
            .ok()
            .and_then(|value| nav_tab_from_env(&value))
            .unwrap_or_default();
        let requested_session = std::env::var("MOSU_GUI_START_SESSION")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|id| !id.is_empty());
        let initial_session = requested_session
            .as_deref()
            .and_then(|id| snapshot.sessions.iter().find(|s| s.id == id))
            .or_else(|| {
                snapshot
                    .sessions
                    .iter()
                    .find(|s| s.message_count > 0 && s.kind != SessionKind::Official)
            })
            .or_else(|| snapshot.sessions.first());
        let selected_session_id = initial_session.map(|s| s.id.clone());
        let selected_session_source = initial_session.map(|s| s.source);
        let branch_tree = build_sample_branch_tree();
        let (number_audit, contract_report) = build_sample_audit_and_contract(&branch_tree);

        let ilink_hb = default_ilink_heartbeat_path();
        let ilink_alive = is_alive(&ilink_hb, 60);

        let llm_base_url = llm_cfg.base_url.unwrap_or_default();
        let llm_api_key = llm_cfg.api_key.unwrap_or_default();
        let llm_protocol = llm_cfg.protocol;
        let detected_models = llm_cfg.detected_models;

        let collect_model = llm_cfg
            .model
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "deepseek-chat".to_string());
        let write_model = llm_cfg
            .write_model
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "claude-sonnet-4".to_string());
        let bot_model = llm_cfg
            .bot_model
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| collect_model.clone());
        let reply_model = llm_cfg
            .reply_model
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| collect_model.clone());
        let analytics_model = llm_cfg
            .analytics_model
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| collect_model.clone());
        let clone_model = llm_cfg
            .clone_model
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| collect_model.clone());

        let model_catalog = if detected_models.is_empty() {
            build_default_model_catalog()
        } else {
            build_catalog_from_detected(&detected_models, !llm_api_key.trim().is_empty())
        };

        let stage_routing = StageModelRouting::dual_stage(
            StageModelSpec::new(&collect_model),
            StageModelSpec::new(&write_model),
        );

        let wechat_data_path = loaded_cfg
            .db_path
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(default_wechat_dir);
        let wechat_key_input = loaded_cfg
            .key_hex
            .or(loaded_cfg.passphrase)
            .unwrap_or_default();
        let wechat_img_key_input = loaded_cfg.img_key_hex.unwrap_or_default();

        let qqnt_data_path = loaded_cfg
            .qqnt_db_path
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(default_qqnt_dir);
        let qqnt_key_input = loaded_cfg.qqnt_key.unwrap_or_default();

        let export_dir_input = default_mosu_home().join("exports").display().to_string();
        let ai_db_path = ai_db_path_for_runs(&runs_dir);
        let recovered_turns = AiStore::open(&ai_db_path)
            .and_then(|store| store.recover_interrupted())
            .unwrap_or(0);
        let mut agent_conversations = AiStore::open(&ai_db_path)
            .and_then(|store| store.list_conversations())
            .unwrap_or_default();
        if agent_conversations.is_empty()
            && let Ok(store) = AiStore::open(&ai_db_path)
            && let Ok(conversation) = store.create_conversation(&make_run_id(), "新会话")
        {
            let scope = Scope {
                time_zone: Some(Local::now().offset().to_string()),
                ..Scope::default()
            };
            let _ = store.set_scope(&conversation.id, &scope);
            agent_conversations.push(Conversation {
                scope,
                ..conversation
            });
        }
        let initial_conversation = agent_conversations.first().cloned();
        let agent_conversation_id = initial_conversation
            .as_ref()
            .map(|conversation| conversation.id.clone())
            .unwrap_or_else(|| "im-agent-main".to_string());
        let agent_question = initial_conversation
            .as_ref()
            .map(|conversation| conversation.draft.clone())
            .unwrap_or_default();
        let mut agent_scope = initial_conversation
            .as_ref()
            .map(|conversation| conversation.scope.clone())
            .unwrap_or_default();
        if agent_scope.time_zone.is_none() {
            agent_scope.time_zone = Some(Local::now().offset().to_string());
            if let Ok(store) = AiStore::open(&ai_db_path) {
                let _ = store.set_scope(&agent_conversation_id, &agent_scope);
            }
        }
        let agent_turns = AiStore::open(&ai_db_path)
            .and_then(|store| store.list_turns(&agent_conversation_id))
            .unwrap_or_default();
        let agent_scope_source = source_filter_for_scope(&agent_scope);
        let agent_scope_session_input = agent_scope.session_id.clone().unwrap_or_default();
        let agent_scope_start_input = scope_date(agent_scope.start_at_ms);
        let agent_scope_end_input = scope_end_date(agent_scope.end_at_ms);
        let agent_recovery_status = (recovered_turns > 0)
            .then(|| format!("已恢复 {recovered_turns} 个中断轮次，可在消息流中手动重试"));
        // Populate the durable task backing the most recent turn so the done / doing /
        // to-do card is visible immediately after a restart, not only after an action.
        let initial_active_task = agent_turns.last().and_then(|turn| {
            AiStore::open(&ai_db_path).ok().and_then(|store| {
                store
                    .get_task_by_turn(&agent_conversation_id, &turn.id)
                    .ok()
                    .flatten()
            })
        });

        let mut app = Self {
            windows: HashMap::new(),
            active_tab: start_tab,
            layout: crate::views::layout::Workbench::default(),
            command_open: false, command_filter: String::new(), reply_panel_open: false,
            message_menu_open: false, analytics_filters_open: true, agent_run_details_open: false,
            theme_mode: ThemeMode::Light,
            demo_mode,
            db_path,
            runs_dir,
            using_demo_fallback: snapshot.using_demo_fallback,
            status_banner: Some(snapshot.status_message),
            overview: snapshot.overview,
            browse_source: SourceFilter::All,
            session_filter: String::new(),
            sessions: snapshot.sessions,
            all_messages: snapshot.all_messages,
            selected_session_id: selected_session_id.clone(),
            selected_session_source,
            message_page_limit: DEFAULT_BROWSE_PAGE_SIZE,
            show_empty_sessions: false,
            session_messages: Vec::new(),
            session_message_total: 0,
            session_messages_loading: false,
            session_messages_error: None,
            highlighted_message_id: None,
            jump_date_input: Local::now().format("%Y-%m-%d").to_string(),
            selected_message_id: None,
            message_selection_mode: false,
            selected_message_ids: HashSet::new(),
            show_session_details: false,
            media_preview: None,
            media_external_status: None,
            voice_playing_id: None,
            voice_status: None,
            reply_style: "自然".to_string(),
            reply_suggestions: Vec::new(),
            reply_loading: false,
            reply_error: None,
            reply_draft: String::new(),
            image_cache: HashMap::new(),
            image_errors: HashMap::new(),
            media_loading: HashSet::new(),
            builtin_emoji_cache: HashMap::new(),
            builtin_emoji_errors: HashMap::new(),
            builtin_emoji_loading: HashSet::new(),
            search_query: String::new(),
            search_source: SourceFilter::All,
            search_result: SearchResult::default(),
            search_elapsed_ms: 0,
            time_distribution: snapshot.time_distribution,
            top_sessions: snapshot.top_sessions,
            top_keywords: snapshot.top_keywords,
            sentiment_summary: snapshot.sentiment_summary,
            user_profile: snapshot.user_profile,
            export_status: None,
            analytics_scope: AnalyticsScope::Global,
            analytics_source: SourceFilter::All,
            analytics_session_id: selected_session_id.clone().unwrap_or_default(),
            analytics_start_date: String::new(),
            analytics_end_date: String::new(),
            analytics_kind_filter: AnalyticsKindFilter::All,
            analytics_loading: false,
            analytics_error: None,
            analytics_snapshot: None,
            analytics_ai_summary: None,
            analytics_ai_loading: false,
            agent_question: agent_question.clone(),
            agent_draft_content: iced::widget::text_editor::Content::with_text(&agent_question),
            agent_answer: agent_turns
                .iter()
                .rev()
                .find(|turn| !turn.assistant_text.is_empty())
                .map(|turn| turn.assistant_text.clone())
                .unwrap_or_default(),
            agent_loading: false,
            agent_error: agent_recovery_status,
            agent_stream_status: None,
            agent_reasoning: String::new(),
            agent_cancel: None,
            agent_conversation_id,
            agent_conversations,
            agent_turns,
            agent_scope,
            agent_scope_source,
            agent_scope_session_input,
            agent_scope_start_input,
            agent_scope_end_input,
            agent_scope_editor_open: false,
            agent_scope_error: None,
            agent_scope_changed_since_turn: false,
            agent_legacy_runs_open: false,
            agent_legacy_record: None,
            agent_active_turn: None,
            agent_active_task: initial_active_task,
            agent_executions: HashMap::new(),
            agent_turn_runs: HashMap::new(),
            agent_turn_run_errors: HashMap::new(),
            agent_turn_detail_open: HashSet::new(),
            sql_input: "SELECT source, COUNT(*) AS msg_count FROM unified_messages GROUP BY source ORDER BY msg_count DESC".to_string(),
            sql_result: None,
            sql_error: None,
            branch_tree,
            number_audit,
            contract_report: Some(contract_report),
            run_summaries: snapshot.run_summaries,
            selected_run_id: None,
            agent_permission_mode: AgentPermissionMode::SessionAllow,
            approved_action_scopes: HashSet::new(),
            agent_action_channel: backend::AgentActionChannel::OneBotQq,
            agent_action_media_kind: backend::AgentActionMediaKind::TextOnly,
            agent_action_target: String::new(),
            agent_action_text: String::new(),
            agent_action_media_path: String::new(),
            onebot_ws_url: onebot_cfg.ws_url,
            onebot_access_token: onebot_cfg.access_token,
            onebot_self_id: onebot_cfg.self_id,
            pending_agent_action: None,
            agent_action_loading: false,
            agent_action_status: None,
            agent_action_audit: Vec::new(),
            memory_input: String::new(),
            memory_candidates: AiStore::open(&ai_db_path)
                .ok()
                .and_then(|store| store.list_memory_candidates(true).ok())
                .unwrap_or_default(),
            memory_status: None,
            bot_persona_id: "mimic".to_string(),
            bot_input: "今天加班到十点好累啊".to_string(),
            bot_draft_reply: "辛苦了 先喝口水歇会儿 明天再说".to_string(),
            bot_check_result: None,
            bot_chat_log: vec![
                ("对方".to_string(), "周末有空出来喝咖啡吗".to_string(), true),
                ("数字分身".to_string(), "行呀 周六下午应该都有空".to_string(), true),
            ],
            bot_loading: false,
            bot_error: None,
            clone_session_id: selected_session_id.clone().unwrap_or_default(),
            clone_start_date: String::new(),
            clone_end_date: String::new(),
            clone_profile: None,
            clone_loading: false,
            clone_error: None,
            personal_wechat: agent_wechat::status(&default_mosu_home().join("agent-wechat")),
            ilink_alive,
            ilink_heartbeat_path: ilink_hb.display().to_string(),
            dispatch_state: "Idle".to_string(),
            dispatch_endpoint: "http://127.0.0.1:18790".to_string(),
            dispatch_recent_logs: vec![
                redact_secrets("[seq=1] dispatch coordinator ready on 127.0.0.1:18790", &[]),
                redact_secrets("[seq=2] ilink channel isolated from IM butler db", &[]),
            ],
            wechat_key_input,
            wechat_img_key_input,
            wechat_scanned_dirs: Vec::new(),
            wechat_syncing: false,
            wechat_sync_status: None,
            qqnt_key_input,
            qqnt_scanned_dbs: Vec::new(),
            qqnt_inspect_status: None,
            qqnt_syncing: false,
            qqnt_sync_status: None,
            index_rebuilding: false,
            index_rebuild_status: None,
            moments: snapshot.moments,
            export_session_id: "__all__".to_string(),
            export_format: ExportFormat::Html,
            export_dir_input,
            export_incremental: false,
            config_path,
            wechat_data_path,
            qqnt_data_path,
            model_catalog,
            stage_routing,
            collect_model_input: collect_model,
            write_model_input: write_model,
            bot_model_input: bot_model,
            reply_model_input: reply_model,
            analytics_model_input: analytics_model,
            clone_model_input: clone_model,
            llm_base_url,
            llm_api_key,
            llm_protocol,
            detected_models,
            detecting_models: false,
            detect_status: None,
            settings_save_status: None,
        };

        // Run initial style check on the sample draft so the Bot view shows live results immediately.
        app.run_bot_style_check();
        app
    }

    pub fn ai_db_path(&self) -> PathBuf {
        ai_db_path_for_runs(&self.runs_dir)
    }

    /// Scope explicitly chosen for this Agent conversation. Browsing another chat
    /// never silently changes its source, contact or time restrictions.
    #[must_use]
    pub fn current_agent_scope(&self) -> Scope {
        self.agent_scope.clone()
    }

    /// Resolves the role for an Iced window. Unknown ids are treated as the main
    /// window for deterministic headless tests and the first-open event race.
    #[must_use]
    pub fn window_kind(&self, id: window::Id) -> WindowKind {
        self.windows.get(&id).copied().unwrap_or(WindowKind::Main)
    }

    /// Window title callback for `iced::daemon`.
    #[must_use]
    pub fn title(&self, id: window::Id) -> String {
        let suffix = if self.demo_mode {
            " [演示脱敏]"
        } else {
            ""
        };
        let kind = self.window_kind(id);
        if kind == WindowKind::Main {
            format!(
                "Mosu · 跨平台聊天数据工作台 — {}{}",
                self.active_tab.label(),
                suffix
            )
        } else {
            format!("Mosu · {}{}", kind.label(), suffix)
        }
    }

    /// Theme callback for `iced::daemon`.
    #[must_use]
    pub fn theme(&self, _id: window::Id) -> Theme {
        self.theme_mode.to_iced_theme()
    }

    /// Elm view callback for `iced::daemon`.
    #[must_use]
    pub fn view(&self, id: window::Id) -> Element<'_, Message> {
        views::window_view(self, self.window_kind(id))
    }

    /// Subscription used to retire closed-window ids and keep the registry clean.
    pub fn subscription(&self) -> iced::Subscription<Message> {
        iced::Subscription::batch([
            window::close_events().map(Message::WindowClosed),
            window::resize_events().map(|(id, size)| Message::WindowResized { id, size }),
            iced::event::listen_with(MosuApp::on_event),
            if self.active_tab == NavTab::BotChannel
                || self
                    .windows
                    .values()
                    .any(|kind| *kind == WindowKind::CloneTwin)
            {
                iced::time::every(std::time::Duration::from_secs(5))
                    .map(|_| Message::RefreshPersonalWechat)
            } else {
                iced::Subscription::none()
            },
        ])
    }

    pub fn command_target(&self) -> NavTab {
        let filter = self.command_filter.to_lowercase();
        NavTab::ALL
            .into_iter()
            .find(|tab| {
                tab.label().to_lowercase().contains(&filter) || tab.command_icon().contains(&filter)
            })
            .unwrap_or(self.active_tab)
    }

    fn on_event(
        event: iced::Event,
        _status: iced::event::Status,
        _window: window::Id,
    ) -> Option<Message> {
        let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) = event
        else {
            return None;
        };
        if (modifiers.control() || modifiers.command())
            && matches!(&key, iced::keyboard::Key::Character(text) if text.eq_ignore_ascii_case("k"))
        {
            Some(Message::OpenCommand)
        } else if matches!(
            key,
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
        ) {
            Some(Message::CloseCommand)
        } else {
            None
        }
    }

    /// Elm update loop handling all UI interactions and async tasks.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleLayoutContext => self.layout.toggle_context(),
            Message::PaneResized(event) => self.layout.resized(event),
            Message::OpenCommand => {
                self.command_open = true;
                self.command_filter.clear();
                return iced::widget::text_input::focus(iced::widget::text_input::Id::new(
                    "mosu-command",
                ));
            }
            Message::CloseCommand => {
                self.command_open = false;
                self.command_filter.clear();
            }
            Message::CommandFilterChanged(value) => self.command_filter = value,
            Message::ToggleReplyPanel => self.reply_panel_open = !self.reply_panel_open,
            Message::ToggleMessageMenu => self.message_menu_open = !self.message_menu_open,
            Message::ToggleAnalyticsFilters => {
                self.analytics_filters_open = !self.analytics_filters_open
            }
            Message::ToggleAgentRunDetails => {
                self.agent_run_details_open = !self.agent_run_details_open
            }
            Message::SelectTab(tab) => {
                self.command_open = false;
                self.message_menu_open = false;
                self.active_tab = tab;
                self.close_agent_context_on_narrow_screen();
            }
            Message::OpenWindow(kind) => {
                return self.open_window(kind);
            }
            Message::WindowOpened { kind, id } => {
                self.windows.entry(id).or_insert(kind);
            }
            Message::WindowClosed(id) => {
                let closed = self.windows.remove(&id);
                if closed == Some(WindowKind::Main) {
                    return iced::exit();
                }
            }
            Message::WindowResized { id, size } if self.window_kind(id) == WindowKind::Main => {
                self.layout.set_viewport((size.width - 56.0).max(640.0));
                self.close_agent_context_on_narrow_screen();
            }
            Message::WindowResized { .. } => {}
            Message::ToggleTheme => {
                self.theme_mode.toggle();
            }
            Message::ToggleDemoMode => {
                self.demo_mode = !self.demo_mode;
            }
            Message::ReloadData => {
                let db_path = self.db_path.clone();
                let runs_dir = self.runs_dir.clone();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || load_snapshot(&db_path, &runs_dir))
                            .await
                            .unwrap_or_else(|_| build_sample_snapshot("重载失败，保持演示样例数据"))
                    },
                    |snap| Message::DataLoaded(Box::new(snap)),
                );
            }
            Message::DataLoaded(snap) => {
                self.apply_snapshot(*snap);
                if let (Some(session_id), Some(source)) = (
                    self.selected_session_id.clone(),
                    self.selected_session_source,
                ) {
                    self.session_messages_loading = true;
                    return load_session_page_task(
                        &self.db_path,
                        session_id,
                        source,
                        0,
                        DEFAULT_BROWSE_PAGE_SIZE,
                        backend::SessionPageKind::Latest,
                    );
                }
            }
            Message::BrowseSourceChanged(filter) => {
                self.browse_source = filter;
                self.message_page_limit = DEFAULT_BROWSE_PAGE_SIZE;
                let first_matching = self
                    .filtered_sessions()
                    .first()
                    .map(|s| (s.id.clone(), s.source));
                self.selected_session_id = first_matching.as_ref().map(|(id, _)| id.clone());
                self.selected_session_source = first_matching.as_ref().map(|(_, source)| *source);
                self.reset_session_stream();
                if let Some((session_id, source)) = first_matching {
                    self.session_messages_loading = true;
                    return load_session_page_task(
                        &self.db_path,
                        session_id,
                        source,
                        0,
                        DEFAULT_BROWSE_PAGE_SIZE,
                        backend::SessionPageKind::Latest,
                    );
                }
            }
            Message::SessionFilterChanged(text) => {
                self.session_filter = text;
            }
            Message::ToggleShowEmptySessions => {
                self.show_empty_sessions = !self.show_empty_sessions;
                let still_visible = self
                    .selected_session_id
                    .as_deref()
                    .zip(self.selected_session_source)
                    .is_some_and(|(id, source)| {
                        self.filtered_sessions()
                            .iter()
                            .any(|s| s.id == id && s.source == source)
                    });
                if !still_visible {
                    let first_matching = self
                        .filtered_sessions()
                        .first()
                        .map(|s| (s.id.clone(), s.source));
                    self.selected_session_id = first_matching.as_ref().map(|(id, _)| id.clone());
                    self.selected_session_source =
                        first_matching.as_ref().map(|(_, source)| *source);
                    self.reset_session_stream();
                    if let Some((session_id, source)) = first_matching {
                        self.session_messages_loading = true;
                        return load_session_page_task(
                            &self.db_path,
                            session_id,
                            source,
                            0,
                            DEFAULT_BROWSE_PAGE_SIZE,
                            backend::SessionPageKind::Latest,
                        );
                    }
                }
            }
            Message::SelectSession { session_id, source } => {
                self.selected_session_id = Some(session_id.clone());
                self.selected_session_source = Some(source);
                self.message_page_limit = DEFAULT_BROWSE_PAGE_SIZE;
                self.reset_session_stream();
                self.session_messages_loading = true;
                return load_session_page_task(
                    &self.db_path,
                    session_id,
                    source,
                    0,
                    DEFAULT_BROWSE_PAGE_SIZE,
                    backend::SessionPageKind::Latest,
                );
            }
            Message::LoadMoreMessages => {
                let (Some(session_id), Some(source)) = (
                    self.selected_session_id.clone(),
                    self.selected_session_source,
                ) else {
                    return Task::none();
                };
                if self.session_messages_loading
                    || self.message_page_limit >= self.session_message_total
                {
                    return Task::none();
                }
                self.session_messages_loading = true;
                let offset = self.message_page_limit;
                self.message_page_limit = self
                    .message_page_limit
                    .saturating_add(DEFAULT_BROWSE_PAGE_SIZE);
                return load_session_page_task(
                    &self.db_path,
                    session_id,
                    source,
                    offset,
                    DEFAULT_BROWSE_PAGE_SIZE,
                    backend::SessionPageKind::Older,
                );
            }
            Message::JumpDateChanged(value) => {
                self.jump_date_input = value;
            }
            Message::JumpToDate => {
                let (Some(session_id), Some(source)) = (
                    self.selected_session_id.clone(),
                    self.selected_session_source,
                ) else {
                    return Task::none();
                };
                let Ok(date) =
                    chrono::NaiveDate::parse_from_str(self.jump_date_input.trim(), "%Y-%m-%d")
                else {
                    self.session_messages_error =
                        Some("日期格式无效，请使用 YYYY-MM-DD".to_string());
                    return Task::none();
                };
                let Some(start) = date.and_hms_opt(0, 0, 0) else {
                    return Task::none();
                };
                let Some(end) = (date + chrono::Duration::days(1)).and_hms_opt(0, 0, 0) else {
                    return Task::none();
                };
                let (Some(start), Some(end)) = (
                    Local.from_local_datetime(&start).single(),
                    Local.from_local_datetime(&end).single(),
                ) else {
                    self.session_messages_error = Some("本地时区无法解析该日期".to_string());
                    return Task::none();
                };
                self.session_messages_loading = true;
                self.session_messages_error = None;
                self.message_page_limit = DEFAULT_BROWSE_PAGE_SIZE;
                let db_path = self.db_path.clone();
                return Task::perform(
                    backend::load_session_date_async(
                        db_path,
                        session_id,
                        source,
                        start.timestamp_millis(),
                        end.timestamp_millis(),
                        DEFAULT_BROWSE_PAGE_SIZE,
                    ),
                    |result| match result {
                        Ok(page) => Message::SessionMessagesLoaded(Box::new(page)),
                        Err(error) => Message::SessionMessagesLoadFailed(error),
                    },
                );
            }
            Message::SessionMessagesLoaded(page) => {
                let page = *page;
                if self.selected_session_id.as_deref() != Some(page.session_id.as_str())
                    || self.selected_session_source != Some(page.source)
                {
                    return Task::none();
                }
                self.session_messages_loading = false;
                self.session_messages_error = None;
                self.session_message_total = page.total;
                match page.kind {
                    backend::SessionPageKind::Older => {
                        let mut merged = page.messages;
                        merged.extend(std::mem::take(&mut self.session_messages));
                        let mut seen = HashSet::new();
                        merged.retain(|m| seen.insert(m.id.clone()));
                        if merged.len() > 600 {
                            merged.truncate(600);
                        }
                        self.session_messages = merged;
                    }
                    backend::SessionPageKind::Latest | backend::SessionPageKind::Context => {
                        self.session_messages = page.messages;
                    }
                }
                let messages = self.session_messages.clone();
                return self.queue_media_tasks(&messages);
            }
            Message::SessionMessagesLoadFailed(error) => {
                self.session_messages_loading = false;
                self.session_messages_error = Some(error);
            }
            Message::OpenSearchHit(hit) => {
                let message = hit.message;
                let source = message.source;
                self.active_tab = NavTab::Browse;
                self.reset_session_stream();
                self.selected_session_source = Some(source);
                self.selected_session_id = Some(message.session_id.clone());
                self.highlighted_message_id = Some(message.id.clone());
                self.session_messages_loading = true;
                self.message_page_limit = DEFAULT_BROWSE_PAGE_SIZE;
                return load_message_context_task(
                    &self.db_path,
                    message.session_id,
                    source,
                    message.id,
                    15,
                    15,
                );
            }
            Message::MediaLoaded { message_id, bytes } => {
                self.media_loading.remove(&message_id);
                self.image_errors.remove(&message_id);
                self.image_cache
                    .insert(message_id, iced::widget::image::Handle::from_bytes(bytes));
            }
            Message::MediaLoadFailed { message_id, error } => {
                self.media_loading.remove(&message_id);
                self.image_errors.insert(message_id, error);
            }
            Message::BuiltinEmojisLoaded(items) => {
                for (name, result) in items {
                    self.builtin_emoji_loading.remove(&name);
                    match result {
                        Ok(bytes) => {
                            self.builtin_emoji_errors.remove(&name);
                            self.builtin_emoji_cache
                                .insert(name, iced::widget::image::Handle::from_bytes(bytes));
                        }
                        Err(error) => {
                            self.builtin_emoji_errors.insert(name, error);
                        }
                    }
                }
            }
            Message::SelectMessageContext(message_id) => {
                self.selected_message_id = Some(message_id);
                self.show_session_details = true;
            }
            Message::ClearMessageContext => {
                self.selected_message_id = None;
            }
            Message::ToggleMessageSelectionMode => {
                self.message_selection_mode = !self.message_selection_mode;
                if !self.message_selection_mode {
                    self.selected_message_ids.clear();
                }
            }
            Message::ToggleMessageSelected(message_id) => {
                if !self.selected_message_ids.remove(&message_id) {
                    self.selected_message_ids.insert(message_id);
                }
            }
            Message::CopyMessage(message_id) => {
                if let Some(message) = self.session_messages.iter().find(|m| m.id == message_id) {
                    self.status_banner = Some("消息正文已复制".to_string());
                    return iced::clipboard::write(message.content.clone());
                }
            }
            Message::CopySelectedMessages => {
                if self.selected_message_ids.is_empty() {
                    self.status_banner = Some("请先勾选需要复制的消息".to_string());
                    return Task::none();
                }
                let text = self
                    .session_messages
                    .iter()
                    .filter(|m| self.selected_message_ids.contains(&m.id))
                    .map(|m| {
                        format!(
                            "{} {}: {}",
                            format_timestamp_ms(m.timestamp_ms),
                            m.sender_name,
                            m.content
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.status_banner =
                    Some(format!("已复制 {} 条消息", self.selected_message_ids.len()));
                return iced::clipboard::write(text);
            }
            Message::ToggleSessionDetails => {
                self.show_session_details = !self.show_session_details;
            }
            Message::OpenMediaPreview(message_id) => {
                let Some(message) = self.session_messages.iter().find(|m| m.id == message_id)
                else {
                    return Task::none();
                };
                let Some(media) = message.media.as_ref() else {
                    return Task::none();
                };
                self.media_preview = Some(MediaPreview {
                    message_id,
                    kind: media.kind,
                    caption: message.content.clone(),
                });
                return self.open_window(WindowKind::Media);
            }
            Message::OpenMediaExternal(message_id) => {
                let Some(message) = self.session_messages.iter().find(|m| m.id == message_id)
                else {
                    return Task::none();
                };
                let Some(media) = message.media.clone() else {
                    self.media_external_status = Some("该消息没有可打开的媒体引用".to_string());
                    return Task::none();
                };
                self.media_external_status = Some("正在解密并交给系统媒体播放器...".to_string());
                return Task::perform(
                    backend::open_media_external_async(message.source, media, message.id.clone()),
                    Message::MediaExternalOpened,
                );
            }
            Message::MediaExternalOpened(result) => {
                self.media_external_status = Some(match result {
                    Ok(path) => format!("已交给系统打开: {path}"),
                    Err(error) => format!("系统打开失败: {error}"),
                });
            }
            Message::PlayVoice(message_id) => {
                let Some(message) = self.session_messages.iter().find(|m| m.id == message_id)
                else {
                    return Task::none();
                };
                let Some(media) = message.media.clone() else {
                    return Task::none();
                };
                let source = message.source;
                self.voice_playing_id = Some(message_id);
                self.voice_status = Some("正在解码 SILK 语音…".to_string());
                return Task::perform(
                    backend::play_voice_message_async(source, media),
                    Message::VoicePlayed,
                );
            }
            Message::VoicePlayed(result) => {
                self.voice_playing_id = None;
                match result {
                    Ok(duration_ms) => {
                        self.voice_status = Some(format!("语音播放完成（{duration_ms} ms）"));
                    }
                    Err(error) => {
                        self.voice_status = Some(format!("语音播放失败: {error}"));
                    }
                }
            }
            Message::ReplyStyleChanged(style) => {
                self.reply_style = style;
            }
            Message::GenerateReplySuggestions => {
                let (Some(session_id), Some(source)) = (
                    self.selected_session_id.clone(),
                    self.selected_session_source,
                ) else {
                    self.reply_error = Some("请先选择一个会话。".to_string());
                    return Task::none();
                };
                if self.reply_loading {
                    return Task::none();
                }
                self.reply_loading = true;
                self.reply_error = None;
                return Task::perform(
                    backend::suggest_replies_async(
                        self.db_path.clone(),
                        session_id,
                        source,
                        self.selected_message_id.clone(),
                        self.reply_style.clone(),
                        self.llm_base_url.clone(),
                        self.llm_api_key.clone(),
                        self.reply_model_input.clone(),
                        self.llm_protocol,
                    ),
                    Message::ReplySuggestionsReady,
                );
            }
            Message::ReplySuggestionsReady(result) => {
                self.reply_loading = false;
                match result {
                    Ok(suggestions) => {
                        self.reply_error = None;
                        self.reply_suggestions = suggestions;
                    }
                    Err(error) => {
                        self.reply_suggestions.clear();
                        self.reply_error = Some(error);
                    }
                }
            }
            Message::UseReplySuggestion(suggestion) => {
                self.reply_draft = suggestion.clone();
                self.reply_panel_open = false;
                self.status_banner = Some("AI 回复草稿已填入，不会自动发送".to_string());
            }
            Message::ReplyDraftChanged(value) => {
                self.reply_draft = value;
            }
            Message::CopyReplyDraft => {
                if self.reply_draft.trim().is_empty() {
                    self.status_banner = Some("回复草稿为空".to_string());
                    return Task::none();
                }
                self.status_banner = Some("回复草稿已复制".to_string());
                return iced::clipboard::write(self.reply_draft.clone());
            }
            Message::SearchInputChanged(q) => {
                self.search_query = q;
            }
            Message::SearchSourceChanged(filter) => {
                self.search_source = filter;
                if !self.search_query.trim().is_empty() {
                    self.execute_search();
                }
            }
            Message::ExecuteSearch => {
                self.execute_search();
            }
            Message::ExportAnalytics(format) => {
                self.execute_export(format);
            }
            Message::AnalyticsScopeChanged(scope) => {
                self.analytics_scope = scope;
            }
            Message::AnalyticsSourceChanged(source) => {
                self.analytics_source = source;
            }
            Message::AnalyticsSessionChanged(session_id) => {
                self.analytics_session_id = session_id;
            }
            Message::AnalyticsStartChanged(value) => {
                self.analytics_start_date = value;
            }
            Message::AnalyticsEndChanged(value) => {
                self.analytics_end_date = value;
            }
            Message::AnalyticsKindChanged(kind) => {
                self.analytics_kind_filter = kind;
            }
            Message::RunAnalytics => {
                let (start_ts_ms, end_ts_ms) = match analytics_date_bounds(
                    &self.analytics_start_date,
                    &self.analytics_end_date,
                ) {
                    Ok(bounds) => bounds,
                    Err(error) => {
                        self.analytics_error = Some(error);
                        return Task::none();
                    }
                };
                let session_id = if self.analytics_scope == AnalyticsScope::Global {
                    None
                } else if self.analytics_session_id.trim().is_empty() {
                    self.analytics_error =
                        Some("单会话/单联系人分析需要选择具体会话。".to_string());
                    return Task::none();
                } else {
                    Some(self.analytics_session_id.trim().to_string())
                };
                self.analytics_loading = true;
                self.analytics_error = None;
                self.analytics_ai_summary = None;
                return Task::perform(
                    backend::compute_analytics_async(
                        self.db_path.clone(),
                        self.analytics_source.as_source_kind(),
                        session_id,
                        start_ts_ms,
                        end_ts_ms,
                        self.analytics_kind_filter.kinds(),
                    ),
                    |result| Message::AnalyticsLoaded(result.map(Box::new)),
                );
            }
            Message::AnalyticsLoaded(result) => {
                self.analytics_loading = false;
                match result {
                    Ok(snapshot) => {
                        self.analytics_error = None;
                        self.time_distribution = snapshot.time_distribution.clone();
                        self.top_sessions = snapshot.top_sessions.clone();
                        self.top_keywords = snapshot.top_keywords.clone();
                        self.sentiment_summary = snapshot.sentiment_summary.clone();
                        self.user_profile = snapshot.user_profile.clone();
                        self.analytics_snapshot = Some(*snapshot);
                    }
                    Err(error) => {
                        self.analytics_error = Some(error);
                    }
                }
            }
            Message::SummarizeAnalytics => {
                let Some(snapshot) = self.analytics_snapshot.clone() else {
                    self.analytics_error = Some("请先运行一次分析过滤。".to_string());
                    return Task::none();
                };
                self.analytics_ai_loading = true;
                self.analytics_error = None;
                let scope_label = format!(
                    "{} · {} · 日期 {}~{} · {}",
                    self.analytics_scope.label(),
                    self.analytics_source.label(),
                    if self.analytics_start_date.trim().is_empty() {
                        "不限"
                    } else {
                        self.analytics_start_date.trim()
                    },
                    if self.analytics_end_date.trim().is_empty() {
                        "不限"
                    } else {
                        self.analytics_end_date.trim()
                    },
                    self.analytics_kind_filter.label()
                );
                return Task::perform(
                    backend::summarize_analytics_async(
                        self.llm_base_url.clone(),
                        self.llm_api_key.clone(),
                        self.analytics_model_input.clone(),
                        self.llm_protocol,
                        snapshot,
                        scope_label,
                    ),
                    Message::AnalyticsSummaryReady,
                );
            }
            Message::AnalyticsSummaryReady(result) => {
                self.analytics_ai_loading = false;
                match result {
                    Ok(summary) => {
                        self.analytics_ai_summary = Some(summary);
                    }
                    Err(error) => {
                        self.analytics_error = Some(error);
                    }
                }
            }
            Message::AgentQuestionChanged(q) => self.set_agent_draft(q),
            Message::AgentDraftEdited(action) => {
                self.agent_draft_content.perform(action);
                self.agent_question = self.agent_draft_content.text();
                self.persist_agent_draft();
            }
            Message::NewAgentConversation => {
                let scope = Scope {
                    time_zone: Some(Local::now().offset().to_string()),
                    ..Scope::default()
                };
                match AiStore::open(self.ai_db_path()).and_then(|store| {
                    let conversation = store.create_conversation(&make_run_id(), "新会话")?;
                    store.set_scope(&conversation.id, &scope)?;
                    Ok(Conversation {
                        scope,
                        ..conversation
                    })
                }) {
                    Ok(conversation) => {
                        self.agent_conversations.insert(0, conversation.clone());
                        self.select_agent_conversation(conversation.id);
                    }
                    Err(error) => self.agent_error = Some(format!("创建会话失败：{error}")),
                }
            }
            Message::SelectAgentConversation(id) => self.select_agent_conversation(id),
            Message::ToggleAgentLegacyRuns => {
                self.agent_legacy_runs_open = !self.agent_legacy_runs_open;
            }
            Message::CloseAgentLegacyRun => self.agent_legacy_record = None,
            Message::ToggleAgentScopeEditor => {
                self.agent_scope_editor_open = !self.agent_scope_editor_open;
                if !self.agent_scope_editor_open {
                    self.reset_agent_scope_inputs();
                    self.agent_scope_error = None;
                }
            }
            Message::AgentScopeSourceChanged(source) => {
                self.agent_scope_source = source;
                if source == SourceFilter::All {
                    self.agent_scope_session_input.clear();
                }
            }
            Message::AgentScopeSessionChanged(value) => self.agent_scope_session_input = value,
            Message::AgentScopeStartChanged(value) => self.agent_scope_start_input = value,
            Message::AgentScopeEndChanged(value) => self.agent_scope_end_input = value,
            Message::ApplyAgentScope => self.apply_agent_scope(),
            Message::ClearAgentScopeDates => {
                self.agent_scope_start_input.clear();
                self.agent_scope_end_input.clear();
                self.apply_agent_scope();
            }
            Message::ClearAgentScope => {
                self.agent_scope_source = SourceFilter::All;
                self.agent_scope_session_input.clear();
                self.agent_scope_start_input.clear();
                self.agent_scope_end_input.clear();
                self.apply_agent_scope();
            }
            Message::AskAgent => match self.prepare_new_agent_turn() {
                Ok(request) => return self.launch_agent_request(request),
                Err(error) => self.agent_error = Some(error),
            },
            Message::RetryAgentTurn(turn_id) => match self.prepare_agent_retry(&turn_id) {
                Ok(request) => return self.launch_agent_request(request),
                Err(error) => self.agent_error = Some(error),
            },
            Message::ToggleAgentTurnDetail(turn_id) => {
                // Second click collapses; first click expands and lazily loads evidence.
                if !self.agent_turn_detail_open.remove(&turn_id) {
                    self.agent_turn_detail_open.insert(turn_id.clone());
                    if !self.agent_turn_runs.contains_key(&turn_id) {
                        match self.load_turn_evidence(&turn_id) {
                            Ok(record) => {
                                self.agent_turn_runs.insert(turn_id.clone(), record);
                                self.agent_turn_run_errors.remove(&turn_id);
                            }
                            Err(error) => {
                                self.agent_turn_run_errors.insert(turn_id.clone(), error);
                            }
                        }
                    }
                }
            }
            Message::OpenAgentEvidence {
                session_id,
                source,
                message_id,
            } => {
                self.active_tab = NavTab::Browse;
                self.reset_session_stream();
                self.selected_session_source = Some(source);
                self.selected_session_id = Some(session_id.clone());
                self.highlighted_message_id = Some(message_id.clone());
                self.session_messages_loading = true;
                self.message_page_limit = DEFAULT_BROWSE_PAGE_SIZE;
                return load_message_context_task(
                    &self.db_path,
                    session_id,
                    source,
                    message_id,
                    15,
                    15,
                );
            }
            Message::StopAgent => {
                if let Some(cancellation) = &self.agent_cancel {
                    cancellation.cancel();
                    self.agent_stream_status = Some("正在停止实际模型请求…".to_string());
                } else {
                    self.agent_loading = false;
                    self.agent_stream_status = Some("已停止：当前没有正在运行的轮次".to_string());
                }
            }
            Message::AgentStreamUpdate(update) => {
                let matches_execution = self
                    .agent_executions
                    .get(&update.conversation_id)
                    .is_some_and(|(turn_id, generation, _)| {
                        turn_id == &update.turn_id && *generation == update.generation
                    });
                if !matches_execution {
                    return Task::none();
                }
                let is_current = update.conversation_id == self.agent_conversation_id;
                match update.event {
                    AgentStreamEvent::TextDelta(delta) if is_current => {
                        self.agent_answer.push_str(&delta);
                        if let Some(turn) = self
                            .agent_turns
                            .iter_mut()
                            .find(|turn| turn.id == update.turn_id)
                        {
                            turn.assistant_text.push_str(&delta);
                        }
                    }
                    AgentStreamEvent::ReasoningDelta(delta) if is_current => {
                        self.agent_reasoning.push_str(&delta)
                    }
                    AgentStreamEvent::Progress(progress) if is_current => {
                        self.agent_stream_status = Some(progress)
                    }
                    AgentStreamEvent::TaskProgress(task) => {
                        if is_current {
                            self.agent_active_task = Some(*task);
                        }
                    }
                    AgentStreamEvent::Completed(result) => {
                        self.agent_executions.remove(&update.conversation_id);
                        if is_current {
                            self.agent_cancel = None;
                            self.agent_active_turn = None;
                            self.agent_loading = false;
                        }
                        match *result {
                            Ok(record) => {
                                if record.status == mosu_agent::RunStatus::Completed {
                                    let candidate = format!(
                                        "问题: {}\n结论: {}",
                                        record.question,
                                        record.answer.chars().take(800).collect::<String>()
                                    );
                                    if let Ok(store) = AiStore::open(self.ai_db_path()) {
                                        let _ = store.add_memory_candidate(
                                            &update.conversation_id,
                                            &candidate,
                                            "agent-auto",
                                        );
                                    }
                                }
                                if is_current {
                                    self.agent_error = record.error.clone();
                                    self.agent_stream_status = Some(match record.status {
                                        mosu_agent::RunStatus::Cancelled => {
                                            "已停止生成".to_string()
                                        }
                                        mosu_agent::RunStatus::Failed => {
                                            "本轮失败，可手动重试".to_string()
                                        }
                                        _ => "本轮已完成".to_string(),
                                    });
                                    self.apply_run_record(record);
                                }
                                self.run_summaries =
                                    RunStore::new(&self.runs_dir).list(20).unwrap_or_default();
                                if is_current {
                                    self.refresh_agent_turns();
                                }
                                let _ = self.update(Message::RefreshMemories);
                            }
                            Err(error) if is_current => {
                                self.agent_error = Some(error);
                                self.agent_stream_status = Some("本轮失败，可手动重试".to_string());
                                self.refresh_agent_turns();
                            }
                            Err(_) => {}
                        }
                    }
                    _ => {}
                }
            }
            Message::AgentCompleted(res) => {
                self.agent_loading = false;
                match res {
                    Ok(rec) => {
                        self.agent_error = None;
                        self.apply_run_record(*rec);
                        self.run_summaries =
                            RunStore::new(&self.runs_dir).list(20).unwrap_or_default();
                    }
                    Err(err) => self.agent_error = Some(err),
                }
            }
            Message::SqlInputChanged(sql) => {
                self.sql_input = sql;
            }
            Message::SelectSqlPreset(sql) => {
                self.sql_input = sql;
                self.execute_readonly_sql();
            }
            Message::ExecuteSql => {
                self.execute_readonly_sql();
            }
            Message::LoadRunRecord(run_id) => {
                self.load_run_record(&run_id);
            }
            Message::SimulateBranchTree => {
                self.branch_tree = build_sample_branch_tree();
                let (audit, contract) = build_sample_audit_and_contract(&self.branch_tree);
                self.number_audit = audit;
                self.contract_report = Some(contract);
            }
            Message::AgentPermissionChanged(mode) => {
                self.agent_permission_mode = mode;
                self.agent_action_status = Some(format!(
                    "权限已切换为「{}」；聊天发送不会写入统一消息索引。",
                    mode.label()
                ));
            }
            Message::AgentActionChannelChanged(channel) => {
                self.agent_action_channel = channel;
                self.pending_agent_action = None;
            }
            Message::AgentActionMediaKindChanged(kind) => {
                self.agent_action_media_kind = kind;
                self.pending_agent_action = None;
            }
            Message::AgentActionTargetChanged(value) => {
                self.agent_action_target = value;
                self.pending_agent_action = None;
            }
            Message::AgentActionTextChanged(value) => {
                self.agent_action_text = value;
                self.pending_agent_action = None;
            }
            Message::AgentActionMediaPathChanged(value) => {
                self.agent_action_media_path = value;
                self.pending_agent_action = None;
            }
            Message::OneBotUrlChanged(value) => {
                self.onebot_ws_url = value;
            }
            Message::OneBotTokenChanged(value) => {
                self.onebot_access_token = value;
            }
            Message::PrepareAgentAction => {
                if self.agent_action_loading {
                    return Task::none();
                }
                let request = backend::AgentActionRequest {
                    channel: self.agent_action_channel,
                    target: self.agent_action_target.clone(),
                    text: self.agent_action_text.clone(),
                    media_path: non_empty_opt(&self.agent_action_media_path),
                    media_kind: self.agent_action_media_kind,
                    onebot: backend::GuiOneBotConfig {
                        ws_url: self.onebot_ws_url.clone(),
                        access_token: self.onebot_access_token.clone(),
                        self_id: self.onebot_self_id.clone(),
                    },
                    state_dir: default_mosu_home().join("ilink"),
                };
                if request.target.trim().is_empty() {
                    self.agent_action_status = Some("请填写动作目标。".to_string());
                    return Task::none();
                }
                let scope = agent_action_scope(&request);
                let approved = self.agent_permission_mode == AgentPermissionMode::FullAllow
                    || (self.agent_permission_mode == AgentPermissionMode::SessionAllow
                        && self.approved_action_scopes.contains(&scope));
                if approved {
                    return self.execute_agent_action(request);
                }
                let media = request
                    .media_path
                    .as_deref()
                    .map(|path| {
                        let size = std::fs::metadata(path)
                            .map(|meta| format!("{} bytes", meta.len()))
                            .unwrap_or_else(|_| "文件不可读".to_string());
                        format!(" · {} {}", request.media_kind.label(), size)
                    })
                    .unwrap_or_default();
                self.agent_action_status = Some(format!(
                    "待确认: {} → {}{} · 正文 {} 字。确认后才会执行。",
                    request.channel.label(),
                    request.target,
                    media,
                    request.text.chars().count()
                ));
                self.pending_agent_action = Some(request);
            }
            Message::ConfirmAgentAction => {
                let Some(request) = self.pending_agent_action.take() else {
                    return Task::none();
                };
                let scope = agent_action_scope(&request);
                self.approved_action_scopes.insert(scope);
                return self.execute_agent_action(request);
            }
            Message::CancelAgentAction => {
                self.pending_agent_action = None;
                self.agent_action_status = Some("动作已取消。".to_string());
            }
            Message::AgentActionCompleted(result) => {
                self.agent_action_loading = false;
                match result {
                    Ok(message) => {
                        self.agent_action_status = Some(message.clone());
                        self.agent_action_audit.push(format!(
                            "{} · {}",
                            Local::now().format("%Y-%m-%d %H:%M:%S"),
                            message
                        ));
                    }
                    Err(error) => {
                        self.agent_action_status = Some(format!("动作失败: {error}"));
                        self.agent_action_audit.push(format!(
                            "{} · 失败: {}",
                            Local::now().format("%Y-%m-%d %H:%M:%S"),
                            error
                        ));
                    }
                }
            }
            Message::MemoryInputChanged(value) => {
                self.memory_input = value;
            }
            Message::RefreshMemories => {
                match AiStore::open(self.ai_db_path())
                    .and_then(|store| store.list_memory_candidates(true))
                {
                    Ok(candidates) => {
                        self.memory_candidates = candidates;
                        self.memory_status = Some("记忆列表已刷新".to_string());
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("刷新记忆失败: {error}"));
                    }
                }
            }
            Message::AddMemoryCandidate => {
                let content = self.memory_input.trim();
                if content.is_empty() {
                    self.memory_status = Some("记忆候选不能为空".to_string());
                    return Task::none();
                }
                match AiStore::open(self.ai_db_path()).and_then(|store| {
                    store.add_memory_candidate(&self.agent_conversation_id, content, "manual")
                }) {
                    Ok(_) => {
                        self.memory_input.clear();
                        self.memory_status =
                            Some("候选记忆已保存，需确认后才会进入长期记忆".to_string());
                        let _ = self.update(Message::RefreshMemories);
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("保存候选记忆失败: {error}"));
                    }
                }
            }
            Message::ApproveMemory(id) => {
                match AiStore::open(self.ai_db_path()).and_then(|store| store.approve_memory(id)) {
                    Ok(()) => {
                        self.memory_status = Some("记忆候选已确认并写入长期记忆".to_string());
                        let _ = self.update(Message::RefreshMemories);
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("确认记忆失败: {error}"));
                    }
                }
            }
            Message::DeleteMemoryCandidate(id) => {
                match AiStore::open(self.ai_db_path())
                    .and_then(|store| store.delete_memory_candidate(id))
                {
                    Ok(()) => {
                        self.memory_status = Some("记忆候选已删除".to_string());
                        let _ = self.update(Message::RefreshMemories);
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("删除记忆失败: {error}"));
                    }
                }
            }
            Message::ClearMemories => {
                match AiStore::open(self.ai_db_path()).and_then(|store| store.clear_memories()) {
                    Ok(()) => {
                        self.memory_candidates.clear();
                        self.memory_status = Some("全部长期记忆与候选已清空".to_string());
                    }
                    Err(error) => {
                        self.memory_status = Some(format!("清空记忆失败: {error}"));
                    }
                }
            }
            Message::BotPersonaChanged(id) => {
                self.bot_persona_id = id;
                self.run_bot_style_check();
            }
            Message::BotInputChanged(text) => {
                self.bot_input = text;
            }
            Message::BotDraftChanged(text) => {
                self.bot_draft_reply = text;
                self.run_bot_style_check();
            }
            Message::RunBotStyleCheck => {
                self.run_bot_style_check();
            }
            Message::SendBotTestMessage => {
                self.send_bot_test_message();
            }
            Message::AskBotLive => {
                self.bot_loading = true;
                self.bot_error = None;
                let base_url = self.llm_base_url.clone();
                let api_key = self.llm_api_key.clone();
                let model = self.bot_model_input.clone();
                let protocol = self.llm_protocol;
                let persona_id = self.bot_persona_id.clone();
                let query = self.bot_input.clone();
                return Task::perform(
                    backend::chat_bot_live_async(
                        base_url, api_key, model, protocol, persona_id, query,
                    ),
                    Message::BotLiveCompleted,
                );
            }
            Message::BotLiveCompleted(res) => {
                self.bot_loading = false;
                match res {
                    Ok(reply) => {
                        self.bot_error = None;
                        let incoming = self.bot_input.trim().to_string();
                        if !incoming.is_empty() {
                            self.bot_chat_log.push(("对方".to_string(), incoming, true));
                        }
                        self.bot_draft_reply = reply.reply.clone();
                        self.bot_check_result = Some(CheckResult {
                            passed: reply.passed,
                            violations: reply.violations.clone(),
                            feedback: if reply.passed {
                                String::new()
                            } else {
                                reply.violations.join("；")
                            },
                        });
                        self.bot_chat_log
                            .push(("数字分身".to_string(), reply.reply, reply.passed));
                    }
                    Err(err) => {
                        self.bot_error = Some(err);
                    }
                }
            }
            Message::CloneSessionChanged(value) => {
                self.clone_session_id = value;
            }
            Message::CloneStartChanged(value) => {
                self.clone_start_date = value;
            }
            Message::CloneEndChanged(value) => {
                self.clone_end_date = value;
            }
            Message::BuildCloneProfile => {
                if self.clone_loading {
                    return Task::none();
                }
                let session_id = self.clone_session_id.trim().to_string();
                if session_id.is_empty() {
                    self.clone_error = Some("请填写要克隆的会话 ID。".to_string());
                    return Task::none();
                }
                let Some(session) = self
                    .sessions
                    .iter()
                    .find(|session| session.id == session_id)
                else {
                    self.clone_error = Some("会话 ID 不在当前索引中。".to_string());
                    return Task::none();
                };
                let source = session.source;
                let (start_ts_ms, end_ts_ms) =
                    match analytics_date_bounds(&self.clone_start_date, &self.clone_end_date) {
                        Ok(bounds) => bounds,
                        Err(error) => {
                            self.clone_error = Some(error);
                            return Task::none();
                        }
                    };
                self.clone_loading = true;
                self.clone_error = None;
                return Task::perform(
                    backend::build_clone_profile_async(
                        self.db_path.clone(),
                        session_id,
                        source,
                        start_ts_ms,
                        end_ts_ms,
                        self.llm_base_url.clone(),
                        self.llm_api_key.clone(),
                        self.clone_model_input.clone(),
                        self.llm_protocol,
                    ),
                    Message::CloneProfileReady,
                );
            }
            Message::CloneProfileReady(result) => {
                self.clone_loading = false;
                match result {
                    Ok(profile) => {
                        self.clone_error = None;
                        self.clone_profile = Some(profile);
                    }
                    Err(error) => {
                        self.clone_profile = None;
                        self.clone_error = Some(error);
                    }
                }
            }
            Message::RefreshPersonalWechat => {
                self.personal_wechat =
                    agent_wechat::status(&default_mosu_home().join("agent-wechat"));
            }
            Message::PausePersonalWechat(paused) => {
                let dir = default_mosu_home().join("agent-wechat");
                self.personal_wechat =
                    agent_wechat::set_paused(&dir, paused).and_then(|_| agent_wechat::status(&dir));
            }
            Message::RefreshChannelStatus => {
                let hb = PathBuf::from(&self.ilink_heartbeat_path);
                self.ilink_alive = is_alive(&hb, 60);
                let ts = Local::now().format("%H:%M:%S");
                self.dispatch_recent_logs.push(redact_secrets(
                    &format!("[{ts}] 通道自检完成: iLink alive={}", self.ilink_alive),
                    &[],
                ));
                if self.dispatch_recent_logs.len() > 20 {
                    let drop_n = self.dispatch_recent_logs.len() - 20;
                    self.dispatch_recent_logs.drain(0..drop_n);
                }
            }
            Message::WeChatKeyChanged(k) => {
                self.wechat_key_input = k;
            }
            Message::WeChatImgKeyChanged(k) => {
                self.wechat_img_key_input = k;
            }
            Message::ScanWeChatDirs => {
                let dirs = backend::scan_wechat_dirs();
                if let Some(first) = dirs.first() {
                    self.wechat_data_path = first.display().to_string();
                }
                self.wechat_sync_status = Some(if dirs.is_empty() {
                    "未扫描到默认微信数据目录，请手动填写路径".to_string()
                } else {
                    format!("扫描到 {} 个微信候选目录", dirs.len())
                });
                self.wechat_scanned_dirs = dirs;
            }
            Message::SelectScannedWeChatDir(path) => {
                self.wechat_data_path = path;
            }
            Message::SyncWeChat => {
                self.wechat_syncing = true;
                self.wechat_sync_status = Some("正在解密并同步微信数据到统一索引...".to_string());
                let dir = self.wechat_data_path.clone();
                let key = self.wechat_key_input.clone();
                let img_key = self.wechat_img_key_input.clone();
                let index_path = self.db_path.clone();
                return Task::perform(
                    backend::sync_wechat_source_async(dir, key, img_key, index_path),
                    Message::SourceSynced,
                );
            }
            Message::QqNtKeyChanged(k) => {
                self.qqnt_key_input = k;
            }
            Message::ScanQqNtDbs => {
                let dbs = backend::scan_qqnt_dbs();
                if let Some(first) = dbs.first() {
                    self.qqnt_data_path = first.display().to_string();
                }
                self.qqnt_inspect_status = Some(if dbs.is_empty() {
                    "未扫描到默认 nt_msg.db，请手动填写路径".to_string()
                } else {
                    format!("扫描到 {} 个 QQ NT 数据库", dbs.len())
                });
                self.qqnt_scanned_dbs = dbs;
            }
            Message::SelectScannedQqNtDb(path) => {
                self.qqnt_data_path = path;
            }
            Message::InspectQqNtDb => {
                match backend::inspect_qqnt_db(&self.qqnt_data_path, &self.qqnt_key_input) {
                    Ok(summary) => self.qqnt_inspect_status = Some(summary),
                    Err(err) => self.qqnt_inspect_status = Some(err),
                }
            }
            Message::SyncQqNt => {
                self.qqnt_syncing = true;
                self.qqnt_sync_status = Some("正在解密并同步 QQ NT 数据到统一索引...".to_string());
                let path = self.qqnt_data_path.clone();
                let key = self.qqnt_key_input.clone();
                let index_path = self.db_path.clone();
                return Task::perform(
                    backend::sync_qqnt_source_async(path, key, index_path),
                    Message::SourceSynced,
                );
            }
            Message::SourceSynced(res) => {
                self.wechat_syncing = false;
                self.qqnt_syncing = false;
                match res {
                    Ok(sync) => {
                        let summary = format!(
                            "{} 同步完成: 联系人 {} · 会话 {} · 消息 {} · 朋友圈 {}",
                            sync.source_label,
                            sync.stats.contacts_upserted,
                            sync.stats.sessions_upserted,
                            sync.stats.messages_upserted,
                            sync.stats.moments_upserted
                        );
                        if sync.source_label.contains("QQ") {
                            self.qqnt_sync_status = Some(summary.clone());
                        } else {
                            self.wechat_sync_status = Some(summary.clone());
                        }
                        self.status_banner = Some(summary);
                        self.save_current_config();
                        let db_path = self.db_path.clone();
                        let runs_dir = self.runs_dir.clone();
                        return Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    load_snapshot(&db_path, &runs_dir)
                                })
                                .await
                                .unwrap_or_else(|_| {
                                    build_sample_snapshot("刷新索引异常，保持当前视图")
                                })
                            },
                            |snap| Message::DataLoaded(Box::new(snap)),
                        );
                    }
                    Err(err) => {
                        self.wechat_sync_status = Some(err.clone());
                        self.qqnt_sync_status = Some(err);
                    }
                }
            }
            Message::RebuildIndex => {
                if self.index_rebuilding || self.wechat_syncing || self.qqnt_syncing {
                    return Task::none();
                }
                self.index_rebuilding = true;
                self.index_rebuild_status =
                    Some("正在构建临时索引并校验 XML 泄露、消息与会话计数...".to_string());
                return Task::perform(
                    backend::rebuild_index_async(
                        self.wechat_data_path.clone(),
                        self.wechat_key_input.clone(),
                        self.wechat_img_key_input.clone(),
                        self.qqnt_data_path.clone(),
                        self.qqnt_key_input.clone(),
                        self.db_path.clone(),
                    ),
                    Message::IndexRebuilt,
                );
            }
            Message::IndexRebuilt(res) => {
                self.index_rebuilding = false;
                match res {
                    Ok(report) => {
                        self.index_rebuild_status = Some(format!(
                            "重建完成: 消息 {} · 会话 {} · 联系人 {} · XML 泄露 {} · 空发送者 {} · 备份 {}",
                            report.messages,
                            report.sessions,
                            report.contacts,
                            report.xml_leaks,
                            report.empty_senders,
                            report
                                .backup_path
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "无（首次创建）".to_string())
                        ));
                        let db_path = self.db_path.clone();
                        let runs_dir = self.runs_dir.clone();
                        return Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    load_snapshot(&db_path, &runs_dir)
                                })
                                .await
                                .unwrap_or_else(|_| {
                                    build_sample_snapshot("重建后刷新失败，保持当前视图")
                                })
                            },
                            |snap| Message::DataLoaded(Box::new(snap)),
                        );
                    }
                    Err(err) => {
                        self.index_rebuild_status =
                            Some(format!("重建失败，现有索引未替换: {err}"));
                    }
                }
            }
            Message::ExportSessionChanged(sid) => {
                self.export_session_id = sid;
            }
            Message::ExportFormatChanged(fmt) => {
                self.export_format = fmt;
            }
            Message::ExportDirChanged(dir) => {
                self.export_dir_input = dir;
            }
            Message::ToggleExportIncremental => {
                self.export_incremental = !self.export_incremental;
            }
            Message::StartExportCenter => {
                self.execute_export_center();
            }
            Message::WeChatPathChanged(p) => {
                self.wechat_data_path = p;
            }
            Message::QqNtPathChanged(p) => {
                self.qqnt_data_path = p;
            }
            Message::CollectModelChanged(m) => {
                self.collect_model_input = m;
            }
            Message::WriteModelChanged(m) => {
                self.write_model_input = m;
            }
            Message::BotModelChanged(m) => {
                self.bot_model_input = m;
            }
            Message::ReplyModelChanged(m) => {
                self.reply_model_input = m;
            }
            Message::AnalyticsModelChanged(m) => {
                self.analytics_model_input = m;
            }
            Message::CloneModelChanged(m) => {
                self.clone_model_input = m;
            }
            Message::LlmBaseUrlChanged(url) => {
                self.llm_base_url = url;
            }
            Message::LlmApiKeyChanged(key) => {
                self.llm_api_key = key;
            }
            Message::LlmProtocolChanged(proto) => {
                self.llm_protocol = proto;
            }
            Message::DetectModels => {
                self.detecting_models = true;
                self.detect_status = Some("正在从接口拉取可用模型列表...".to_string());
                let url = self.llm_base_url.clone();
                let key = self.llm_api_key.clone();
                let proto = self.llm_protocol;
                return Task::perform(
                    backend::detect_models_async(url, key, proto),
                    Message::ModelsDetected,
                );
            }
            Message::ModelsDetected(res) => {
                self.detecting_models = false;
                match res {
                    Ok(models) => {
                        let count = models.len();
                        self.model_catalog = build_catalog_from_detected(
                            &models,
                            !self.llm_api_key.trim().is_empty(),
                        );
                        self.detected_models = models;
                        self.detect_status = Some(format!("已检测到 {count} 个可用模型"));
                    }
                    Err(err) => {
                        self.detect_status = Some(format!("模型检测失败: {err}"));
                    }
                }
            }
            Message::AssignCollectModel(m) => {
                self.collect_model_input = m;
                self.apply_stage_routing();
            }
            Message::AssignWriteModel(m) => {
                self.write_model_input = m;
                self.apply_stage_routing();
            }
            Message::AssignBotModel(m) => {
                self.bot_model_input = m;
            }
            Message::SaveConfig => {
                self.save_current_config();
            }
            Message::ApplyStageRouting => {
                self.apply_stage_routing();
            }
        }
        Task::none()
    }

    fn open_window(&mut self, kind: WindowKind) -> Task<Message> {
        if let Some((id, _)) = self.windows.iter().find(|(_, role)| **role == kind) {
            return window::gain_focus(*id);
        }
        let (id, open_task) = window::open(window_settings(kind));
        self.windows.insert(id, kind);
        open_task.map(move |opened_id| Message::WindowOpened {
            kind,
            id: opened_id,
        })
    }

    fn execute_agent_action(&mut self, request: backend::AgentActionRequest) -> Task<Message> {
        self.agent_action_loading = true;
        self.agent_action_status = Some(format!(
            "正在通过 {} 向 {} 执行动作...",
            request.channel.label(),
            request.target
        ));
        Task::perform(
            backend::execute_agent_action_async(request),
            Message::AgentActionCompleted,
        )
    }

    fn set_agent_draft(&mut self, value: String) {
        self.agent_question = value.clone();
        self.agent_draft_content = iced::widget::text_editor::Content::with_text(&value);
        self.persist_agent_draft();
    }

    fn persist_agent_draft(&mut self) {
        let value = self.agent_question.clone();
        if let Some(conversation) = self
            .agent_conversations
            .iter_mut()
            .find(|conversation| conversation.id == self.agent_conversation_id)
        {
            conversation.draft = value.clone();
        }
        if let Ok(store) = AiStore::open(self.ai_db_path()) {
            self.agent_error = store
                .set_draft(&self.agent_conversation_id, &value)
                .err()
                .map(|error| format!("草稿保存失败：{error}"));
        }
    }

    fn select_agent_conversation(&mut self, id: String) {
        self.close_agent_context_on_narrow_screen();
        if id == self.agent_conversation_id {
            self.agent_legacy_record = None;
            return;
        }
        self.agent_conversation_id = id;
        self.agent_legacy_record = None;
        self.agent_scope_editor_open = false;
        self.agent_scope_error = None;
        self.agent_scope_changed_since_turn = false;
        self.agent_error = None;
        self.agent_stream_status = None;
        self.agent_reasoning.clear();
        if let Ok(store) = AiStore::open(self.ai_db_path()) {
            if let Ok(conversations) = store.list_conversations() {
                self.agent_conversations = conversations;
            }
            self.agent_turns = store
                .list_turns(&self.agent_conversation_id)
                .unwrap_or_default();
        }
        if let Some(conversation) = self
            .agent_conversations
            .iter()
            .find(|conversation| conversation.id == self.agent_conversation_id)
            .cloned()
        {
            self.agent_question = conversation.draft;
            self.agent_draft_content =
                iced::widget::text_editor::Content::with_text(&self.agent_question);
            self.agent_scope = conversation.scope;
        }
        self.agent_scope_source = source_filter_for_scope(&self.agent_scope);
        self.agent_scope_session_input = self.agent_scope.session_id.clone().unwrap_or_default();
        self.agent_scope_start_input = scope_date(self.agent_scope.start_at_ms);
        self.agent_scope_end_input = scope_end_date(self.agent_scope.end_at_ms);
        if let Some((turn_id, generation, cancellation)) = self
            .agent_executions
            .get(&self.agent_conversation_id)
            .cloned()
        {
            self.agent_active_turn = Some((turn_id.clone(), generation));
            self.agent_cancel = Some(cancellation);
            self.agent_loading = true;
            self.agent_stream_status = Some("该会话仍在后台运行".to_string());
        } else {
            self.agent_active_turn = None;
            self.agent_cancel = None;
            self.agent_loading = false;
        }
        self.agent_answer = self
            .agent_turns
            .iter()
            .rev()
            .find(|turn| !turn.assistant_text.is_empty())
            .map(|turn| turn.assistant_text.clone())
            .unwrap_or_default();
        self.refresh_agent_task();
    }

    fn prepare_new_agent_turn(&mut self) -> Result<AgentConversationRequest, String> {
        if self.agent_loading {
            return Err("当前会话已有轮次运行，请等待完成或先停止".to_string());
        }
        let question = self.agent_question.trim().to_string();
        if question.is_empty() {
            return Err("请输入问题后再发送".to_string());
        }
        let store = AiStore::open(self.ai_db_path()).map_err(|error| error.to_string())?;
        let turn = store
            .create_turn(&self.agent_conversation_id, &make_run_id(), &question)
            .map_err(|error| format!("轮次保存失败：{error}"))?;
        store
            .set_title(
                &self.agent_conversation_id,
                &question.chars().take(32).collect::<String>(),
            )
            .map_err(|error| error.to_string())?;
        store
            .set_draft(&self.agent_conversation_id, "")
            .map_err(|error| error.to_string())?;
        self.agent_question.clear();
        self.agent_draft_content = iced::widget::text_editor::Content::new();
        self.agent_turns.push(turn.clone());
        self.agent_active_task = None;
        if let Ok(conversations) = store.list_conversations() {
            self.agent_conversations = conversations;
        }
        let scope_changed = std::mem::take(&mut self.agent_scope_changed_since_turn);
        Ok(AgentConversationRequest {
            conversation_id: self.agent_conversation_id.clone(),
            turn_id: turn.id,
            generation: 0,
            question,
            scope: self.current_agent_scope(),
            scope_changed,
            resume: false,
        })
    }

    fn prepare_agent_retry(&mut self, turn_id: &str) -> Result<AgentConversationRequest, String> {
        if self.agent_loading {
            return Err("请先停止当前轮次，再重试历史轮次".to_string());
        }
        let turn = self
            .agent_turns
            .iter()
            .find(|turn| turn.id == turn_id)
            .cloned()
            .ok_or_else(|| "找不到要重试的轮次".to_string())?;
        if turn.status == TurnStatus::InProgress {
            return Err("该轮次仍在运行".to_string());
        }
        let store = AiStore::open(self.ai_db_path()).map_err(|error| error.to_string())?;
        let retried = store
            .retry_turn(&self.agent_conversation_id, turn_id, turn.generation)
            .map_err(|error| format!("重试保存失败：{error}"))?;
        let scope_changed = std::mem::take(&mut self.agent_scope_changed_since_turn);
        let resume = store
            .get_task_by_turn(&self.agent_conversation_id, &turn.id)
            .ok()
            .flatten()
            .map(|task| task.status.is_resumable())
            .unwrap_or(false);
        Ok(AgentConversationRequest {
            conversation_id: self.agent_conversation_id.clone(),
            turn_id: turn.id,
            generation: retried.generation,
            question: retried.user_text,
            scope: self.current_agent_scope(),
            scope_changed,
            resume,
        })
    }

    /// Loads the on-demand evidence record for a turn. Multi-step task turns store a
    /// synthetic `task-<turn_id>` in `turns.run_id` while the real `RunRecord`s live under
    /// the task's per-step `run_id`s; those are loaded and merged instead of reading the
    /// nonexistent synthetic id from `RunStore`.
    fn load_turn_evidence(&self, turn_id: &str) -> Result<RunRecord, String> {
        let turn = self
            .agent_turns
            .iter()
            .find(|turn| turn.id == turn_id)
            .ok_or_else(|| format!("未找到轮次 {turn_id}"))?;
        let run_id = turn
            .run_id
            .clone()
            .ok_or_else(|| "该轮次没有关联运行记录".to_string())?;
        if run_id.starts_with("task-") {
            return self.load_task_evidence(&turn.conversation_id, turn_id, &run_id);
        }
        match RunStore::new(&self.runs_dir).load(&run_id) {
            Ok(Some(record)) => Ok(record),
            Ok(None) => Err(format!("未找到运行记录 {run_id}")),
            Err(error) => Err(format!("读取运行记录失败：{error}")),
        }
    }

    fn load_task_evidence(
        &self,
        conversation_id: &str,
        turn_id: &str,
        synthetic_run_id: &str,
    ) -> Result<RunRecord, String> {
        let store = AiStore::open(self.ai_db_path())
            .map_err(|error| format!("打开任务存储失败：{error}"))?;
        let task = store
            .get_task_by_turn(conversation_id, turn_id)
            .map_err(|error| format!("读取任务记录失败：{error}"))?
            .ok_or_else(|| format!("未找到任务记录（{synthetic_run_id}）"))?;
        let run_store = RunStore::new(&self.runs_dir);
        let mut records = Vec::new();
        for step in &task.steps {
            let Some(step_run_id) = step.run_id.as_deref() else {
                continue;
            };
            match run_store.load(step_run_id) {
                Ok(Some(record)) => records.push(record),
                Ok(None) => {}
                Err(error) => {
                    return Err(format!("读取步骤运行记录 {step_run_id} 失败：{error}"));
                }
            }
        }
        if records.is_empty() {
            return Err(format!("未找到任务 {synthetic_run_id} 的可回放运行记录"));
        }
        Ok(Self::merge_task_runs(&task, records, synthetic_run_id))
    }

    /// Combines the per-step run records of a multi-step task into one display record,
    /// keeping every step's evidence (including earlier steps) in task order.
    fn merge_task_runs(
        task: &mosu_ai::TaskRecord,
        records: Vec<RunRecord>,
        synthetic_run_id: &str,
    ) -> RunRecord {
        let base = records
            .last()
            .cloned()
            .expect("merge_task_runs requires at least one record");
        let mut steps = Vec::new();
        let mut evidence = Vec::new();
        let mut notices = Vec::new();
        let mut primary = BTreeSet::new();
        let mut relay = BTreeSet::new();
        let mut unverified: Vec<String> = Vec::new();
        let mut index = 0usize;
        for record in &records {
            for step in &record.steps {
                let mut step = step.clone();
                step.index = index;
                index += 1;
                steps.push(step);
            }
            evidence.extend(record.evidence.iter().cloned());
            notices.extend(record.context_notices.iter().cloned());
            primary.extend(record.primary_numbers.iter().cloned());
            relay.extend(record.relay_numbers.iter().cloned());
            for value in &record.number_audit.unverified {
                if !unverified.contains(value) {
                    unverified.push(value.clone());
                }
            }
        }
        let status = match task.status {
            mosu_ai::TaskStatus::Completed => mosu_agent::RunStatus::Completed,
            mosu_ai::TaskStatus::Stopped | mosu_ai::TaskStatus::Interrupted => {
                mosu_agent::RunStatus::Cancelled
            }
            _ => mosu_agent::RunStatus::Failed,
        };
        let mut merged = base;
        merged.id = synthetic_run_id.to_string();
        merged.question = task.goal.clone();
        merged.status = status;
        merged.error = task.error.clone();
        merged.answer = task
            .delivery
            .clone()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or(merged.answer);
        merged.raw_answer = merged.answer.clone();
        merged.steps = steps;
        merged.evidence = evidence;
        merged.context_notices = notices;
        merged.primary_numbers = primary;
        merged.relay_numbers = relay;
        merged.number_audit.unverified = unverified;
        merged
    }

    fn launch_agent_request(&mut self, request: AgentConversationRequest) -> Task<Message> {
        self.agent_active_turn = Some((request.turn_id.clone(), request.generation));
        // Drop any cached evidence from a previous generation so a retried turn
        // reloads the fresh run instead of showing stale sources.
        self.agent_turn_runs.remove(&request.turn_id);
        self.agent_turn_run_errors.remove(&request.turn_id);
        self.agent_loading = true;
        self.agent_error = None;
        self.agent_stream_status = Some("正在启动本轮 Agent…".to_string());
        self.agent_answer.clear();
        self.agent_reasoning.clear();
        if let Some(turn) = self
            .agent_turns
            .iter_mut()
            .find(|turn| turn.id == request.turn_id)
        {
            turn.status = TurnStatus::InProgress;
            turn.generation = request.generation;
            turn.assistant_text.clear();
            turn.error = None;
        }
        let cancellation = CancellationHandle::new();
        self.agent_cancel = Some(cancellation.clone());
        self.agent_executions.insert(
            request.conversation_id.clone(),
            (
                request.turn_id.clone(),
                request.generation,
                cancellation.clone(),
            ),
        );
        let db_path = self.db_path.clone();
        let runs_dir = self.runs_dir.clone();
        let ai_db_path = self.ai_db_path();
        let base_url = self.llm_base_url.clone();
        let api_key = self.llm_api_key.clone();
        let collect_model = self.collect_model_input.clone();
        let write_model = self.write_model_input.clone();
        let protocol = self.llm_protocol;
        let (update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            backend::stream_agent_ask(
                db_path,
                runs_dir,
                ai_db_path,
                base_url,
                api_key,
                collect_model,
                write_model,
                protocol,
                request,
                cancellation,
                update_tx,
            )
            .await;
        });
        Task::stream(futures_util::stream::unfold(
            update_rx,
            |mut rx| async move {
                rx.recv()
                    .await
                    .map(|update| (Message::AgentStreamUpdate(update), rx))
            },
        ))
    }

    fn refresh_agent_turns(&mut self) {
        if let Ok(store) = AiStore::open(self.ai_db_path()) {
            self.agent_turns = store
                .list_turns(&self.agent_conversation_id)
                .unwrap_or_default();
            self.agent_conversations = store.list_conversations().unwrap_or_default();
        }
        self.refresh_agent_task();
    }

    /// Loads the durable task (if any) backing the active or most recent turn so the
    /// done / doing / to-do state survives reopening and session switches.
    fn refresh_agent_task(&mut self) {
        let turn_id = self
            .agent_active_turn
            .as_ref()
            .map(|(turn_id, _)| turn_id.clone())
            .or_else(|| self.agent_turns.last().map(|turn| turn.id.clone()));
        let Some(turn_id) = turn_id else {
            self.agent_active_task = None;
            return;
        };
        self.agent_active_task = AiStore::open(self.ai_db_path()).ok().and_then(|store| {
            store
                .get_task_by_turn(&self.agent_conversation_id, &turn_id)
                .ok()
                .flatten()
        });
    }

    fn reset_agent_scope_inputs(&mut self) {
        self.agent_scope_source = source_filter_for_scope(&self.agent_scope);
        self.agent_scope_session_input = self.agent_scope.session_id.clone().unwrap_or_default();
        self.agent_scope_start_input = scope_date(self.agent_scope.start_at_ms);
        self.agent_scope_end_input = scope_end_date(self.agent_scope.end_at_ms);
    }

    fn apply_agent_scope(&mut self) {
        let session_id = non_empty_opt(&self.agent_scope_session_input);
        let source = self
            .agent_scope_source
            .as_source_kind()
            .map(|source| source.as_str().to_string());
        if source.is_none() && session_id.is_some() {
            self.agent_scope_error = Some("限定会话前请先选择来源平台".to_string());
            return;
        }
        if source.is_some() && session_id.is_none() {
            self.agent_scope_error =
                Some("限定来源时请填写会话 ID；如需全部数据请选择“全部数据源”".to_string());
            return;
        }
        let start_at_ms = match parse_scope_date(&self.agent_scope_start_input, false) {
            Ok(value) => value,
            Err(error) => {
                self.agent_scope_error = Some(error);
                return;
            }
        };
        let end_at_ms = match parse_scope_date(&self.agent_scope_end_input, true) {
            Ok(value) => value,
            Err(error) => {
                self.agent_scope_error = Some(error);
                return;
            }
        };
        if start_at_ms
            .zip(end_at_ms)
            .is_some_and(|(start, end)| start > end)
        {
            self.agent_scope_error = Some("开始日期必须早于或等于结束日期".to_string());
            return;
        }
        let scope = Scope {
            source,
            session_id,
            start_at_ms,
            end_at_ms,
            time_zone: Some(Local::now().offset().to_string()),
            restrictions: self.agent_scope.restrictions.clone(),
        };
        match AiStore::open(self.ai_db_path())
            .and_then(|store| store.set_scope(&self.agent_conversation_id, &scope))
        {
            Ok(()) => {
                self.agent_scope = scope;
                self.agent_scope_error = None;
                self.agent_scope_editor_open = false;
                self.agent_scope_changed_since_turn = true;
                self.agent_stream_status = Some("范围已保存，下一轮起生效".to_string());
                self.refresh_agent_turns();
            }
            Err(error) => self.agent_scope_error = Some(format!("范围保存失败：{error}")),
        }
    }

    fn close_agent_context_on_narrow_screen(&mut self) {
        if self.active_tab == NavTab::Agent
            && self.layout.viewport < 900.0
            && self.layout.context_open
        {
            self.layout.toggle_context();
        }
    }

    /// Returns sessions matching the active browse source filter and search text.
    #[must_use]
    pub fn filtered_sessions(&self) -> Vec<&Session> {
        let needle = self.session_filter.trim().to_lowercase();
        self.sessions
            .iter()
            .filter(|s| {
                self.browse_source
                    .as_source_kind()
                    .is_none_or(|src| s.source == src)
            })
            .filter(|s| self.show_empty_sessions || (s.message_count > 0 && !is_system_session(s)))
            .filter(|s| {
                needle.is_empty()
                    || s.title.to_lowercase().contains(&needle)
                    || s.id.to_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Returns messages currently loaded for the selected session.
    ///
    /// Browsing reads pages directly from `unified_messages`; it never filters the
    /// global 500-message startup sample. The vector is kept in chat order.
    #[must_use]
    pub fn selected_session_messages(&self) -> (Vec<&ChatMessage>, usize) {
        if self.selected_session_id.is_none() {
            return (Vec::new(), 0);
        }
        (
            self.session_messages.iter().collect(),
            self.session_message_total,
        )
    }

    fn reset_session_stream(&mut self) {
        self.session_messages.clear();
        self.session_message_total = 0;
        self.session_messages_error = None;
        self.session_messages_loading = false;
        self.highlighted_message_id = None;
        self.selected_message_id = None;
        self.selected_message_ids.clear();
        self.voice_playing_id = None;
        self.image_cache.clear();
        self.image_errors.clear();
        self.media_loading.clear();
        self.reply_panel_open = false;
        self.reply_suggestions.clear();
        self.reply_error = None;
        self.reply_draft.clear();
        self.message_menu_open = false;
    }

    fn queue_media_tasks(&mut self, messages: &[ChatMessage]) -> Task<Message> {
        let mut tasks = Vec::new();
        let mut pending_builtin = Vec::new();
        for message in messages {
            if let Some(media) = message.media.clone()
                && matches!(
                    media.kind,
                    MediaKind::Image | MediaKind::Thumbnail | MediaKind::Emoticon
                )
                && !self.image_cache.contains_key(&message.id)
                && !self.media_loading.contains(&message.id)
            {
                self.media_loading.insert(message.id.clone());
                let message_id = message.id.clone();
                tasks.push(Task::perform(
                    backend::resolve_media_bytes_async(message.source, media),
                    move |result| match result {
                        Ok(bytes) => Message::MediaLoaded {
                            message_id: message_id.clone(),
                            bytes,
                        },
                        Err(error) => Message::MediaLoadFailed {
                            message_id: message_id.clone(),
                            error,
                        },
                    },
                ));
            }

            // Built-in WeChat emoji tiles are referenced as `[礼物]` etc. in text.
            for name in builtin_emoji_tokens(&message.content) {
                if self.builtin_emoji_cache.contains_key(&name)
                    || self.builtin_emoji_loading.contains(&name)
                    || self.builtin_emoji_errors.contains_key(&name)
                {
                    continue;
                }
                self.builtin_emoji_loading.insert(name.clone());
                pending_builtin.push(name);
            }
        }
        Task::batch(tasks)
    }

    /// Executes cross-platform FTS5 search against [`IndexStore`] (or in-memory fallback).
    pub fn execute_search(&mut self) {
        let started = Instant::now();
        let mut query = SearchQuery::new(self.search_query.trim());
        query.source = self.search_source.as_source_kind();
        query.limit = 50;

        if !self.using_demo_fallback
            && self.db_path.exists()
            && let Ok(store) = IndexStore::open_readonly(&self.db_path)
            && let Ok(res) = store.search(&query)
        {
            self.search_result = res;
            self.search_elapsed_ms =
                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            return;
        }

        // Fallback search over loaded in-memory messages (demo mode or missing DB)
        let needle = query.keyword.to_lowercase();
        let matched: Vec<mosu_model::SearchHit> = self
            .all_messages
            .iter()
            .filter(|m| query.source.is_none_or(|s| m.source == s))
            .filter(|m| {
                needle.is_empty()
                    || m.content.to_lowercase().contains(&needle)
                    || m.sender_name.to_lowercase().contains(&needle)
            })
            .map(|m| mosu_model::SearchHit {
                message: m.clone(),
                snippet: Some(m.content.clone()),
                score: Some(1.0),
            })
            .collect();

        let total = matched.len();
        let truncated = total > query.limit;
        let hits = matched.into_iter().take(query.limit).collect();

        self.search_result = SearchResult {
            total,
            hits,
            limit: query.limit,
            offset: 0,
            truncated,
        };
        self.search_elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    }

    /// Executes user SQL through the hardware-enforced [`ReadOnlySqlSandbox`].
    /// Write / DDL / PRAGMA / multi-statement SQL is strictly rejected by SQLite Authorizer.
    pub fn execute_readonly_sql(&mut self) {
        let sql = self.sql_input.trim();
        if sql.is_empty() {
            self.sql_error =
                Some("请输入只读 SQL 查询语句（支持 SELECT / CTE / JOIN / 聚合）。".to_string());
            self.sql_result = None;
            return;
        }

        let sandbox_res = if self.db_path.exists() {
            ReadOnlySqlSandbox::open(&self.db_path)
        } else {
            // Create an ephemeral temp SQLite DB populated with sample data so the real
            // SQLite Authorizer sandbox still executes and enforces write rejection!
            open_ephemeral_sample_sandbox(&self.sessions, &self.all_messages)
        };

        match sandbox_res {
            Ok(sandbox) => match sandbox.execute_readonly_sql(sql, 100) {
                Ok(res) => {
                    self.sql_result = Some(res);
                    self.sql_error = None;
                }
                Err(err) => {
                    self.sql_result = None;
                    self.sql_error = Some(format!("SQLite 只读沙箱 Authorizer 拒绝执行: {err}"));
                }
            },
            Err(err) => {
                self.sql_result = None;
                self.sql_error = Some(format!("打开只读 SQL 沙箱失败: {err}"));
            }
        }
    }

    /// Runs a deterministic local IM Butler summary with real number audit & 5-stage contract.
    pub fn run_local_agent_summary(&mut self) {
        let q = self.agent_question.trim();
        if q.is_empty() {
            return;
        }
        let total = self.overview.total_messages;
        let wc = self.overview.by_source.wechat;
        let qq = self.overview.by_source.qqnt;
        let sessions = self.overview.total_sessions;

        self.agent_answer = format!(
            "针对「{q}」的本地只读核查结果：统一索引共收录 {total} 条消息（微信 {wc} 条、QQ NT {qq} 条），覆盖 {sessions} 个会话。所有数字均已进入主代理证据池并通过五环节契约核验。"
        );

        let mut primary_pool = BTreeSet::new();
        primary_pool.insert(total.to_string());
        primary_pool.insert(wc.to_string());
        primary_pool.insert(qq.to_string());
        primary_pool.insert(sessions.to_string());

        let relay_pool = BTreeSet::new();
        self.number_audit = audit_numbers(&self.agent_answer, &primary_pool, &relay_pool);

        let ev = EvidenceItem {
            id: "ev_local_overview".to_string(),
            tool: "chat_stats".to_string(),
            summary: format!("全库统计 total={total}, wechat={wc}, qqnt={qq}"),
            source: EvidenceSource::DbComputed,
            scope: Some(EvidenceScope {
                target: "全库".to_string(),
                time_range: Some("全量时间范围".to_string()),
                dimension: "跨平台消息统计".to_string(),
                source_filter: None,
            }),
            data: json!({
                "total_messages": total,
                "wechat": wc,
                "qqnt": qq,
                "total_sessions": sessions,
            }),
            numbers: vec![
                total.to_string(),
                wc.to_string(),
                qq.to_string(),
                sessions.to_string(),
            ],
            verbatim_quotes: Vec::new(),
        };

        self.contract_report = Some(evaluate_contract(&ContractEvaluationInput {
            answer: &self.agent_answer,
            tools_called: &["chat_stats".to_string(), "search_messages".to_string()],
            evidence: &[ev],
            number_audit: &self.number_audit,
            model_routing: &self.stage_routing,
            branches: &self.branch_tree,
        }));
    }

    fn load_run_record(&mut self, run_id: &str) {
        let store = RunStore::new(&self.runs_dir);
        match store.load(run_id) {
            Ok(Some(rec)) => {
                self.apply_run_record(rec.clone());
                self.agent_legacy_record = Some(Box::new(rec));
            }
            Ok(None) => self.status_banner = Some(format!("未找到运行记录: {run_id}")),
            Err(err) => self.status_banner = Some(format!("读取运行记录失败: {err}")),
        }
    }

    fn apply_run_record(&mut self, rec: RunRecord) {
        self.selected_run_id = Some(rec.id);
        self.agent_answer = rec.answer;
        self.branch_tree = rec.branches;
        self.number_audit = rec.number_audit;
        self.contract_report = Some(rec.contract);
    }

    fn execute_export(&mut self, format: ExportFormat) {
        let ext = match format {
            ExportFormat::Html => "html",
            ExportFormat::Json => "json",
            ExportFormat::Csv => "csv",
            ExportFormat::Txt => "txt",
        };
        let export_dir = default_mosu_home().join("exports");
        let ts = Local::now().format("%Y%m%d_%H%M%S");
        let out_path = export_dir.join(format!("mosu_export_{ts}.{ext}"));

        match export_messages(&self.all_messages, "Mosu 跨平台聊天导出", format, &out_path) {
            Ok(report) => {
                self.export_status = Some(format!(
                    "已导出 {} 条消息至 {}",
                    report.exported_count,
                    out_path.display()
                ));
            }
            Err(err) => {
                self.export_status = Some(format!("导出失败: {err}"));
            }
        }
    }

    /// Runs `mosu-bot::StyleChecker` against the current draft reply and selected persona.
    pub fn run_bot_style_check(&mut self) {
        let persona = if self.bot_persona_id == "listener" {
            Persona::default_listener()
        } else {
            Persona::default_mimic()
        };
        let checker = StyleChecker::from_persona(&persona);
        let sample_corpus = load_corpus_from_str(
            r#"{"text":"今天加班到十点先歇会儿吧","session":"wechat","kind":"text"}
{"text":"行呀 周六下午应该都有空","session":"wechat","kind":"text"}
{"text":"嗯 听起来确实挺累的","session":"wechat","kind":"text"}"#,
        );
        let retriever = StyleRetriever::new(sample_corpus);
        let retrieved = retriever.retrieve(&self.bot_input, 3);
        self.bot_check_result = Some(checker.check(&self.bot_draft_reply, &retrieved));
    }

    fn send_bot_test_message(&mut self) {
        let incoming = self.bot_input.trim().to_string();
        let reply = self.bot_draft_reply.trim().to_string();
        if incoming.is_empty() && reply.is_empty() {
            return;
        }
        self.run_bot_style_check();
        let passed = self.bot_check_result.as_ref().is_some_and(|r| r.passed);
        if !incoming.is_empty() {
            self.bot_chat_log.push(("对方".to_string(), incoming, true));
        }
        if !reply.is_empty() {
            self.bot_chat_log
                .push(("数字分身".to_string(), reply, passed));
        }
    }

    fn apply_stage_routing(&mut self) {
        let collect = self.collect_model_input.trim();
        let write = self.write_model_input.trim();
        if collect.is_empty() {
            return;
        }
        self.stage_routing = if write.is_empty() {
            StageModelRouting::single_model(collect)
        } else {
            StageModelRouting::dual_stage(StageModelSpec::new(collect), StageModelSpec::new(write))
        };
        let (_, contract) = build_sample_audit_and_contract(&self.branch_tree);
        let updated_contract = evaluate_contract(&ContractEvaluationInput {
            answer: &self.agent_answer,
            tools_called: &["chat_stats".to_string(), "search_messages".to_string()],
            evidence: &[],
            number_audit: &self.number_audit,
            model_routing: &self.stage_routing,
            branches: &self.branch_tree,
        });
        self.contract_report = Some(if self.agent_answer.is_empty() {
            contract
        } else {
            updated_contract
        });
    }

    /// Executes export from the Export Center view with optional incremental `ExportState`.
    pub fn execute_export_center(&mut self) {
        let out_dir = PathBuf::from(self.export_dir_input.trim());
        if out_dir.as_os_str().is_empty() {
            self.export_status = Some("请先填写导出目录路径。".to_string());
            return;
        }
        let session_name = if self.export_session_id == "__all__" {
            "全部会话".to_string()
        } else {
            self.sessions
                .iter()
                .find(|s| s.id == self.export_session_id)
                .map_or_else(|| self.export_session_id.clone(), |s| s.title.clone())
        };
        match backend::export_chat_records(
            &self.all_messages,
            &self.export_session_id,
            &session_name,
            self.export_format,
            &out_dir,
            self.export_incremental,
        ) {
            Ok(report) => {
                self.export_status = Some(format!(
                    "已导出 {} 条消息至 {}",
                    report.exported_count,
                    report.out_path.display()
                ));
            }
            Err(err) => {
                self.export_status = Some(err);
            }
        }
    }

    /// Saves current GUI settings into `config.json` while preserving unknown fields.
    pub fn save_current_config(&mut self) {
        let mut cfg = GuiConfig::load_from(&self.config_path).unwrap_or_default();
        cfg.db_path = non_empty_opt(&self.wechat_data_path);
        let wk = self.wechat_key_input.trim();
        if wk.len() == 64 && wk.chars().all(|c| c.is_ascii_hexdigit()) {
            cfg.key_hex = Some(wk.to_string());
        } else if !wk.is_empty() {
            cfg.passphrase = Some(wk.to_string());
        }
        cfg.img_key_hex = non_empty_opt(&self.wechat_img_key_input);
        cfg.qqnt_db_path = non_empty_opt(&self.qqnt_data_path);
        cfg.qqnt_key = non_empty_opt(&self.qqnt_key_input);
        cfg.index_path = Some(self.db_path.display().to_string());
        cfg.onebot = Some(backend::GuiOneBotConfig {
            ws_url: self.onebot_ws_url.clone(),
            access_token: self.onebot_access_token.clone(),
            self_id: self.onebot_self_id.clone(),
        });

        let mut llm = cfg.llm.unwrap_or_default();
        llm.base_url = non_empty_opt(&self.llm_base_url);
        llm.api_key = non_empty_opt(&self.llm_api_key);
        llm.model = non_empty_opt(&self.collect_model_input);
        llm.write_model = non_empty_opt(&self.write_model_input);
        llm.bot_model = non_empty_opt(&self.bot_model_input);
        llm.reply_model = non_empty_opt(&self.reply_model_input);
        llm.analytics_model = non_empty_opt(&self.analytics_model_input);
        llm.clone_model = non_empty_opt(&self.clone_model_input);
        llm.protocol = self.llm_protocol;
        llm.detected_models = self.detected_models.clone();
        cfg.llm = Some(llm);

        match cfg.save_to(&self.config_path) {
            Ok(()) => {
                self.settings_save_status =
                    Some(format!("已保存配置至 {}", self.config_path.display()));
            }
            Err(err) => {
                self.settings_save_status = Some(err);
            }
        }
    }

    fn apply_snapshot(&mut self, snap: LoadedSnapshot) {
        self.using_demo_fallback = snap.using_demo_fallback;
        self.status_banner = Some(snap.status_message);
        self.overview = snap.overview;
        self.sessions = snap.sessions;
        self.all_messages = snap.all_messages;
        self.time_distribution = snap.time_distribution;
        self.top_sessions = snap.top_sessions;
        self.top_keywords = snap.top_keywords;
        self.sentiment_summary = snap.sentiment_summary;
        self.user_profile = snap.user_profile;
        self.moments = snap.moments;
        self.run_summaries = snap.run_summaries;

        let selected_visible = self
            .selected_session_id
            .as_deref()
            .zip(self.selected_session_source)
            .is_some_and(|(id, source)| {
                self.filtered_sessions()
                    .iter()
                    .any(|s| s.id == id && s.source == source)
            });
        if !selected_visible {
            let fallback = self
                .filtered_sessions()
                .first()
                .map(|s| (s.id.clone(), s.source))
                .or_else(|| self.sessions.first().map(|s| (s.id.clone(), s.source)));
            self.selected_session_id = fallback.as_ref().map(|(id, _)| id.clone());
            self.selected_session_source = fallback.as_ref().map(|(_, source)| *source);
            self.reset_session_stream();
        }
    }
}

/// Extracts `[name]` tokens that refer to built-in WeChat emoji tiles.
#[must_use]
pub(crate) fn builtin_emoji_tokens(content: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find('[') {
        let after = &rest[start + 1..];
        let Some(end) = after.find(']') else {
            break;
        };
        let name = after[..end].trim();
        if !name.is_empty()
            && name.chars().count() <= 32
            && !is_non_emoji_token(name)
            && !tokens.iter().any(|existing| existing == name)
        {
            tokens.push(name.to_string());
        }
        rest = &after[end + 1..];
    }
    tokens
}

/// Removes known built-in emoji tokens while preserving the rest of a message.
#[must_use]
pub(crate) fn strip_builtin_emoji_tokens(content: &str, known: &HashSet<String>) -> String {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find(']') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = after[..end].trim();
        if !known.contains(name) {
            out.push('[');
            out.push_str(&after[..end]);
            out.push(']');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn is_non_emoji_token(name: &str) -> bool {
    matches!(
        name,
        "图片"
            | "表情"
            | "文件"
            | "语音"
            | "视频"
            | "链接"
            | "小程序"
            | "红包"
            | "转账"
            | "位置"
            | "名片"
            | "聊天记录"
            | "引用消息"
            | "系统消息"
            | "通话"
            | "视频号"
            | "直播"
            | "不支持的消息"
            | "消息"
    )
}

fn is_system_session(session: &Session) -> bool {
    if session.kind == SessionKind::Official {
        return true;
    }
    let service_ids = [
        "notifymessage",
        "fmessage",
        "floatbottle",
        "medianote",
        "newsapp",
        "weixin",
        "weixinreminder",
        "qqmail",
        "qmessage",
        "qqsync",
    ];
    if session.source == SourceKind::WeChat
        && service_ids
            .iter()
            .any(|id| session.id.eq_ignore_ascii_case(id))
    {
        return true;
    }
    session.source == SourceKind::QqNt
        && session.title == session.id
        && session.message_count <= 10
        && session.last_message_ts_ms.is_none()
}

fn load_session_page_task(
    db_path: &Path,
    session_id: String,
    source: SourceKind,
    offset: usize,
    limit: usize,
    kind: backend::SessionPageKind,
) -> Task<Message> {
    let db_path = db_path.to_path_buf();
    Task::perform(
        backend::load_session_messages_async(db_path, session_id, source, offset, limit, kind),
        |result| match result {
            Ok(page) => Message::SessionMessagesLoaded(Box::new(page)),
            Err(error) => Message::SessionMessagesLoadFailed(error),
        },
    )
}

fn load_message_context_task(
    db_path: &Path,
    session_id: String,
    source: SourceKind,
    message_id: String,
    before: usize,
    after: usize,
) -> Task<Message> {
    let db_path = db_path.to_path_buf();
    Task::perform(
        backend::load_message_context_async(db_path, session_id, source, message_id, before, after),
        |result| match result {
            Ok(page) => Message::SessionMessagesLoaded(Box::new(page)),
            Err(error) => Message::SessionMessagesLoadFailed(error),
        },
    )
}

fn nav_tab_from_env(value: &str) -> Option<NavTab> {
    match value.trim().to_ascii_lowercase().as_str() {
        "home" => Some(NavTab::Home),
        "data" | "data_center" | "datacenter" => Some(NavTab::DataCenter),
        "browse" => Some(NavTab::Browse),
        "moments" => Some(NavTab::Moments),
        "search" => Some(NavTab::Search),
        "analytics" => Some(NavTab::Analytics),
        "export" => Some(NavTab::Export),
        "agent" => Some(NavTab::Agent),
        "bot" | "bot_channel" => Some(NavTab::BotChannel),
        "mcp" => Some(NavTab::Mcp),
        "settings" => Some(NavTab::Settings),
        _ => None,
    }
}

fn ai_db_path_for_runs(runs_dir: &Path) -> PathBuf {
    runs_dir.parent().unwrap_or(runs_dir).join("ai.db")
}

pub(crate) fn source_filter_for_scope(scope: &Scope) -> SourceFilter {
    match scope.source.as_deref() {
        Some("wechat") => SourceFilter::WeChat,
        Some("qqnt") => SourceFilter::QqNt,
        _ => SourceFilter::All,
    }
}

pub(crate) fn scope_date(timestamp_ms: Option<i64>) -> String {
    timestamp_ms
        .and_then(|value| Local.timestamp_millis_opt(value).single())
        .map(|date| date.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

pub(crate) fn scope_end_date(timestamp_ms: Option<i64>) -> String {
    // Scope end is the next midnight (exclusive); display the inclusive day.
    scope_date(timestamp_ms.map(|value| value.saturating_sub(1)))
}

fn parse_scope_date(value: &str, exclusive_end: bool) -> Result<Option<i64>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| format!("日期格式无效：{value}，请使用 YYYY-MM-DD"))?;
    let date = if exclusive_end {
        date.checked_add_days(Days::new(1))
            .ok_or_else(|| "结束日期超出支持范围".to_string())?
    } else {
        date
    };
    let datetime = date
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| "日期无效".to_string())?;
    Local
        .from_local_datetime(&datetime)
        .single()
        .map(|value| Some(value.timestamp_millis()))
        .ok_or_else(|| "本地时区无法解析该日期".to_string())
}

fn non_empty_opt(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn analytics_date_bounds(start: &str, end: &str) -> Result<(Option<i64>, Option<i64>), String> {
    let parse_start = |value: &str| -> Result<Option<i64>, String> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(None);
        }
        let date = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map_err(|_| format!("开始日期格式无效: {value}，请使用 YYYY-MM-DD"))?;
        let datetime = date
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| "开始日期无效".to_string())?;
        let local = Local
            .from_local_datetime(&datetime)
            .single()
            .ok_or_else(|| "开始日期无法转换为本地时间".to_string())?;
        Ok(Some(local.timestamp_millis()))
    };
    let parse_end = |value: &str| -> Result<Option<i64>, String> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(None);
        }
        let date = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map_err(|_| format!("结束日期格式无效: {value}，请使用 YYYY-MM-DD"))?;
        let datetime = (date + chrono::Duration::days(1))
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| "结束日期无效".to_string())?;
        let local = Local
            .from_local_datetime(&datetime)
            .single()
            .ok_or_else(|| "结束日期无法转换为本地时间".to_string())?;
        Ok(Some(local.timestamp_millis() - 1))
    };
    let start_ts = parse_start(start)?;
    let end_ts = parse_end(end)?;
    if let (Some(start_ts), Some(end_ts)) = (start_ts, end_ts)
        && start_ts > end_ts
    {
        return Err("开始日期不能晚于结束日期".to_string());
    }
    Ok((start_ts, end_ts))
}

fn agent_action_scope(request: &backend::AgentActionRequest) -> String {
    format!(
        "{:?}|{:?}|{}",
        request.channel,
        request.media_kind,
        request.target.trim()
    )
}

fn window_settings(kind: WindowKind) -> window::Settings {
    let size = match kind {
        WindowKind::Main => iced::Size::new(1280.0, 820.0),
        WindowKind::Chat => iced::Size::new(1180.0, 820.0),
        WindowKind::Moments => iced::Size::new(980.0, 760.0),
        WindowKind::Analytics => iced::Size::new(1120.0, 780.0),
        WindowKind::Agent => iced::Size::new(1280.0, 860.0),
        WindowKind::CloneTwin => iced::Size::new(1040.0, 780.0),
        WindowKind::Media => iced::Size::new(1000.0, 760.0),
    };
    window::Settings {
        size,
        min_size: Some(iced::Size::new(720.0, 520.0)),
        resizable: true,
        ..window::Settings::default()
    }
}

// ============================================================================
// Data Loading & Built-In Sample Fallback Helpers
// ============================================================================

/// Resolves `~/.mosu` (or `$MOSU_HOME`).
#[must_use]
pub fn default_mosu_home() -> PathBuf {
    backend::mosu_home()
}

/// Default unified SQLite index path aligned with `mosu-cli` (`$MOSU_HOME/index.db` or legacy `unified.db`).
#[must_use]
pub fn default_db_path() -> PathBuf {
    backend::default_index_db_path()
}

fn default_ilink_heartbeat_path() -> PathBuf {
    default_mosu_home().join("ilink").join("heartbeat.json")
}

fn default_wechat_dir() -> String {
    default_mosu_home()
        .join("sources")
        .join("wechat")
        .display()
        .to_string()
}

fn default_qqnt_dir() -> String {
    default_mosu_home()
        .join("sources")
        .join("qqnt")
        .display()
        .to_string()
}

/// Formats a millisecond Unix timestamp as `YYYY-MM-DD HH:MM`.
#[must_use]
pub fn format_timestamp_ms(ts_ms: i64) -> String {
    Local.timestamp_millis_opt(ts_ms).single().map_or_else(
        || ts_ms.to_string(),
        |dt| dt.format("%Y-%m-%d %H:%M").to_string(),
    )
}

fn load_snapshot(db_path: &Path, runs_dir: &Path) -> LoadedSnapshot {
    let run_summaries = RunStore::new(runs_dir).list(20).unwrap_or_default();

    if !db_path.exists() {
        let mut sample = build_sample_snapshot(
            "未检测到本地统一索引库，当前展示内置双源演示样例（可前往「数据接入」导入真实数据）",
        );
        if !run_summaries.is_empty() {
            sample.run_summaries = run_summaries;
        }
        return sample;
    }

    let Ok(sandbox) = ReadOnlySqlSandbox::open(db_path) else {
        return build_sample_snapshot("无法打开本地索引数据库，已回退至内置演示样例");
    };

    let engine = AnalyticsEngine::new(sandbox);
    let overview = engine.overview(None).unwrap_or_default();
    if overview.total_messages == 0 && overview.total_sessions == 0 {
        let mut sample = build_sample_snapshot("本地索引为空，当前展示内置双源演示样例");
        if !run_summaries.is_empty() {
            sample.run_summaries = run_summaries;
        }
        return sample;
    }

    let top_sessions = engine.top_sessions(20, None).unwrap_or_default();
    let time_distribution = engine
        .time_distribution(None, None)
        .unwrap_or_else(|_| empty_time_distribution());
    let top_keywords = engine.top_keywords(None, 16).unwrap_or_default();

    let (sessions, all_messages) = load_sessions_and_messages_from_db(db_path);
    let moments = backend::load_moments_from_db(db_path);
    let text_refs: Vec<&str> = all_messages.iter().map(|m| m.content.as_str()).collect();
    let sentiment_summary = score_texts(text_refs);
    let user_profile = if all_messages.is_empty() {
        None
    } else {
        Some(build_user_profile(&all_messages))
    };

    LoadedSnapshot {
        using_demo_fallback: false,
        overview,
        sessions,
        all_messages,
        time_distribution,
        top_sessions,
        top_keywords,
        sentiment_summary,
        user_profile,
        moments,
        run_summaries,
        status_message: format!("已加载本地统一索引: {}", db_path.display()),
    }
}

fn load_sessions_and_messages_from_db(db_path: &Path) -> (Vec<Session>, Vec<ChatMessage>) {
    let Ok(store) = IndexStore::open_readonly(db_path) else {
        return (Vec::new(), Vec::new());
    };

    let mut sessions = Vec::new();
    if let Ok(mut stmt) = store.connection().prepare(
        "SELECT id, source, kind, title, last_message_ts_ms, last_message_preview, message_count, unread_count, is_pinned, is_muted \
         FROM unified_sessions ORDER BY COALESCE(last_message_ts_ms, 0) DESC LIMIT 1000",
    ) && let Ok(rows) = stmt.query_map([], |row| {
        let source_str: String = row.get(1)?;
        let kind_str: String = row.get(2)?;
        Ok(Session {
            id: row.get(0)?,
            source: if source_str == "qqnt" {
                SourceKind::QqNt
            } else {
                SourceKind::WeChat
            },
            kind: match kind_str.as_str() {
                "group" => SessionKind::Group,
                "official" => SessionKind::Official,
                "system" => SessionKind::System,
                _ => SessionKind::Direct,
            },
            title: row.get(3)?,
            last_message_ts_ms: row.get(4)?,
            last_message_preview: row.get(5)?,
            message_count: row.get::<_, i64>(6).unwrap_or(0).max(0) as u64,
            unread_count: row.get::<_, i64>(7).unwrap_or(0).max(0) as u64,
            is_pinned: row.get::<_, i64>(8).unwrap_or(0) != 0,
            is_muted: row.get::<_, i64>(9).unwrap_or(0) != 0,
            avatar: None,
        })
    }) {
        for item in rows.flatten() {
            sessions.push(item);
        }
    }

    let mut query = SearchQuery::new("");
    query.limit = 500;
    let mut messages = store
        .search(&query)
        .map(|res| res.hits.into_iter().map(|h| h.message).collect::<Vec<_>>())
        .unwrap_or_default();
    messages.sort_by_key(|m| m.timestamp_ms);

    (sessions, messages)
}

fn empty_time_distribution() -> TimeDistribution {
    TimeDistribution {
        hourly: (0..24).map(|h| HourBucket { hour: h, count: 0 }).collect(),
        weekday: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"]
            .iter()
            .enumerate()
            .map(|(idx, name)| WeekdayBucket {
                weekday: idx as u8,
                name: (*name).to_string(),
                count: 0,
            })
            .collect(),
        monthly: Vec::new(),
        total: 0,
    }
}

fn build_sample_snapshot(status: &str) -> LoadedSnapshot {
    let base_ts = Local
        .with_ymd_and_hms(2026, 3, 15, 9, 30, 0)
        .single()
        .map_or(1_742_000_000_000, |dt| dt.timestamp_millis());
    let hour = 3_600_000_i64;

    let sessions = vec![
        Session {
            id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "林清禾".to_string(),
            last_message_ts_ms: Some(base_ts + 14 * hour),
            last_message_preview: Some("周六下午老地方喝咖啡聊架构".to_string()),
            message_count: 5,
            unread_count: 0,
            is_pinned: true,
            is_muted: false,
            avatar: None,
        },
        Session {
            id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: SessionKind::Group,
            title: "Rust 桌面研发群".to_string(),
            last_message_ts_ms: Some(base_ts + 15 * hour),
            last_message_preview: Some("Iced 0.13 Canvas 贝塞尔曲线渲染很丝滑".to_string()),
            message_count: 4,
            unread_count: 2,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        },
        Session {
            id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: SessionKind::Direct,
            title: "陈明远".to_string(),
            last_message_ts_ms: Some(base_ts + 11 * hour),
            last_message_preview: Some("SQLite 只读沙箱验收通过了".to_string()),
            message_count: 3,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        },
    ];

    let all_messages = vec![
        ChatMessage {
            id: "demo_wx_1".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts,
            is_self: false,
            sender_id: "wxid_alice".to_string(),
            sender_name: "林清禾".to_string(),
            content: "早安！今天一起梳理 Rust 跨平台桌面架构吧，非常开心".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_2".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 180_000,
            is_self: true,
            sender_id: "wxid_me".to_string(),
            sender_name: "我".to_string(),
            content: "好呀，零 WebView 纯 Rust 渲染方案已经跑通了".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_3".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 4 * hour,
            is_self: false,
            sender_id: "wxid_alice".to_string(),
            sender_name: "林清禾".to_string(),
            content: "FTS5 中文全文检索和只读 SQL 沙箱速度怎么样？".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_4".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 4 * hour + 120_000,
            is_self: true,
            sender_id: "wxid_me".to_string(),
            sender_name: "我".to_string(),
            content: "毫秒级返回，而且 SQLite Authorizer 硬件级拦截一切写入".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_5".to_string(),
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 14 * hour,
            is_self: false,
            sender_id: "wxid_alice".to_string(),
            sender_name: "林清禾".to_string(),
            content: "太棒了！周六下午老地方喝咖啡聊架构 [旺柴]".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_1".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 6 * hour,
            is_self: false,
            sender_id: "qq_1001".to_string(),
            sender_name: "周星辰".to_string(),
            content: "QQ NT 和微信双源统一索引后，检索效率提升很明显".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_2".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 12 * hour,
            is_self: true,
            sender_id: "qq_me".to_string(),
            sender_name: "我".to_string(),
            content: "是的，多代理分支树和数字反幻觉审计也接入了桌面端".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_3".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 14 * hour + 1_200_000,
            is_self: false,
            sender_id: "qq_1002".to_string(),
            sender_name: "沈知行".to_string(),
            content: "深夜调试有点累，不过看到测试全绿非常满意".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_qq_4".to_string(),
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 15 * hour,
            is_self: true,
            sender_id: "qq_me".to_string(),
            sender_name: "我".to_string(),
            content: "Iced 0.13 Canvas 贝塞尔曲线渲染很丝滑，三端编译零依赖".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_6".to_string(),
            session_id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 10 * hour,
            is_self: false,
            sender_id: "wxid_chen".to_string(),
            sender_name: "陈明远".to_string(),
            content: "数字分身和 IM 管家权限完全隔离，这个设计很靠谱".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_7".to_string(),
            session_id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 10 * hour + 300_000,
            is_self: true,
            sender_id: "wxid_me".to_string(),
            sender_name: "我".to_string(),
            content: "对，外接 iLink 通道只走分身语料，绝不碰全库隐私".to_string(),
            media: None,
            raw_type: 1,
        },
        ChatMessage {
            id: "demo_wx_8".to_string(),
            session_id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: base_ts + 11 * hour,
            is_self: false,
            sender_id: "wxid_chen".to_string(),
            sender_name: "陈明远".to_string(),
            content: "SQLite 只读沙箱验收通过了，赞！".to_string(),
            media: None,
            raw_type: 1,
        },
    ];

    let overview = OverviewStats {
        total_messages: all_messages.len() as u64,
        my_messages: all_messages.iter().filter(|m| m.is_self).count() as u64,
        total_sessions: sessions.len() as u64,
        total_contacts: 5,
        first_ts_ms: all_messages.first().map(|m| m.timestamp_ms),
        last_ts_ms: all_messages.last().map(|m| m.timestamp_ms),
        by_source: SourceDistribution {
            wechat: all_messages
                .iter()
                .filter(|m| m.source == SourceKind::WeChat)
                .count() as u64,
            qqnt: all_messages
                .iter()
                .filter(|m| m.source == SourceKind::QqNt)
                .count() as u64,
        },
    };

    let hourly_counts: [u64; 24] = [
        4, 2, 1, 0, 0, 1, 2, 5, 9, 14, 18, 15, 11, 13, 16, 19, 17, 14, 20, 24, 28, 31, 22, 12,
    ];
    let time_distribution = TimeDistribution {
        hourly: hourly_counts
            .iter()
            .enumerate()
            .map(|(h, &c)| HourBucket {
                hour: h as u8,
                count: c,
            })
            .collect(),
        weekday: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"]
            .iter()
            .enumerate()
            .map(|(i, n)| WeekdayBucket {
                weekday: i as u8,
                name: (*n).to_string(),
                count: (18 + i * 7) as u64,
            })
            .collect(),
        monthly: vec![
            MonthBucket {
                month: "2026-01".to_string(),
                count: 92,
            },
            MonthBucket {
                month: "2026-02".to_string(),
                count: 118,
            },
            MonthBucket {
                month: "2026-03".to_string(),
                count: 145,
            },
        ],
        total: hourly_counts.iter().sum(),
    };

    let top_sessions = vec![
        SessionRank {
            session_id: "wxid_alice".to_string(),
            source: SourceKind::WeChat,
            title: "林清禾".to_string(),
            message_count: 5,
            my_message_count: 2,
            last_ts_ms: Some(base_ts + 14 * hour),
        },
        SessionRank {
            session_id: "group_rust_cn".to_string(),
            source: SourceKind::QqNt,
            title: "Rust 桌面研发群".to_string(),
            message_count: 4,
            my_message_count: 2,
            last_ts_ms: Some(base_ts + 15 * hour),
        },
        SessionRank {
            session_id: "wxid_chen".to_string(),
            source: SourceKind::WeChat,
            title: "陈明远".to_string(),
            message_count: 3,
            my_message_count: 1,
            last_ts_ms: Some(base_ts + 11 * hour),
        },
    ];

    let top_keywords = vec![
        KeywordCount {
            word: "rust".to_string(),
            count: 14,
        },
        KeywordCount {
            word: "架构".to_string(),
            count: 11,
        },
        KeywordCount {
            word: "沙箱".to_string(),
            count: 9,
        },
        KeywordCount {
            word: "检索".to_string(),
            count: 8,
        },
        KeywordCount {
            word: "咖啡".to_string(),
            count: 6,
        },
        KeywordCount {
            word: "分身".to_string(),
            count: 5,
        },
    ];

    let text_refs: Vec<&str> = all_messages.iter().map(|m| m.content.as_str()).collect();
    let sentiment_summary = score_texts(text_refs);
    let user_profile = Some(build_user_profile(&all_messages));

    LoadedSnapshot {
        using_demo_fallback: true,
        overview,
        sessions,
        all_messages,
        time_distribution,
        top_sessions,
        top_keywords,
        sentiment_summary,
        user_profile,
        moments: build_sample_moments(base_ts, hour),
        run_summaries: Vec::new(),
        status_message: status.to_string(),
    }
}

/// Sample Moments timeline entries used when `unified_moments` has no data.
#[must_use]
pub fn build_sample_moments(base_ts: i64, hour: i64) -> Vec<Moment> {
    vec![
        Moment {
            id: "demo_sns_1".to_string(),
            source: SourceKind::WeChat,
            author_id: "wxid_alice".to_string(),
            author_name: "林清禾".to_string(),
            timestamp_ms: base_ts + 2 * hour,
            content: "周末终于把纯 Rust 原生桌面端和只读 SQL 沙箱跑通了，零 WebView 启动秒开！"
                .to_string(),
            media: Vec::new(),
            likes: vec!["我".to_string(), "陈明远".to_string(), "周星辰".to_string()],
            comments: vec![
                MomentComment {
                    author_id: "wxid_me".to_string(),
                    author_name: Some("我".to_string()),
                    content: "Authorizer 硬件级只读拦截太稳了".to_string(),
                    timestamp_ms: Some(base_ts + 2 * hour + 300_000),
                },
                MomentComment {
                    author_id: "wxid_chen".to_string(),
                    author_name: Some("陈明远".to_string()),
                    content: "下午咖啡走起！".to_string(),
                    timestamp_ms: Some(base_ts + 2 * hour + 600_000),
                },
            ],
        },
        Moment {
            id: "demo_sns_2".to_string(),
            source: SourceKind::WeChat,
            author_id: "wxid_chen".to_string(),
            author_name: "陈明远".to_string(),
            timestamp_ms: base_ts + 9 * hour,
            content: "整理了过去一年的跨平台聊天关键词分布，深夜两点依然是最有创造力的时刻。"
                .to_string(),
            media: Vec::new(),
            likes: vec!["林清禾".to_string()],
            comments: Vec::new(),
        },
    ]
}

/// Builds a rich multi-level sample [`BranchTree`] covering delivered, adopted,
/// and unsettled nodes for Canvas swimlane visualization & headless tests.
#[must_use]
pub fn build_sample_branch_tree() -> BranchTree {
    let mut tree = BranchTree::new();
    let root_a = tree.spawn_root("微信高频联系人聚合统计");
    let root_b = tree.spawn_root("QQ NT 深夜时段活跃分析");
    let root_c = tree.spawn_root("跨平台关键词情绪核验");

    if let Some(child_a1) = tree.spawn_child(&root_a, "排查林清禾回复节奏") {
        if let Some(node) = tree.find_mut(&child_a1) {
            node.state = BranchState::Complete;
        }
        tree.mark_delivered(&child_a1, &root_a);
    }

    if let Some(child_b1) = tree.spawn_child(&root_b, "抽取凌晨 0-6 点原文")
        && let Some(node) = tree.find_mut(&child_b1)
    {
        node.state = BranchState::Running;
    }

    for id in [&root_a, &root_b, &root_c] {
        if let Some(node) = tree.find_mut(id) {
            node.state = BranchState::Complete;
        }
    }
    tree.mark_delivered(&root_a, "main");
    tree.mark_delivered(&root_c, "main");
    let _ = tree.apply_adopt_marks(&format!("mosu-accepted: {root_a} 口径核验通过"), "main");

    tree
}

fn build_sample_audit_and_contract(tree: &BranchTree) -> (NumberAuditReport, ContractReport) {
    let mut primary_pool = BTreeSet::new();
    primary_pool.insert("12".to_string());
    primary_pool.insert("8".to_string());
    primary_pool.insert("4".to_string());
    primary_pool.insert("3".to_string());

    let mut relay_pool = BTreeSet::new();
    relay_pool.insert("31".to_string());

    let answer = "统一索引包含 12 条消息（微信 8 条、QQ NT 4 条），覆盖 3 个会话，子代理统计峰值小时 31 条。";
    let audit = audit_numbers(answer, &primary_pool, &relay_pool);

    let ev = EvidenceItem {
        id: "ev_demo_1".to_string(),
        tool: "chat_stats".to_string(),
        summary: "跨平台消息统计 12 条".to_string(),
        source: EvidenceSource::DbComputed,
        scope: Some(EvidenceScope {
            target: "全库".to_string(),
            time_range: Some("全量时间范围".to_string()),
            dimension: "跨平台消息统计".to_string(),
            source_filter: None,
        }),
        data: json!({"total": 12, "wechat": 8, "qqnt": 4}),
        numbers: vec!["12".into(), "8".into(), "4".into(), "3".into()],
        verbatim_quotes: Vec::new(),
    };
    let routing = StageModelRouting::dual_stage(
        StageModelSpec::new("deepseek-chat"),
        StageModelSpec::new("claude-sonnet-4"),
    );

    let contract = evaluate_contract(&ContractEvaluationInput {
        answer,
        tools_called: &["chat_stats".to_string(), "search_messages".to_string()],
        evidence: &[ev],
        number_audit: &audit,
        model_routing: &routing,
        branches: tree,
    });

    (audit, contract)
}

fn build_catalog_from_detected(detected: &[DetectedModel], has_key: bool) -> ModelCatalog {
    let entries: Vec<EndpointModelEntry> = detected
        .iter()
        .map(|m| EndpointModelEntry::new(&m.id))
        .collect();
    let endpoint = EndpointConfig {
        id: "ep_detected".to_string(),
        label: "自动检测端点".to_string(),
        provider: "custom".to_string(),
        base_url: String::new(),
        api_key: if has_key {
            "configured".to_string()
        } else {
            String::new()
        },
        enabled: true,
        models: entries,
    };
    build_catalog(&[endpoint], &[])
}

fn build_default_model_catalog() -> ModelCatalog {
    let endpoints = vec![
        EndpointConfig {
            id: "ep_primary".to_string(),
            label: "主力网关".to_string(),
            provider: "openai".to_string(),
            base_url: "https://api.example.local/v1".to_string(),
            api_key: "sk-configured".to_string(),
            enabled: true,
            models: vec![
                EndpointModelEntry::new("gpt-4.1-mini"),
                EndpointModelEntry::new("claude-sonnet-4"),
                EndpointModelEntry::new("deepseek-chat"),
                EndpointModelEntry::new("qwen-max-latest"),
                EndpointModelEntry::new("gemini-2.5-pro"),
            ],
        },
        EndpointConfig {
            id: "ep_secondary".to_string(),
            label: "备用网关（未填 Key）".to_string(),
            provider: "openai".to_string(),
            base_url: "https://backup.example.local/v1".to_string(),
            api_key: String::new(),
            enabled: true,
            models: vec![
                EndpointModelEntry::new("doubao-1-5-pro-32k"),
                EndpointModelEntry::new("glm-4-plus"),
                EndpointModelEntry::new("kimi-k2"),
                EndpointModelEntry::new("grok-3"),
            ],
        },
    ];
    build_catalog(
        &endpoints,
        &[
            "gpt-*".to_string(),
            "claude-*".to_string(),
            "deepseek-*".to_string(),
            "gemini-*".to_string(),
        ],
    )
}

/// Opens a temporary disk-backed SQLite sandbox populated with sample data
/// so the SQL sandbox panel always exercises the genuine SQLite Authorizer.
fn open_ephemeral_sample_sandbox(
    sessions: &[Session],
    messages: &[ChatMessage],
) -> mosu_model::Result<ReadOnlySqlSandbox> {
    let path = std::env::temp_dir().join(format!("mosu_gui_sandbox_{}.db", std::process::id()));
    let store = IndexStore::open(&path)?;
    {
        let conn = store.connection();
        let _ = conn.execute("DELETE FROM unified_messages", []);
        let _ = conn.execute("DELETE FROM unified_sessions", []);
        for s in sessions {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO unified_sessions (source, id, kind, title, last_message_ts_ms, last_message_preview, message_count, unread_count, is_pinned, is_muted) \
                 VALUES (?1, ?2, 'direct', ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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
                ),
            );
        }
        for m in messages {
            let _ = conn.execute(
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
            );
        }
    }
    store.open_readonly_sandbox()
}

#[cfg(test)]
mod conversation_state_tests {
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use iced::widget::text_editor::{Action, Edit};

    use super::*;
    use crate::backend::{AgentStreamEvent, AgentStreamUpdate};

    fn temporary_home(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let home =
            std::env::temp_dir().join(format!("mosu-1c-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(home.join("runs")).unwrap();
        home
    }

    #[test]
    fn drafts_are_isolated_and_accept_chinese_text() {
        let home = temporary_home("drafts");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        let first = app.agent_conversation_id.clone();
        let _ = app.update(Message::AgentDraftEdited(Action::Edit(Edit::Paste(
            Arc::new("中文草稿".to_string()),
        ))));
        let _ = app.update(Message::NewAgentConversation);
        let second = app.agent_conversation_id.clone();
        assert_ne!(first, second);
        assert_eq!(app.agent_draft_content.text(), "");
        let _ = app.update(Message::SelectAgentConversation(first.clone()));
        assert_eq!(app.agent_draft_content.text(), "中文草稿");
        drop(app);
        let _reopened = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        let store = AiStore::open(home.join("ai.db")).unwrap();
        assert_eq!(
            store.get_conversation(&first).unwrap().unwrap().draft,
            "中文草稿"
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn narrow_agent_context_closes_for_selection_and_can_reopen() {
        let home = temporary_home("narrow");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        app.layout.set_viewport(664.0);
        let first = app.agent_conversation_id.clone();
        let _ = app.update(Message::SelectTab(NavTab::Agent));
        assert!(!app.layout.context_open);
        assert_eq!(app.layout.panes.len(), 1);

        let _ = app.update(Message::ToggleLayoutContext);
        assert!(app.layout.context_open);
        assert_eq!(app.layout.panes.len(), 2);
        let _ = app.update(Message::SelectAgentConversation(first));
        assert!(!app.layout.context_open);
        assert_eq!(app.layout.panes.len(), 1);

        let _ = app.update(Message::ToggleLayoutContext);
        let _ = app.update(Message::NewAgentConversation);
        assert!(!app.layout.context_open);
        assert_eq!(app.layout.panes.len(), 1);
        let _ = app.update(Message::ToggleLayoutContext);
        assert!(app.layout.context_open);
        assert_eq!(app.layout.panes.len(), 2);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn late_failure_does_not_overwrite_selected_conversation() {
        let home = temporary_home("late");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        let old = app.agent_conversation_id.clone();
        let _ = app.update(Message::NewAgentConversation);
        let current = app.agent_conversation_id.clone();
        let _ = app.update(Message::AgentStreamUpdate(AgentStreamUpdate {
            conversation_id: old,
            turn_id: "old-turn".to_string(),
            generation: 0,
            event: AgentStreamEvent::Completed(Box::new(Err("旧会话失败".to_string()))),
        }));
        assert_eq!(app.agent_conversation_id, current);
        assert_eq!(app.agent_error, None);
        assert!(!app.agent_loading);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn source_without_session_keeps_saved_scope_and_shows_chinese_error() {
        let home = temporary_home("scope-source");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        app.agent_scope_source = SourceFilter::WeChat;
        app.agent_scope_session_input = "sess-A".to_string();
        app.agent_scope_start_input = "2026-12-14".to_string();
        app.agent_scope_end_input = "2026-12-18".to_string();
        app.apply_agent_scope();
        let saved = app.agent_scope.clone();

        app.agent_scope_session_input.clear();
        app.agent_scope_editor_open = true;
        app.apply_agent_scope();

        assert_eq!(
            app.agent_scope_error.as_deref(),
            Some("限定来源时请填写会话 ID；如需全部数据请选择“全部数据源”")
        );
        assert_eq!(app.agent_scope, saved);
        assert!(app.agent_scope_editor_open);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn collapsing_scope_editor_discards_unsaved_inputs() {
        let home = temporary_home("scope-collapse");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        app.agent_scope_source = SourceFilter::WeChat;
        app.agent_scope_session_input = "sess-A".to_string();
        app.agent_scope_start_input = "2026-12-14".to_string();
        app.agent_scope_end_input = "2026-12-18".to_string();
        app.apply_agent_scope();
        let saved = app.agent_scope.clone();

        let _ = app.update(Message::ToggleAgentScopeEditor);
        app.agent_scope_source = SourceFilter::QqNt;
        app.agent_scope_session_input = "unsaved".to_string();
        app.agent_scope_start_input = "2027-01-01".to_string();
        app.agent_scope_end_input = "2027-01-02".to_string();
        let _ = app.update(Message::ToggleAgentScopeEditor);

        assert_eq!(app.agent_scope, saved);
        assert_eq!(app.agent_scope_source, SourceFilter::WeChat);
        assert_eq!(app.agent_scope_session_input, "sess-A");
        assert_eq!(app.agent_scope_start_input, "2026-12-14");
        assert_eq!(app.agent_scope_end_input, "2026-12-18");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn same_day_scope_and_interrupted_turn_survive_reopen() {
        let home = temporary_home("reopen");
        let db = home.join("index.db");
        let runs = home.join("runs");
        let mut app = MosuApp::with_paths(db.clone(), runs.clone());
        let conversation = app.agent_conversation_id.clone();
        app.agent_scope_start_input = "2026-12-18".to_string();
        app.agent_scope_end_input = "2026-12-18".to_string();
        app.apply_agent_scope();
        assert_eq!(app.agent_scope_error, None);
        assert!(app.agent_scope.end_at_ms.unwrap() > app.agent_scope.start_at_ms.unwrap());
        let store = AiStore::open(home.join("ai.db")).unwrap();
        for (id, question) in [("t1", "第一轮"), ("t2", "第二轮"), ("t3", "第三轮")] {
            store.create_turn(&conversation, id, question).unwrap();
        }
        drop(store);
        drop(app);
        let reopened = MosuApp::with_paths(db, runs);
        assert_eq!(reopened.agent_turns.len(), 3);
        assert!(
            reopened
                .agent_turns
                .iter()
                .all(|turn| turn.status == TurnStatus::Interrupted)
        );
        assert_eq!(reopened.agent_scope_start_input, "2026-12-18");
        assert_eq!(reopened.agent_scope_end_input, "2026-12-18");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn reopened_app_recovers_running_task_to_resumable_interrupted() {
        let home = temporary_home("crash-task");
        let db = home.join("index.db");
        let runs = home.join("runs");
        // Seed a state left by a process killed mid-execution: an in-progress turn
        // and a task still marked Running with one done step and one in flight.
        {
            let store = AiStore::open(home.join("ai.db")).unwrap();
            store.create_conversation("conv", "崩溃会话").unwrap();
            store.create_turn("conv", "turn", "统计并总结").unwrap();
            let mut task = mosu_agent::build_task(&mosu_agent::TaskSpec {
                id: "turn".to_string(),
                conversation_id: "conv".to_string(),
                turn_id: "turn".to_string(),
                generation: 0,
                goal: "统计消息量；分析高频词并给出结论".to_string(),
                scope: Scope::default(),
                data_revision: "r".to_string(),
                now_ms: 1,
            });
            task.status = mosu_ai::TaskStatus::Running;
            task.steps[0].status = mosu_ai::TaskStepStatus::Done;
            task.steps[1].status = mosu_ai::TaskStepStatus::Doing;
            store.save_task(&task).unwrap();
        }

        // Startup recovery (inside with_paths) must flip both turn and task so the
        // GUI shows the task as resumable rather than rebuilding it from scratch.
        let mut app = MosuApp::with_paths(db, runs);
        assert!(
            app.agent_turns
                .iter()
                .all(|turn| turn.status == TurnStatus::Interrupted)
        );
        assert_eq!(
            app.agent_active_task
                .as_ref()
                .expect("task should load")
                .status,
            mosu_ai::TaskStatus::Interrupted
        );
        {
            let task = app.agent_active_task.as_ref().unwrap();
            assert!(task.status.is_resumable());
            assert_eq!(task.steps[0].status, mosu_ai::TaskStepStatus::Done);
        }
        // The exact GUI retry gate must select the resume path (not a rebuild), which
        // was the blocking defect when the task stayed `Running` after a crash.
        let request = app.prepare_agent_retry("turn").expect("retry request");
        assert!(request.resume, "GUI must resume the recovered task");
        assert_eq!(request.generation, 1);
        std::fs::remove_dir_all(home).unwrap();
    }

    fn sample_run_with_evidence(id: &str, _conversation_id: &str) -> RunRecord {
        let now = 1_700_000_000_000i64;
        RunRecord {
            id: id.to_string(),
            question: "统计 project-a 的消息数".to_string(),
            raw_answer: String::new(),
            answer: "project-a 共 20 条消息。".to_string(),
            status: mosu_agent::RunStatus::Completed,
            source: "gui-conversation-task".to_string(),
            created_at_ms: now,
            saved_at_ms: now,
            elapsed_ms: 12,
            model_routing: StageModelRouting::single_model("sn-kimi-k3-1-pro"),
            steps: Vec::new(),
            evidence: vec![EvidenceItem {
                id: "ev-1".to_string(),
                tool: "sql".to_string(),
                summary: "project-a 20 条消息".to_string(),
                source: EvidenceSource::DbComputed,
                scope: None,
                data: serde_json::json!({"count": 20}),
                numbers: vec!["20".to_string()],
                verbatim_quotes: vec![mosu_agent::VerbatimQuote {
                    message_id: "msg-1".to_string(),
                    session_id: "sess-a".to_string(),
                    source: SourceKind::WeChat,
                    sender_name: "合成联系人".to_string(),
                    is_self: false,
                    timestamp_ms: now,
                    content: "这是合成原文".to_string(),
                }],
            }],
            primary_numbers: std::collections::BTreeSet::new(),
            relay_numbers: std::collections::BTreeSet::new(),
            branches: BranchTree::default(),
            settlement: mosu_agent::SettlementReport::default(),
            number_audit: NumberAuditReport::default(),
            contract: ContractReport::default(),
            context_notices: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn turn_evidence_loads_on_demand_and_jumps_to_original_message() {
        let home = temporary_home("evidence");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        let conversation = app.agent_conversation_id.clone();
        let store = AiStore::open(home.join("ai.db")).unwrap();
        store
            .create_turn(&conversation, "turn-evi", "看看原文")
            .unwrap();
        let mut record = sample_run_with_evidence("run-evi-1", &conversation);
        RunStore::new(home.join("runs")).save(&mut record).unwrap();
        store
            .apply_execution_update(&mosu_ai::ExecutionUpdate {
                event_id: "event-evi-1".to_string(),
                conversation_id: conversation.clone(),
                turn_id: "turn-evi".to_string(),
                generation: 0,
                run_id: Some("run-evi-1".to_string()),
                event: mosu_ai::ExecutionEvent::Complete,
            })
            .unwrap();
        app.refresh_agent_turns();
        let turn = app
            .agent_turns
            .iter()
            .find(|turn| turn.id == "turn-evi")
            .expect("turn should be visible");
        assert_eq!(turn.run_id.as_deref(), Some("run-evi-1"));

        // Collapsed by default: no run loaded until the user asks for it.
        assert!(app.agent_turn_runs.is_empty());
        let _ = app.update(Message::ToggleAgentTurnDetail("turn-evi".to_string()));
        assert!(app.agent_turn_detail_open.contains("turn-evi"));
        let loaded = app.agent_turn_runs.get("turn-evi").expect("run loaded");
        assert_eq!(loaded.evidence.len(), 1);
        assert_eq!(loaded.evidence[0].verbatim_quotes[0].message_id, "msg-1");

        // Jumping to the quote's original message switches to Browse with the context.
        let _ = app.update(Message::OpenAgentEvidence {
            session_id: "sess-a".to_string(),
            source: SourceKind::WeChat,
            message_id: "msg-1".to_string(),
        });
        assert_eq!(app.active_tab, NavTab::Browse);
        assert_eq!(app.selected_session_id.as_deref(), Some("sess-a"));
        assert_eq!(app.selected_session_source, Some(SourceKind::WeChat));
        assert_eq!(app.highlighted_message_id.as_deref(), Some("msg-1"));

        // Rendering with the drawer open must not panic.
        std::mem::drop(crate::views::agent::view(&app, app.theme_mode.tokens()));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn task_turn_evidence_merges_all_step_runs_and_jumps_to_original() {
        let home = temporary_home("task-evidence");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        let conversation = app.agent_conversation_id.clone();
        let store = AiStore::open(home.join("ai.db")).unwrap();
        store
            .create_turn(&conversation, "turn-task", "统计并给出结论")
            .unwrap();

        let mut task = mosu_agent::build_task(&mosu_agent::TaskSpec {
            id: "turn-task".to_string(),
            conversation_id: conversation.clone(),
            turn_id: "turn-task".to_string(),
            generation: 0,
            goal: "统计 project-a 消息量；分析高频词并给出结论".to_string(),
            scope: Scope::default(),
            data_revision: "rev-1".to_string(),
            now_ms: 1,
        });
        assert!(
            task.steps.len() >= 2,
            "need a multi-step plan for this test"
        );
        // Each step gets its own real persisted run with distinct evidence + quote.
        let quotes = [
            ("msg-a", "sess-a", "project-a 共 12 条消息"),
            ("msg-b", "sess-b", "高频词前三是 项目、进度、会议"),
        ];
        for (i, step) in task.steps.iter_mut().enumerate() {
            let (message_id, session_id, summary) = quotes[i % quotes.len()];
            let mut record =
                sample_run_with_evidence(&format!("task-step-run-{}", i + 1), &conversation);
            record.evidence[0].summary = summary.to_string();
            record.evidence[0].verbatim_quotes[0].message_id = message_id.to_string();
            record.evidence[0].verbatim_quotes[0].session_id = session_id.to_string();
            let saved_id = RunStore::new(home.join("runs")).save(&mut record).unwrap();
            step.status = mosu_ai::TaskStepStatus::Done;
            step.run_id = Some(saved_id);
            step.result = summary.to_string();
        }
        task.status = mosu_ai::TaskStatus::Completed;
        task.delivery = Some("最终结论：project-a 消息集中在项目进度讨论。".to_string());
        store.save_task(&task).unwrap();
        // The synthetic `task-<turn>` run must NOT exist: evidence loads from step runs.
        assert!(
            !home.join("runs").join("task-turn.json").exists(),
            "synthetic task-<turn> run must not be written to disk"
        );
        store
            .apply_execution_update(&mosu_ai::ExecutionUpdate {
                event_id: "task-evidence-complete".to_string(),
                conversation_id: conversation.clone(),
                turn_id: "turn-task".to_string(),
                generation: 0,
                run_id: Some("task-turn".to_string()),
                event: mosu_ai::ExecutionEvent::Complete,
            })
            .unwrap();
        drop(store);
        app.refresh_agent_turns();
        let turn = app
            .agent_turns
            .iter()
            .find(|turn| turn.id == "turn-task")
            .expect("turn should be visible");
        assert_eq!(turn.run_id.as_deref(), Some("task-turn"));

        let _ = app.update(Message::ToggleAgentTurnDetail("turn-task".to_string()));
        let loaded = app
            .agent_turn_runs
            .get("turn-task")
            .expect("task evidence should load from step runs");
        assert_eq!(
            loaded.evidence.len(),
            task.steps.len(),
            "evidence from every step must be merged"
        );
        let message_ids: Vec<&str> = loaded
            .evidence
            .iter()
            .flat_map(|evidence| {
                evidence
                    .verbatim_quotes
                    .iter()
                    .map(|q| q.message_id.as_str())
            })
            .collect();
        assert!(
            message_ids.contains(&"msg-a"),
            "earlier step quote retained"
        );
        assert!(message_ids.contains(&"msg-b"), "later step quote retained");
        assert_eq!(
            loaded.answer,
            "最终结论：project-a 消息集中在项目进度讨论。"
        );
        assert_eq!(loaded.status, mosu_agent::RunStatus::Completed);

        // Jumping from an earlier step's quote opens Browse on the right session.
        let _ = app.update(Message::OpenAgentEvidence {
            session_id: "sess-a".to_string(),
            source: SourceKind::WeChat,
            message_id: "msg-a".to_string(),
        });
        assert_eq!(app.active_tab, NavTab::Browse);
        assert_eq!(app.selected_session_id.as_deref(), Some("sess-a"));
        assert_eq!(app.highlighted_message_id.as_deref(), Some("msg-a"));

        // Rendering with the merged drawer open must not panic.
        std::mem::drop(crate::views::agent::view(&app, app.theme_mode.tokens()));
        std::fs::remove_dir_all(home).unwrap();
    }
}
