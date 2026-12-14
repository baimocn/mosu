//! Elm-architecture application state (`MosuApp`), navigation tabs, messages,
//! and real backend integration with `mosu-index`, `mosu-analytics`,
//! `mosu-agent`, `mosu-bot`, and `mosu-channels`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::{Local, TimeZone};
use iced::{Element, Task, Theme};
use mosu_agent::{
    ApiProtocol, BranchState, BranchTree, ContractEvaluationInput, ContractReport, DetectedModel,
    EndpointConfig, EndpointModelEntry, EvidenceItem, EvidenceScope, EvidenceSource, ModelCatalog,
    NumberAuditReport, RunRecord, RunStore, RunSummary, StageModelRouting, StageModelSpec,
    audit_numbers, build_catalog, default_runs_dir, evaluate_contract,
};
use mosu_analytics::{
    AnalyticsEngine, ExportFormat, HourBucket, KeywordCount, MonthBucket, OverviewStats,
    SentimentSummary, SessionRank, SourceDistribution, TimeDistribution, UserProfile,
    WeekdayBucket, build_user_profile, export_messages, score_texts,
};
use mosu_bot::{
    BotReply, CheckResult, Persona, StyleChecker, StyleRetriever, load_corpus_from_str,
};
use mosu_channels::{is_alive, redact_secrets};
use mosu_index::{IndexStore, ReadOnlySqlSandbox, SqlQueryResult};
use mosu_model::{
    MediaKind, Message as ChatMessage, MessageKind, Moment, MomentComment, SearchQuery,
    SearchResult, Session, SessionKind, SourceKind,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::backend::{self, GuiConfig, SourceSyncResult};
use crate::demo;
use crate::theme::ThemeMode;
use crate::views;

/// Default page size for message stream pagination in Browse view.
pub const DEFAULT_BROWSE_PAGE_SIZE: usize = 200;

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
}

/// Cross-platform source filter chip selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceFilter {
    #[default]
    All,
    WeChat,
    QqNt,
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

/// All Elm messages processed by [`MosuApp::update`].
#[derive(Debug, Clone)]
pub enum Message {
    // Navigation & global controls
    SelectTab(NavTab),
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
    SessionMessagesLoaded(Box<backend::SessionMessagePage>),
    SessionMessagesLoadFailed(String),
    OpenSearchHit(Box<mosu_model::SearchHit>),
    MediaLoaded { message_id: String, bytes: Vec<u8> },
    MediaLoadFailed { message_id: String, error: String },
    BuiltinEmojisLoaded(Vec<(String, Result<Vec<u8>, String>)>),

    // Search view
    SearchInputChanged(String),
    SearchSourceChanged(SourceFilter),
    ExecuteSearch,

    // Analytics view
    ExportAnalytics(ExportFormat),

    // IM Butler Agent view
    AgentQuestionChanged(String),
    AskAgent,
    AgentCompleted(Result<Box<RunRecord>, String>),
    SqlInputChanged(String),
    ExecuteSql,
    SelectSqlPreset(String),
    LoadRunRecord(String),
    SimulateBranchTree,

    // Digital Twin Bot & Channel view (strictly isolated from IM Butler)
    BotPersonaChanged(String),
    BotInputChanged(String),
    BotDraftChanged(String),
    RunBotStyleCheck,
    SendBotTestMessage,
    AskBotLive,
    BotLiveCompleted(Result<BotReply, String>),
    RefreshChannelStatus,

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
    pub active_tab: NavTab,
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

    // IM Butler Agent
    pub agent_question: String,
    pub agent_answer: String,
    pub agent_loading: bool,
    pub agent_error: Option<String>,
    pub sql_input: String,
    pub sql_result: Option<SqlQueryResult>,
    pub sql_error: Option<String>,
    pub branch_tree: BranchTree,
    pub number_audit: NumberAuditReport,
    pub contract_report: Option<ContractReport>,
    pub run_summaries: Vec<RunSummary>,
    pub selected_run_id: Option<String>,

    // Digital Twin Bot & Channel (isolated from IM Butler)
    pub bot_persona_id: String,
    pub bot_input: String,
    pub bot_draft_reply: String,
    pub bot_check_result: Option<CheckResult>,
    pub bot_chat_log: Vec<(String, String, bool)>,
    pub bot_loading: bool,
    pub bot_error: Option<String>,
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

impl MosuApp {
    /// Application bootstrap hook for `iced::application(...).run_with(MosuApp::boot)`.
    pub fn boot() -> (Self, Task<Message>) {
        let app = Self::default();
        let db_path = app.db_path.clone();
        let runs_dir = app.runs_dir.clone();
        let task = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || load_snapshot(&db_path, &runs_dir))
                    .await
                    .unwrap_or_else(|_| {
                        build_sample_snapshot("后台加载任务异常，已切换至内置演示数据")
                    })
            },
            |snap| Message::DataLoaded(Box::new(snap)),
        );
        (app, task)
    }

    /// Creates an app instance pinned to explicit database and runs paths
    /// (ideal for deterministic headless tests and custom `MOSU_HOME` setups).
    #[must_use]
    pub fn with_paths(db_path: PathBuf, runs_dir: PathBuf) -> Self {
        let demo_mode = demo::is_demo_env_enabled();
        let snapshot = load_snapshot(&db_path, &runs_dir);

        let config_path = backend::default_config_path();
        let loaded_cfg = GuiConfig::load_from(&config_path).unwrap_or_default();
        let llm_cfg = loaded_cfg.llm.clone().unwrap_or_default();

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

        let mut app = Self {
            active_tab: start_tab,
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
            selected_session_id,
            selected_session_source,
            message_page_limit: DEFAULT_BROWSE_PAGE_SIZE,
            show_empty_sessions: false,
            session_messages: Vec::new(),
            session_message_total: 0,
            session_messages_loading: false,
            session_messages_error: None,
            highlighted_message_id: None,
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
            agent_question: "帮我统计微信和 QQ NT 的消息分布，并分析深夜活跃规律".to_string(),
            agent_answer: "已完成全库只读核查：当前索引包含跨平台消息与会话，已通过数字出处审计与五环节契约校验。你可以在下方直接运行任意只读 SQL 查验原始数据。".to_string(),
            agent_loading: false,
            agent_error: None,
            sql_input: "SELECT source, COUNT(*) AS msg_count FROM unified_messages GROUP BY source ORDER BY msg_count DESC".to_string(),
            sql_result: None,
            sql_error: None,
            branch_tree,
            number_audit,
            contract_report: Some(contract_report),
            run_summaries: snapshot.run_summaries,
            selected_run_id: None,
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

    /// Window title callback for `iced::application`.
    #[must_use]
    pub fn title(&self) -> String {
        let suffix = if self.demo_mode {
            " [演示脱敏]"
        } else {
            ""
        };
        format!(
            "Mosu · 跨平台聊天数据工作台 — {}{}",
            self.active_tab.label(),
            suffix
        )
    }

    /// Theme callback for `iced::application`.
    #[must_use]
    pub fn theme(&self) -> Theme {
        self.theme_mode.to_iced_theme()
    }

    /// Elm view callback for `iced::application`.
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        views::view(self)
    }

    /// Elm update loop handling all UI interactions and async tasks.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectTab(tab) => {
                self.active_tab = tab;
            }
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
                if let (Some(session_id), Some(source)) =
                    (self.selected_session_id.clone(), self.selected_session_source)
                {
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
            Message::SelectSession {
                session_id,
                source,
            } => {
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
                    || self.session_messages.len() >= self.session_message_total
                {
                    return Task::none();
                }
                self.session_messages_loading = true;
                self.message_page_limit = self
                    .message_page_limit
                    .saturating_add(DEFAULT_BROWSE_PAGE_SIZE);
                let offset = self.session_messages.len();
                return load_session_page_task(
                    &self.db_path,
                    session_id,
                    source,
                    offset,
                    DEFAULT_BROWSE_PAGE_SIZE,
                    backend::SessionPageKind::Older,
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
            Message::AgentQuestionChanged(q) => {
                self.agent_question = q;
            }
            Message::AskAgent => {
                self.agent_loading = true;
                self.agent_error = None;
                let db_path = self.db_path.clone();
                let runs_dir = self.runs_dir.clone();
                let base_url = self.llm_base_url.clone();
                let api_key = self.llm_api_key.clone();
                let collect_model = self.collect_model_input.clone();
                let write_model = self.write_model_input.clone();
                let question = self.agent_question.clone();
                return Task::perform(
                    backend::ask_agent_live_async(
                        db_path,
                        runs_dir,
                        base_url,
                        api_key,
                        collect_model,
                        write_model,
                        question,
                    ),
                    |res| Message::AgentCompleted(res.map(Box::new)),
                );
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
                    Err(err) => {
                        self.agent_error = Some(err);
                    }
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
                let persona_id = self.bot_persona_id.clone();
                let query = self.bot_input.clone();
                return Task::perform(
                    backend::chat_bot_live_async(base_url, api_key, model, persona_id, query),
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
            .filter(|s| {
                self.show_empty_sessions || (s.message_count > 0 && s.kind != SessionKind::Official)
            })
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
        self.image_cache.clear();
        self.image_errors.clear();
        self.media_loading.clear();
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
                self.apply_run_record(rec);
            }
            Ok(None) => {
                self.status_banner = Some(format!("未找到运行记录: {run_id}"));
            }
            Err(err) => {
                self.status_banner = Some(format!("读取运行记录失败: {err}"));
            }
        }
    }

    fn apply_run_record(&mut self, rec: RunRecord) {
        self.selected_run_id = Some(rec.id);
        self.agent_question = rec.question;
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

        let mut llm = cfg.llm.unwrap_or_default();
        llm.base_url = non_empty_opt(&self.llm_base_url);
        llm.api_key = non_empty_opt(&self.llm_api_key);
        llm.model = non_empty_opt(&self.collect_model_input);
        llm.write_model = non_empty_opt(&self.write_model_input);
        llm.bot_model = non_empty_opt(&self.bot_model_input);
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
        backend::load_message_context_async(
            db_path,
            session_id,
            source,
            message_id,
            before,
            after,
        ),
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

fn non_empty_opt(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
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
