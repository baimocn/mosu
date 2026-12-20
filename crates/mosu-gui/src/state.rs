//! Elm-architecture application state (`MosuApp`), navigation tabs, messages,
//! and real backend integration with `mosu-index`, `mosu-analytics`,
//! `mosu-agent`, `mosu-bot`, and `mosu-channels`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::{Days, Local, NaiveDate, TimeZone};
use iced::{Element, Task, Theme, window};
use mosu_agent::{
    ApiProtocol, BranchTree, CancellationHandle, ContractReport, DetectedModel, EndpointConfig,
    EndpointModelEntry, ModelCatalog, NumberAuditReport, RunRecord, RunStore, RunSummary,
    StageModelRouting, StageModelSpec, build_catalog, default_runs_dir, make_run_id,
};
use mosu_ai::{AiStore, Conversation, MemoryCandidate, Scope, Turn, TurnStatus};
use mosu_analytics::{ExportFormat, ExportReport, OverviewStats};
use mosu_bot::{BotReply, CheckResult, Persona, StyleChecker};
use mosu_channels::{agent_wechat, is_alive, redact_secrets};
use mosu_index::{IndexStore, SqlQueryResult};
use mosu_model::{
    MediaKind, Message as ChatMessage, MessageKind, Moment, MomentComment, SearchQuery,
    SearchResult, Session, SessionKind, SourceKind,
};
use serde::{Deserialize, Serialize};

use crate::backend::{
    self, AgentConversationRequest, AgentStreamEvent, GuiConfig, SourceSyncResult,
};
use crate::demo;
use crate::theme::ThemeMode;
use crate::views;
pub mod library;
mod samples;

use crate::services::snapshot::load_snapshot;
#[cfg(test)]
use mosu_agent::BranchState;
#[cfg(test)]
pub use samples::build_sample_branch_tree;
pub(crate) use samples::build_sample_snapshot;
mod chat;
mod media;
mod settings;
use media::ImageBatch;
pub use media::MediaKey;
mod agent;
mod analytics;
mod bot;
mod export;
mod moments;
mod request;
pub mod search;
pub use browse::SessionKey;
use request::Request;
mod browse;
mod data_center;

/// Default page size for message stream pagination in Browse view.
pub const DEFAULT_BROWSE_PAGE_SIZE: usize = 200;

/// one `MosuApp` state tree and one read-only index connection pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowKind {
    Main,
    Chat,
    Moments,
    Analytics,
    Agent,
    CloneTwin,
    Companion,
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
            Self::Companion => "桌面提醒",
            Self::Media => "媒体查看",
        }
    }
}

/// Primary navigation tabs for the native desktop views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NavTab {
    #[default]
    Home,
    Diary,
    Companion,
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
    /// All tabs in sidebar display order.
    pub const ALL: [Self; 13] = [
        Self::Home,
        Self::Browse,
        Self::Search,
        Self::Moments,
        Self::Diary,
        Self::Analytics,
        Self::Agent,
        Self::BotChannel,
        Self::Companion,
        Self::Export,
        Self::DataCenter,
        Self::Mcp,
        Self::Settings,
    ];

    /// Short Chinese display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "总览首页",
            Self::Diary => "日记与摘录",
            Self::Companion => "桌面提醒",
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
}

impl NavTab {
    /// Dedicated window opened by this navigation entry, when applicable.
    #[must_use]
    pub const fn window_kind(self) -> Option<WindowKind> {
        match self {
            Self::Companion => Some(WindowKind::Companion),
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

/// Analytics scope selected in the workbench.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalyticsScope {
    #[default]
    Global,
    Session,
}

impl AnalyticsScope {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Global => "全库",
            Self::Session => "单会话",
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
    pub report: backend::AnalyticsSnapshot,
    pub sessions: Vec<Session>,
    pub all_messages: Vec<ChatMessage>,
    pub moments: backend::MomentPage,
    pub run_summaries: Vec<RunSummary>,
}

/// Message selected for/// Message selected for the reusable media-view window.
#[derive(Debug, Clone)]
pub struct MediaPreview {
    pub key: MediaKey,
    pub kind: MediaKind,
    pub caption: String,
}

/// All Elm messages processed by [`MosuApp::update`].
#[derive(Debug, Clone)]
pub enum Message {
    Notebook(library::Event),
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
    OpenWindow(WindowKind),
    SelectTab(NavTab),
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
    DismissStatus,
    Heartbeat,
    OpenGlobalSearch,
    OpenRecentSession {
        session_id: String,
        source: SourceKind,
    },
    DataLoaded(u64, Result<Box<LoadedSnapshot>, String>),

    // Browse view
    BrowseSourceChanged(SourceFilter),
    SessionFilterChanged(String),
    ToggleShowEmptySessions,
    SelectSession {
        session_id: String,
        source: SourceKind,
    },
    LoadMoreMessages,
    MoreSessions,
    JumpDateChanged(String),
    JumpToDate,
    SessionMessagesLoaded(u64, Box<backend::SessionMessagePage>),
    SessionMessagesLoadFailed(u64, String),
    OpenSearchHit(Box<mosu_model::SearchHit>),
    MediaResolved {
        request: u64,
        key: MediaKey,
        result: Result<Vec<u8>, String>,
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
    MediaExternalOpened(u64, Result<String, String>),
    PlayVoice(String),
    VoicePlayed(u64, Result<u64, String>),
    ReplyStyleChanged(String),
    GenerateReplySuggestions,
    ReplySuggestionsReady(u64, Result<Vec<String>, String>),
    UseReplySuggestion(String),
    ReplyDraftChanged(String),
    CopyReplyDraft,
    ClearReplyDraft,

    // Search view
    Search(search::Event),

    // Moments view
    MomentFilterChanged(String),
    ToggleMomentMediaOnly,
    RefreshMoments,
    MoreMoments,
    MomentPageChanged(usize),
    MomentsLoaded(u64, Result<backend::MomentPage, String>),
    OpenMomentMedia {
        key: MediaKey,
        kind: MediaKind,
        caption: String,
    },
    OpenMomentMediaExternal {
        source: SourceKind,
        moment_id: String,
        media_index: usize,
    },
    MomentMediaExternalOpened(u64, Result<String, String>),

    // Analytics view
    ExportAnalytics(ExportFormat),
    AnalyticsScopeChanged(AnalyticsScope),
    AnalyticsSourceChanged(SourceFilter),
    AnalyticsSessionChanged(String),
    AnalyticsStartChanged(String),
    AnalyticsEndChanged(String),
    AnalyticsKindChanged(AnalyticsKindFilter),
    RunAnalytics,
    AnalyticsLoaded(u64, Result<Box<backend::AnalyticsSnapshot>, String>),
    SummarizeAnalytics,
    AnalyticsSummaryReady(u64, Result<String, String>),
    CopyAnalyticsSummary,
    AnnualYearChanged(String),
    GenerateAnnualReport,
    ExportAnnualReport,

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
    ExportSelectedAgentRun,
    SqlInputChanged(String),
    ExecuteSql,
    SqlCompleted(u64, Result<SqlQueryResult, String>),
    SelectSqlPreset(String),
    LoadRunRecord(String),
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
    ClearBotLog,
    CopyMcpConfig,

    // Digital Twin Bot & Channel view (strictly isolated from IM Butler)
    BotPersonaChanged(String),
    BotInputChanged(String),
    BotDraftChanged(String),
    RunBotStyleCheck,
    SendBotTestMessage,
    AskBotLive,
    BotLiveCompleted(u64, Result<BotReply, String>),
    UseCurrentCloneSession,
    CloneSessionChanged(String),
    PickCloneSession(SourceKind, String),
    ToggleCloneContext,
    CloneStartChanged(String),
    CloneEndChanged(String),
    BuildCloneProfile,
    CloneProfileReady(u64, Result<backend::CloneProfileReport, String>),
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
    SourceSynced(SourceKind, Result<SourceSyncResult, String>),
    RebuildIndex,
    IndexRebuilt(Result<backend::RebuildReport, String>),

    // Export Center view
    ExportSessionChanged(Option<SessionKey>),
    ExportSessionFilterChanged(String),
    ExportStartDateChanged(String),
    ExportEndDateChanged(String),
    ExportFormatChanged(ExportFormat),
    ExportDirChanged(String),
    ToggleExportIncremental,
    StartExportCenter,
    ExportCompleted(Result<ExportReport, String>),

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
    ModelsDetected(u64, Result<Vec<DetectedModel>, String>),
    AssignCollectModel(String),
    AssignWriteModel(String),
    AssignBotModel(String),
    SaveConfig,
    ApplyStageRouting,
}

impl Message {
    /// A masked screen is not permission to send the underlying originals.
    fn requires_unmasked_data(&self) -> bool {
        matches!(
            self,
            Self::PrepareAgentAction
                | Self::ConfirmAgentAction
                | Self::RetryAgentTurn(..)
                | Self::AskAgent
                | Self::AskBotLive
                | Self::DetectModels
                | Self::SummarizeAnalytics
                | Self::BuildCloneProfile
                | Self::GenerateReplySuggestions
                | Self::OpenMediaPreview(_)
                | Self::OpenMomentMedia { .. }
                | Self::OpenMediaExternal(_)
                | Self::OpenMomentMediaExternal { .. }
                | Self::PlayVoice(_)
        )
    }
}

/// Root Iced 0.13 application state.
pub struct MosuApp {
    pub library: library::Library,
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
    snapshot_request: Request,
    pub archive_error: Option<String>,
    pub status_banner: Option<String>,

    // Home / Overview
    pub overview: OverviewStats,

    // Browse
    pub browse_source: SourceFilter,
    pub session_filter: String,
    pub sessions: Vec<Session>,
    pub all_messages: Vec<ChatMessage>,
    pub selected_session: Option<SessionKey>,
    pub browse_request: u64,
    pub message_page_limit: usize,
    pub session_list_limit: usize,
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
    pub reply_request: Request,
    pub reply_error: Option<String>,
    pub reply_draft: String,
    pub(crate) chat_images: ImageBatch,
    pub(crate) moment_images: ImageBatch,
    voice_request: Request,
    media_external_request: Request,
    moment_external_request: Request,
    pub moment_external_status: Option<String>,
    pub builtin_emoji_cache: HashMap<String, iced::widget::image::Handle>,
    pub builtin_emoji_errors: HashMap<String, String>,
    pub builtin_emoji_loading: HashSet<String>,

    // Search
    pub search: search::SearchState,

    // Moments
    pub moments_request: Request,
    pub moment_limit: usize,
    pub moment_offset: usize,
    pub moment_has_more: bool,
    pub moment_filter: String,
    pub moment_media_only: bool,

    // Analytics
    baseline: backend::AnalyticsSnapshot,
    pub export_status: Option<String>,
    pub last_export_path: Option<PathBuf>,
    pub export_error: Option<String>,
    pub export_session_filter: String,
    pub export_start_date: String,
    pub export_end_date: String,
    pub export_exporting: bool,
    pub analytics_scope: AnalyticsScope,
    pub analytics_source: SourceFilter,
    pub analytics_session_id: String,
    pub analytics_start_date: String,
    pub analytics_end_date: String,
    pub analytics_kind_filter: AnalyticsKindFilter,
    pub analytics_request: Request,
    pub summary_request: Request,
    pub analytics_error: Option<String>,
    pub analytics_snapshot: Option<backend::AnalyticsSnapshot>,
    pub analytics_ai_summary: Option<String>,

    pub annual_report_year: String,
    pub annual_report_active_year: Option<String>,
    pub annual_report_path: Option<PathBuf>,
    pub annual_report_error: Option<String>,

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
    pub agent_export_status: Option<String>,
    pub agent_submitted_question: String,
    pub sql_request: Request,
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
    pub bot_request: Request,
    pub bot_error: Option<String>,
    pub clone_session_source: Option<SourceKind>,
    pub clone_session_id: String,
    pub clone_start_date: String,
    pub clone_end_date: String,
    pub use_clone_context: bool,
    pub clone_profile: Option<backend::CloneProfileReport>,
    pub clone_request: Request,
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
    pub wechat_sync_started_at: Option<Instant>,
    pub wechat_sync_status: Option<String>,
    pub qqnt_key_input: String,
    pub qqnt_scanned_dbs: Vec<PathBuf>,
    pub qqnt_inspect_status: Option<String>,
    pub qqnt_syncing: bool,
    pub qqnt_sync_started_at: Option<Instant>,
    pub qqnt_sync_status: Option<String>,
    pub index_rebuilding: bool,
    pub index_rebuild_started_at: Option<Instant>,
    pub index_rebuild_status: Option<String>,

    // Moments & Export Center
    pub moments: Vec<Moment>,
    pub export_session: Option<SessionKey>,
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
    pub detect_request: Request,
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
            Self::Diary => "calendar",
            Self::Companion => "clock",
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

    /// Compact label for the 64px navigation rail.
    #[must_use]
    pub const fn rail_label(self) -> &'static str {
        match self {
            Self::Home => "首页",
            Self::Diary => "日记",
            Self::Companion => "提醒",
            Self::DataCenter => "数据",
            Self::Browse => "聊天",
            Self::Moments => "朋友圈",
            Self::Search => "检索",
            Self::Analytics => "分析",
            Self::Export => "导出",
            Self::Agent => "管家",
            Self::BotChannel => "分身",
            Self::Mcp => "MCP",
            Self::Settings => "设置",
        }
    }

    pub fn matches_command(self, filter: &str) -> bool {
        self.label().to_lowercase().contains(filter)
            || self.command_icon().contains(filter)
            || format!("{self:?}").to_lowercase().contains(filter)
            || (self == Self::Analytics && "analysis".contains(filter))
    }

    pub const fn context_hint(self) -> &'static str {
        match self {
            Self::Home => "查看归档概况",
            Self::Diary => "按日回顾聊天",
            Self::Companion => "管理本地提醒",
            Self::Browse => "查看会话与媒体",
            Self::Moments => "浏览动态与评论",
            Self::Analytics => "统计与年度回顾",
            Self::Agent => "提问与查证",
            Self::DataCenter => "导入或同步",
            Self::Search => "查找消息原文",
            Self::Export => "保存聊天记录",
            Self::Settings => "模型与隐私",
            Self::BotChannel => "调试回复风格",
            Self::Mcp => "只读工具与模板",
        }
    }
}

impl MosuApp {
    /// Read the initial snapshot once, then start loading the selected conversation.
    pub fn boot() -> (Self, Task<Message>) {
        let mut app = Self::default();
        let load_task = Task::batch([
            app.reload_selection(),
            app.queue_moment_media_tasks(),
            app.refresh_day(),
        ]);
        let (main_id, main_task) = window::open(window_settings(WindowKind::Main));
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
        let (snapshot, archive_error) = match load_snapshot(&db_path, &runs_dir, false) {
            Ok(snapshot) => (snapshot, None),
            Err(error) => (LoadedSnapshot::unavailable(), Some(error)),
        };

        let config_path = backend::default_config_path();
        let loaded_cfg = GuiConfig::load_from(&config_path).unwrap_or_default();
        let llm_cfg = loaded_cfg.llm.clone().unwrap_or_default();
        let onebot_cfg = loaded_cfg.onebot.clone().unwrap_or_default();

        let start_tab = std::env::var("MOSU_GUI_START_TAB")
            .ok()
            .and_then(|value| nav_tab_from_env(&value))
            .unwrap_or_default();
        let start_theme = match std::env::var("MOSU_GUI_START_THEME")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::Light,
        };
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
        let selected_session = initial_session.map(|s| SessionKey {
            id: s.id.clone(),
            source: s.source,
        });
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
            .unwrap_or_default();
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

        let model_catalog =
            build_catalog_from_detected(&detected_models, !llm_api_key.trim().is_empty());
        let stage_routing = settings::routing(&collect_model, &write_model);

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
        let library = library::Library::open(
            runs_dir.parent().unwrap_or(&runs_dir),
            snapshot.using_demo_fallback,
            snapshot.report.overview.last_ts_ms,
        );
        let baseline = snapshot.report;
        Self {
            windows: HashMap::new(),
            active_tab: start_tab,
            layout: crate::views::layout::Workbench::default(),
            command_open: false, command_filter: String::new(), reply_panel_open: false,
            message_menu_open: false, analytics_filters_open: true, agent_run_details_open: false,
            theme_mode: if library.book.night && std::env::var_os("MOSU_GUI_START_THEME").is_none(){ThemeMode::Dark}else{start_theme}, library,
            demo_mode,
            db_path,
            runs_dir,
            using_demo_fallback: snapshot.using_demo_fallback,
            snapshot_request: Request::default(),
            status_banner: None,
            archive_error,
            overview: baseline.overview.clone(),
            browse_source: SourceFilter::All,
            session_filter: String::new(),
            sessions: snapshot.sessions,
            all_messages: snapshot.all_messages,
            selected_session,
            browse_request: 0,
            message_page_limit: DEFAULT_BROWSE_PAGE_SIZE,
            session_list_limit: 100,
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
            reply_request: Request::default(),
            reply_error: None,
            reply_draft: String::new(),
            chat_images: ImageBatch::default(),
            moment_images: ImageBatch::default(),
            voice_request: Request::default(),
            media_external_request: Request::default(),
            moment_external_request: Request::default(),
            moment_external_status: None,
            builtin_emoji_cache: HashMap::new(),
            builtin_emoji_errors: HashMap::new(),
            builtin_emoji_loading: HashSet::new(),
            search: search::SearchState::default(),
            moments_request: Request::default(),
            moment_limit: 20,
            moment_filter: String::new(),
            moment_media_only: false,
            baseline,
            export_status: None,
            last_export_path: None,
            export_error: None,
            export_session_filter: String::new(),
            export_start_date: String::new(),
            export_end_date: String::new(),
            export_exporting: false,
            analytics_scope: AnalyticsScope::Global,
            analytics_source: SourceFilter::All,
            analytics_session_id: selected_session_id.clone().unwrap_or_default(),
            analytics_start_date: String::new(),
            analytics_end_date: String::new(),
            analytics_kind_filter: AnalyticsKindFilter::All,
            analytics_request: Request::default(),
            summary_request: Request::default(),
            analytics_error: None,
            analytics_snapshot: None,
            analytics_ai_summary: None,

            annual_report_year: Local::now().format("%Y").to_string(),
            annual_report_active_year: None,
            annual_report_path: None,
            annual_report_error: None,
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
            agent_export_status: None, agent_submitted_question: String::new(),
            sql_request: Request::default(),
            sql_input: "SELECT source, COUNT(*) AS msg_count FROM unified_messages GROUP BY source ORDER BY msg_count DESC".to_string(),
            sql_result: None,
            sql_error: None,
            branch_tree: BranchTree::new(),
            number_audit: NumberAuditReport::default(),
            contract_report: None,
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
            bot_input: String::new(),
            bot_draft_reply: String::new(),
            bot_check_result: None,
            bot_chat_log: Vec::new(),
            bot_request: Request::default(),
            bot_error: None,
            clone_session_source: None,
            clone_session_id: String::new(),
            clone_start_date: String::new(),
            clone_end_date: String::new(),
            use_clone_context:false,
            clone_profile: None,
            clone_request: Request::default(),
            clone_error: None,
            personal_wechat: agent_wechat::status(&default_mosu_home().join("agent-wechat")),
            ilink_alive,
            ilink_heartbeat_path: ilink_hb.display().to_string(),
            dispatch_state: "Idle".to_string(),
            dispatch_endpoint: "http://127.0.0.1:18790".to_string(),
            dispatch_recent_logs: Vec::new(),
            wechat_key_input,
            wechat_img_key_input,
            wechat_scanned_dirs: Vec::new(),
            wechat_syncing: false,
            wechat_sync_started_at: None,
            wechat_sync_status: None,
            qqnt_key_input,
            qqnt_scanned_dbs: Vec::new(),
            qqnt_inspect_status: None,
            qqnt_syncing: false,
            qqnt_sync_started_at: None,
            qqnt_sync_status: None,
            index_rebuilding: false,
            index_rebuild_started_at: None,
            index_rebuild_status: None,
            moment_offset: snapshot.moments.offset,
            moment_has_more: snapshot.moments.has_more,
            moments: snapshot.moments.items,
            export_session: None,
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
            detect_request: Request::default(),
            detect_status: None,
            settings_save_status: None,
        }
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
        if self.library.covered {
            return "Mosu".into();
        }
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
            if self.analytics_request.is_running()
                || !self.library.book.reminders.is_empty()
                || self.wechat_syncing
                || self.qqnt_syncing
                || self.index_rebuilding
            {
                iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Heartbeat)
            } else {
                iced::Subscription::none()
            },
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
        let filter = self.command_filter.trim().to_lowercase();
        NavTab::ALL
            .into_iter()
            .find(|tab| tab.matches_command(&filter))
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
            && matches!(&key,iced::keyboard::Key::Character(text) if text.eq_ignore_ascii_case("l"))
        {
            return Some(library::Event::Curtain.into());
        }
        if (modifiers.control() || modifiers.command())
            && matches!(&key, iced::keyboard::Key::Character(text) if text.eq_ignore_ascii_case("k"))
        {
            Some(Message::OpenCommand)
        } else if (modifiers.control() || modifiers.command())
            && matches!(&key, iced::keyboard::Key::Character(text) if text.eq_ignore_ascii_case("f"))
        {
            Some(Message::OpenGlobalSearch)
        } else if (modifiers.control() || modifiers.command())
            && let iced::keyboard::Key::Character(text) = &key
            && let Some(index) = text
                .chars()
                .next()
                .and_then(|ch| ch.to_digit(10))
                .filter(|digit| (1..=7).contains(digit))
        {
            let tabs = [
                NavTab::Home,
                NavTab::Browse,
                NavTab::Moments,
                NavTab::Analytics,
                NavTab::Agent,
                NavTab::DataCenter,
                NavTab::Settings,
            ];
            Some(Message::SelectTab(tabs[(index - 1) as usize]))
        } else if matches!(
            key,
            iced::keyboard::Key::Named(iced::keyboard::key::Named::F5)
        ) {
            Some(Message::ReloadData)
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
        if self.demo_mode && message.requires_unmasked_data() {
            self.status_banner = Some("演示脱敏已阻止外部请求或媒体播放".into());
            return Task::none();
        }
        if matches!(
            message,
            Message::SelectTab(_)
                | Message::OpenGlobalSearch
                | Message::SelectSession { .. }
                | Message::OpenRecentSession { .. }
                | Message::OpenSearchHit(_)
                | Message::LoadRunRecord(_)
                | Message::OpenCommand
                | Message::CloseCommand
        ) {
            self.layout.drawer_open = false;
        }
        match message {
            Message::Notebook(event) => return self.update_library(event),
            Message::ToggleLayoutContext => self.layout.toggle_context(),
            Message::PaneResized(event) => self.layout.resized(event),
            Message::OpenCommand if self.library.covered => return Task::none(),
            Message::OpenCommand => {
                self.command_open = true;
                self.command_filter.clear();
                return iced::widget::operation::focus(iced::widget::Id::new("mosu-command"));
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
                if self.active_tab != tab {
                    self.status_banner = None;
                }
                self.command_open = false;
                self.message_menu_open = false;
                self.active_tab = tab;
                self.layout.drawer_open = false;
                if tab == NavTab::Diary {
                    return self.refresh_day();
                }
                if tab == NavTab::Moments {
                    return self.queue_moment_media_tasks();
                }
            }
            Message::OpenWindow(kind) => return self.open_window(kind),
            Message::WindowOpened { kind, id } => {
                self.windows.entry(id).or_insert(kind);
            }
            Message::WindowClosed(id) => {
                let closed = self.windows.remove(&id);
                if closed == Some(WindowKind::Main) {
                    if self.library.dirty
                        && !self.library.editor.text().trim().is_empty()
                        && let Err(e) = self.library.save()
                    {
                        self.status_banner = Some(e);
                        self.active_tab = NavTab::Diary;
                        return self.open_window(WindowKind::Main);
                    }
                    return iced::exit();
                }
            }
            Message::WindowResized { id, size } if self.window_kind(id) == WindowKind::Main => {
                self.layout
                    .set_viewport((size.width - self.theme_mode.tokens().rail_width).max(640.0));
            }
            Message::WindowResized { .. } => {}
            Message::ToggleTheme => {
                self.theme_mode.toggle();
                let night = self.theme_mode == ThemeMode::Dark;
                if let Err(e) = self.library.commit(|b| b.night = night) {
                    self.status_banner = Some(e)
                }
            }
            Message::ToggleDemoMode => {
                self.demo_mode = !self.demo_mode;
                self.pending_agent_action = None;
                self.approved_action_scopes.clear();
                if self.demo_mode {
                    self.chat_images.clear();
                    self.moment_images.clear();
                    self.media_preview = None;
                    self.voice_request.cancel();
                    self.voice_playing_id = None;
                    self.voice_status = None;
                    self.media_external_request.cancel();
                    self.media_external_status = None;
                    self.moment_external_request.cancel();
                    self.moment_external_status = None;
                    self.reply_request.cancel();
                    self.bot_request.cancel();
                    self.clone_request.cancel();
                    for (_, _, cancel) in self.agent_executions.values() {
                        cancel.cancel();
                    }
                    self.summary_request.cancel();

                    if self.detect_request.is_running() {
                        self.detect_request.cancel();
                        self.detect_status = None;
                    }
                    if self.agent_loading {
                        return self.update(Message::StopAgent);
                    }
                } else {
                    return Task::batch([
                        self.queue_media_tasks(),
                        self.queue_moment_media_tasks(),
                    ]);
                }
            }
            Message::ReloadData => {
                self.status_banner = Some("正在重新加载本地索引…".to_string());

                let db_path = self.db_path.clone();
                let runs_dir = self.runs_dir.clone();
                let require_index = !self.using_demo_fallback;
                return self.snapshot_request.perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            load_snapshot(&db_path, &runs_dir, require_index)
                        })
                        .await
                        .map_err(|e| format!("索引重载中断，请重试。{e}"))?
                    },
                    |request, snap| Message::DataLoaded(request, snap.map(Box::new)),
                );
            }
            Message::DataLoaded(request, snap) => {
                if !self.snapshot_request.finish(request) {
                    return Task::none();
                }
                let snap = match snap {
                    Ok(snap) => snap,
                    Err(error) => {
                        self.status_banner = Some(format!("重载失败，保留上次数据。{error}"));
                        return Task::none();
                    }
                };
                if self.status_banner.is_some() {
                    self.status_banner = Some(if snap.using_demo_fallback {
                        "当前使用内置演示数据".into()
                    } else {
                        "本地索引已刷新".into()
                    });
                }
                self.apply_snapshot(*snap);
                return Task::batch([
                    self.reload_selection(),
                    self.queue_moment_media_tasks(),
                    self.refresh_day(),
                ]);
            }
            Message::DismissStatus => {
                self.status_banner = None;
            }
            Message::Heartbeat => {}
            Message::OpenGlobalSearch if self.library.covered => return Task::none(),
            Message::OpenGlobalSearch => {
                if self.search.session.take().is_some() {
                    self.search.invalidate();
                    self.search.source = SourceFilter::All;
                }
                self.command_open = false;
                self.active_tab = NavTab::Search;
                return iced::widget::operation::focus(iced::widget::Id::new("mosu-search"));
            }
            Message::OpenRecentSession { .. }
            | Message::BrowseSourceChanged(..)
            | Message::SessionFilterChanged(..)
            | Message::ToggleShowEmptySessions
            | Message::SelectSession { .. }
            | Message::LoadMoreMessages
            | Message::MoreSessions
            | Message::JumpDateChanged(..)
            | Message::JumpToDate
            | Message::SessionMessagesLoaded(..)
            | Message::SessionMessagesLoadFailed(..)
            | Message::OpenSearchHit(..) => return self.update_browse(message),
            Message::MediaResolved { .. }
            | Message::BuiltinEmojisLoaded(..)
            | Message::SelectMessageContext(..)
            | Message::ClearMessageContext
            | Message::ToggleMessageSelectionMode
            | Message::ToggleMessageSelected(..)
            | Message::CopyMessage(..)
            | Message::CopySelectedMessages
            | Message::ToggleSessionDetails
            | Message::OpenMediaPreview(..)
            | Message::OpenMediaExternal(..)
            | Message::MediaExternalOpened(..)
            | Message::PlayVoice(..)
            | Message::VoicePlayed(..)
            | Message::ReplyStyleChanged(..)
            | Message::GenerateReplySuggestions
            | Message::ReplySuggestionsReady(..)
            | Message::UseReplySuggestion(..)
            | Message::ReplyDraftChanged(..)
            | Message::CopyReplyDraft
            | Message::ClearReplyDraft => return self.update_chat(message),
            Message::Search(event) => return self.update_search(event),
            Message::MomentFilterChanged(..)
            | Message::ToggleMomentMediaOnly
            | Message::MomentPageChanged(..)
            | Message::MoreMoments
            | Message::MomentsLoaded(..)
            | Message::RefreshMoments
            | Message::OpenMomentMedia { .. }
            | Message::OpenMomentMediaExternal { .. }
            | Message::MomentMediaExternalOpened(..) => return self.update_moments(message),
            Message::ExportAnalytics(..)
            | Message::AnalyticsScopeChanged(..)
            | Message::AnalyticsSourceChanged(..)
            | Message::AnalyticsSessionChanged(..)
            | Message::AnalyticsStartChanged(..)
            | Message::AnalyticsEndChanged(..)
            | Message::AnalyticsKindChanged(..)
            | Message::RunAnalytics
            | Message::AnalyticsLoaded(..)
            | Message::SummarizeAnalytics
            | Message::AnalyticsSummaryReady(..)
            | Message::CopyAnalyticsSummary
            | Message::AnnualYearChanged(..)
            | Message::GenerateAnnualReport
            | Message::ExportAnnualReport => return self.update_analytics(message),
            Message::OpenAgentEvidence { .. } => return self.update_browse(message),
            Message::AgentQuestionChanged(..)
            | Message::AgentDraftEdited(..)
            | Message::NewAgentConversation
            | Message::SelectAgentConversation(..)
            | Message::ToggleAgentLegacyRuns
            | Message::CloseAgentLegacyRun
            | Message::ToggleAgentScopeEditor
            | Message::AgentScopeSourceChanged(..)
            | Message::AgentScopeSessionChanged(..)
            | Message::AgentScopeStartChanged(..)
            | Message::AgentScopeEndChanged(..)
            | Message::ApplyAgentScope
            | Message::ClearAgentScopeDates
            | Message::ClearAgentScope
            | Message::RetryAgentTurn(..)
            | Message::ToggleAgentTurnDetail(..)
            | Message::AskAgent
            | Message::StopAgent
            | Message::AgentStreamUpdate(..)
            | Message::ExportSelectedAgentRun
            | Message::SqlInputChanged(..)
            | Message::SelectSqlPreset(..)
            | Message::SqlCompleted(..)
            | Message::ExecuteSql
            | Message::LoadRunRecord(..)
            | Message::AgentPermissionChanged(..)
            | Message::AgentActionChannelChanged(..)
            | Message::AgentActionMediaKindChanged(..)
            | Message::AgentActionTargetChanged(..)
            | Message::AgentActionTextChanged(..)
            | Message::AgentActionMediaPathChanged(..)
            | Message::OneBotUrlChanged(..)
            | Message::OneBotTokenChanged(..)
            | Message::PrepareAgentAction
            | Message::ConfirmAgentAction
            | Message::CancelAgentAction
            | Message::AgentActionCompleted(..)
            | Message::MemoryInputChanged(..)
            | Message::RefreshMemories
            | Message::AddMemoryCandidate
            | Message::ApproveMemory(..)
            | Message::DeleteMemoryCandidate(..)
            | Message::ClearMemories => return self.update_agent(message),
            Message::CopyMcpConfig => {
                self.status_banner = Some("MCP 接入配置已复制".to_string());
                return demo::copy(demo::Clipboard::McpConfig, self.demo_mode);
            }
            Message::BotPersonaChanged(..)
            | Message::BotInputChanged(..)
            | Message::BotDraftChanged(..)
            | Message::RunBotStyleCheck
            | Message::SendBotTestMessage
            | Message::ClearBotLog
            | Message::AskBotLive
            | Message::BotLiveCompleted(..)
            | Message::UseCurrentCloneSession
            | Message::CloneSessionChanged(..)
            | Message::PickCloneSession(..)
            | Message::ToggleCloneContext
            | Message::CloneStartChanged(..)
            | Message::CloneEndChanged(..)
            | Message::BuildCloneProfile
            | Message::CloneProfileReady(..)
            | Message::RefreshPersonalWechat
            | Message::PausePersonalWechat(..)
            | Message::RefreshChannelStatus => return self.update_bot(message),
            Message::WeChatKeyChanged(..)
            | Message::WeChatImgKeyChanged(..)
            | Message::ScanWeChatDirs
            | Message::SelectScannedWeChatDir(..)
            | Message::SyncWeChat
            | Message::QqNtKeyChanged(..)
            | Message::ScanQqNtDbs
            | Message::SelectScannedQqNtDb(..)
            | Message::InspectQqNtDb
            | Message::SyncQqNt
            | Message::SourceSynced(..)
            | Message::RebuildIndex
            | Message::IndexRebuilt(..) => return self.update_data_center(message),
            Message::ExportSessionChanged(..)
            | Message::ExportSessionFilterChanged(..)
            | Message::ExportStartDateChanged(..)
            | Message::ExportEndDateChanged(..)
            | Message::ExportFormatChanged(..)
            | Message::ExportDirChanged(..)
            | Message::ToggleExportIncremental
            | Message::StartExportCenter
            | Message::ExportCompleted(..) => return self.update_export(message),
            Message::WeChatPathChanged(..)
            | Message::QqNtPathChanged(..)
            | Message::CollectModelChanged(..)
            | Message::WriteModelChanged(..)
            | Message::BotModelChanged(..)
            | Message::ReplyModelChanged(..)
            | Message::AnalyticsModelChanged(..)
            | Message::CloneModelChanged(..)
            | Message::LlmBaseUrlChanged(..)
            | Message::LlmApiKeyChanged(..)
            | Message::LlmProtocolChanged(..)
            | Message::DetectModels
            | Message::ModelsDetected(..)
            | Message::AssignCollectModel(..)
            | Message::AssignWriteModel(..)
            | Message::AssignBotModel(..)
            | Message::SaveConfig
            | Message::ApplyStageRouting => return self.update_settings(message),
        }
        Task::none()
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
                if let Some(item) = self
                    .agent_conversations
                    .iter_mut()
                    .find(|c| c.id == self.agent_conversation_id)
                {
                    item.scope = scope.clone();
                }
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
        self.layout.drawer_open = false;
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

    pub fn report(&self) -> &backend::AnalyticsSnapshot {
        self.analytics_snapshot.as_ref().unwrap_or(&self.baseline)
    }

    fn refresh_day(&mut self) -> Task<Message> {
        if self.active_tab == NavTab::Diary && !self.library.shelf {
            self.open_day(self.library.date.clone())
        } else {
            Task::none()
        }
    }
    fn apply_snapshot(&mut self, snap: LoadedSnapshot) {
        self.library.pending.cancel();
        self.library.day = SearchResult::default();
        if self.using_demo_fallback != snap.using_demo_fallback {
            if self.library.dirty
                && !self.library.editor.text().trim().is_empty()
                && let Err(error) = self.library.save()
            {
                self.status_banner = Some(error);
                return;
            }
            let mut new = library::Library::open(
                self.runs_dir.parent().unwrap_or(&self.runs_dir),
                snap.using_demo_fallback,
                snap.report.overview.last_ts_ms,
            );
            new.covered = self.library.covered;
            new.pending = std::mem::take(&mut self.library.pending);
            self.library = new;
        }
        if self.search.session.is_some() {
            self.search.session = None;
            self.search.source = SourceFilter::All;
        }
        self.search.invalidate();
        self.invalidate_sql();
        self.invalidate_clone_profile();
        self.clear_annual_report_mode();
        self.moments_request.cancel();
        self.moment_images.clear();
        self.moment_external_request.cancel();
        self.moment_external_status = None;
        self.builtin_emoji_errors.clear();
        self.moment_limit = 20;
        self.using_demo_fallback = snap.using_demo_fallback;
        self.archive_error = None;
        self.baseline = snap.report;
        self.overview = self.baseline.overview.clone();
        self.sessions = snap.sessions;
        self.all_messages = snap.all_messages;
        self.moment_offset = snap.moments.offset;
        self.moment_has_more = snap.moments.has_more;
        self.moments = snap.moments.items;
        self.run_summaries = snap.run_summaries;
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

fn nav_tab_from_env(value: &str) -> Option<NavTab> {
    match value.trim().to_ascii_lowercase().as_str() {
        "home" => Some(NavTab::Home),
        "diary" => Some(NavTab::Diary),
        "pet" | "companion" => Some(NavTab::Companion),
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
        let datetime = date
            .succ_opt()
            .ok_or_else(|| "结束日期超出可查询范围".to_string())?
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
        WindowKind::Companion => iced::Size::new(360.0, 470.0),
        WindowKind::Media => iced::Size::new(1000.0, 760.0),
    };
    window::Settings {
        size,
        min_size: Some(if kind == WindowKind::Companion {
            iced::Size::new(320., 360.)
        } else if matches!(kind, WindowKind::Chat | WindowKind::Agent) {
            iced::Size::new(960., 520.)
        } else {
            iced::Size::new(720.0, 520.0)
        }),
        level: if kind == WindowKind::Companion {
            window::Level::AlwaysOnTop
        } else {
            window::Level::Normal
        },
        resizable: true,
        icon: window_icon(),
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            // X11 WM_CLASS and the Wayland app ID must match mosu.desktop.
            application_id: "mosu".into(),
            ..Default::default()
        },
        ..window::Settings::default()
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn linux_windows_share_the_desktop_entry_and_icon() {
    let installer = include_str!("../../../packaging/linux/install.sh");
    for kind in [WindowKind::Main, WindowKind::Media] {
        let settings = window_settings(kind);
        assert!(settings.icon.is_some());
        let id = settings.platform_specific.application_id;
        assert_eq!(id, "mosu");
        assert!(
            installer
                .lines()
                .any(|line| line == format!("StartupWMClass={id}"))
        );
        assert!(installer.lines().any(|line| line == format!("Icon={id}")));
    }
}

pub(crate) fn window_icon() -> Option<window::Icon> {
    window::icon::from_file_data(include_bytes!("../assets/mosu-128.png"), None).ok()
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
#[cfg(test)]
mod conversation_state_tests {
    use mosu_agent::{EvidenceItem, EvidenceSource};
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
        drop(store);
        drop(_reopened);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn narrow_agent_context_closes_for_selection_and_can_reopen() {
        let home = temporary_home("narrow");
        let mut app = MosuApp::with_paths(home.join("index.db"), home.join("runs"));
        app.layout.set_viewport(664.0);
        let first = app.agent_conversation_id.clone();
        let _ = app.update(Message::SelectTab(NavTab::Agent));
        assert!(!app.layout.context_visible());
        assert!(app.layout.compact());

        let _ = app.update(Message::ToggleLayoutContext);
        assert!(app.layout.context_visible());
        assert_eq!(app.layout.panes.len(), 2);
        let _ = app.update(Message::SelectAgentConversation(first));
        assert!(!app.layout.context_visible());
        assert!(app.layout.compact());

        let _ = app.update(Message::ToggleLayoutContext);
        let _ = app.update(Message::NewAgentConversation);
        assert!(!app.layout.context_visible());
        assert!(app.layout.compact());
        let _ = app.update(Message::ToggleLayoutContext);
        assert!(app.layout.context_visible());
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
        let mut original = app.all_messages[0].clone();
        original.id = "msg-1".to_string();
        original.session_id = "sess-a".into();
        original.source = SourceKind::WeChat;
        app.all_messages.push(original);
        let _ = app.update(Message::OpenAgentEvidence {
            session_id: "sess-a".to_string(),
            source: SourceKind::WeChat,
            message_id: "msg-1".to_string(),
        });
        assert_eq!(app.active_tab, NavTab::Browse);
        assert_eq!(
            app.selected_session.as_ref().map(|key| key.id.as_str()),
            Some("sess-a")
        );
        assert_eq!(
            app.selected_session.as_ref().map(|key| key.source),
            Some(SourceKind::WeChat)
        );
        assert_eq!(app.highlighted_message_id.as_deref(), Some("msg-1"));

        // Rendering with the drawer open must not panic.
        std::mem::drop(crate::views::agent::view(&app, app.theme_mode.tokens()));
        drop(store);
        drop(app);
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
        let mut original = app.all_messages[0].clone();
        original.id = "msg-a".to_string();
        original.session_id = "sess-a".into();
        original.source = SourceKind::WeChat;
        app.all_messages.push(original);
        let _ = app.update(Message::OpenAgentEvidence {
            session_id: "sess-a".to_string(),
            source: SourceKind::WeChat,
            message_id: "msg-a".to_string(),
        });
        assert_eq!(app.active_tab, NavTab::Browse);
        assert_eq!(
            app.selected_session.as_ref().map(|key| key.id.as_str()),
            Some("sess-a")
        );
        assert_eq!(app.highlighted_message_id.as_deref(), Some("msg-a"));

        // Rendering with the merged drawer open must not panic.
        std::mem::drop(crate::views::agent::view(&app, app.theme_mode.tokens()));
        std::fs::remove_dir_all(home).unwrap();
    }
}
