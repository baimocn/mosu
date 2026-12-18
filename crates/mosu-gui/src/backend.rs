//! Persistent `~/.mosu/config.json` integration, async LLM operations,
//! WeChat / QQ NT source synchronization, Moments loading, and export helpers.

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{Local, Utc};

use mosu_agent::{
    AgentEngine, AgentEvent, AgentToolBox, ApiProtocol, AskOptions, CancellationHandle,
    ContextBudget, ContextInput, DetectedModel, LlmMessage, OpenAiAgentLlm, RunRecord, RunStatus,
    RunStore, ScopeUpdateOutcome, ScopeUpdateRequest, StageModelRouting, StageModelSpec,
    StepContext, StepFailure, StepOutcome, TaskExecutor, TaskSpec, assemble_context,
    build_summary_with_revision, build_task, derive_scope_update, detect_models_from_endpoint,
    execute_task, plan_task, prepare_resume, prior_conclusions_stale,
};
use mosu_ai::{
    AiStore, ExecutionEvent, ExecutionUpdate, Scope, TaskRecord, TaskStatus, TurnStatus,
};
use mosu_analytics::{
    ExportFormat, ExportReport, ExportState, KeywordCount, OverviewStats, SentimentSummary,
    SessionRank, TimeDistribution, UserProfile, build_user_profile, export_messages,
    extract_keywords, overview_from_messages, score_texts, time_distribution_from_messages,
    top_sessions_from_messages,
};
use mosu_bot::{
    BotReply, BotService, OpenAiCompatClient, Persona, StyleChecker, StyleRetriever,
    load_corpus_from_str,
};
use mosu_channels::{
    HttpILinkTransport, ILinkConfig, ILinkTransport, OneBotClient, OneBotConfig, OneBotMedia,
    OneBotTarget,
};
use mosu_index::{IndexStore, IngestStats, ReadOnlySqlSandbox, data_revision};
use mosu_model::{
    MediaRef, MediaResolver, Message as ChatMessage, MessageKind, Moment, MomentComment, SourceKind,
};
use mosu_source_qqnt::{QqNtConfig, QqNtDataSource};
use mosu_source_wechat::{WeChatConfig, WeChatDataSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Semaphore, mpsc};

/// Environment variable overriding `~/.mosu`.
pub const MOSU_HOME_ENV: &str = "MOSU_HOME";

/// Default configuration file name inside `MOSU_HOME`.
pub const CONFIG_FILE_NAME: &str = "config.json";

/// Primary unified SQLite index file name aligned with `mosu-cli`.
pub const DEFAULT_INDEX_FILE_NAME: &str = "index.db";

/// Legacy unified SQLite index file name kept for backward compatibility.
pub const LEGACY_INDEX_FILE_NAME: &str = "unified.db";

/// How a message page should be merged into the GUI state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPageKind {
    /// Replace the stream with the latest page.
    Latest,
    /// Prepend an older page before the currently displayed messages.
    Older,
    /// Replace the stream with a window centered on a search hit.
    Context,
}

/// One asynchronous page of messages loaded from `unified_messages`.
#[derive(Debug, Clone)]
pub struct SessionMessagePage {
    pub session_id: String,
    pub source: SourceKind,
    pub messages: Vec<ChatMessage>,
    pub total: usize,
    pub kind: SessionPageKind,
}

/// Deterministic analytics result for one explicit filter snapshot.
#[derive(Debug, Clone)]
pub struct AnalyticsSnapshot {
    pub overview: OverviewStats,
    pub time_distribution: TimeDistribution,
    pub top_sessions: Vec<SessionRank>,
    pub top_keywords: Vec<KeywordCount>,
    pub sentiment_summary: SentimentSummary,
    pub user_profile: Option<UserProfile>,
    pub sampled_messages: usize,
}

/// Generated self-clone profile with a transparent processing summary.
#[derive(Debug, Clone)]
pub struct CloneProfileReport {
    pub profile: String,
    pub message_count: usize,
    pub chunk_count: usize,
}

/// Real-media smoke result used by the non-synthetic verification gate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaVerificationReport {
    pub sessions: usize,
    pub resolved: usize,
    pub missing: usize,
    pub errors: Vec<String>,
}

/// SILK extraction/decoding result for real WeChat voice messages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceVerificationReport {
    pub samples: usize,
    pub decoded: usize,
    pub failed: usize,
    pub pcm_bytes: usize,
    pub errors: Vec<String>,
}

/// LLM configuration section stored under `"llm"` in `~/.mosu/config.json`.
///
/// Compatible with `mosu-cli` while adding dsh-style `protocol`, `bot_model`,
/// `detected_models`, and preserving unknown fields via `extra`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuiLlmConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_model: Option<String>,
    #[serde(default)]
    pub protocol: ApiProtocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analytics_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_model: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detected_models: Vec<DetectedModel>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Optional OneBot 11 WebSocket endpoint used only for explicit outbound actions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuiOneBotConfig {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ws_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub access_token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub self_id: String,
}

/// Top-level `~/.mosu/config.json` schema shared with `mosu-cli`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuiConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub img_key_hex: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qqnt_db_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qqnt_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llm: Option<GuiLlmConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onebot: Option<GuiOneBotConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_token: Option<String>,

    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Outbound action channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentActionChannel {
    ILinkWeChat,
    OneBotQq,
}

impl AgentActionChannel {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ILinkWeChat => "微信 iLink",
            Self::OneBotQq => "QQ OneBot",
        }
    }
}

/// Media attached to an explicitly approved Agent action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentActionMediaKind {
    #[default]
    TextOnly,
    Image,
    File,
}

impl AgentActionMediaKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TextOnly => "纯文本",
            Self::Image => "图片",
            Self::File => "文件",
        }
    }
}

/// End-to-end action request. It is never inserted into `unified_messages`.
#[derive(Debug, Clone)]
pub struct AgentActionRequest {
    pub channel: AgentActionChannel,
    pub target: String,
    pub text: String,
    pub media_path: Option<String>,
    pub media_kind: AgentActionMediaKind,
    pub onebot: GuiOneBotConfig,
    pub state_dir: PathBuf,
}

/// Resolves `~/.mosu` (or `$MOSU_HOME`).
#[must_use]
pub fn mosu_home() -> PathBuf {
    if let Ok(home) = std::env::var(MOSU_HOME_ENV)
        && !home.trim().is_empty()
    {
        return PathBuf::from(home.trim());
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home.trim()).join(".mosu");
    }
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.trim().is_empty()
    {
        return PathBuf::from(profile.trim()).join(".mosu");
    }
    std::env::temp_dir().join(".mosu")
}

/// Marks every stored conversation-summary revision as stale after the underlying
/// chat index changes (sync/rebuild), so the next turn re-derives its conclusions.
/// Best-effort: never fails the data operation that triggered it.
fn invalidate_conversation_summaries() {
    if let Ok(store) = mosu_ai::AiStore::open(mosu_home().join("ai.db")) {
        let _ = store.invalidate_summary_revisions();
    }
}

/// Returns `$MOSU_HOME/config.json`.
#[must_use]
pub fn default_config_path() -> PathBuf {
    mosu_home().join(CONFIG_FILE_NAME)
}

/// Resolves the unified index SQLite path aligned with `mosu-cli`:
/// `$MOSU_HOME/index.db` by default, falling back to `$MOSU_HOME/unified.db`
/// only if `index.db` does not exist yet and `unified.db` already exists.
#[must_use]
pub fn default_index_db_path() -> PathBuf {
    let home = mosu_home();
    let index_db = home.join(DEFAULT_INDEX_FILE_NAME);
    if index_db.exists() {
        return index_db;
    }
    let legacy_db = home.join(LEGACY_INDEX_FILE_NAME);
    if legacy_db.exists() {
        return legacy_db;
    }
    index_db
}

impl GuiConfig {
    /// Loads configuration from `path`, returning `Default` if the file does not exist.
    pub fn load_from(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|e| format!("读取配置失败: {e}"))?;
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut cfg: Self =
            serde_json::from_str(&raw).map_err(|e| format!("解析 config.json 失败: {e}"))?;
        cfg.hydrate_legacy_v1_fields();
        Ok(cfg)
    }

    /// Hydrates snake_case fields from legacy Python `config.json` (`accounts[current]`, `llm.baseUrl`).
    fn hydrate_legacy_v1_fields(&mut self) {
        if let Some(current) = self.extra.get("current").and_then(|v| v.as_str())
            && let Some(acc) = self.extra.get("accounts").and_then(|v| v.get(current))
        {
            if self.db_path.is_none()
                && let Some(p) = acc.get("dbPath").and_then(|v| v.as_str())
            {
                self.db_path = Some(p.to_string());
            }
            if self.key_hex.is_none()
                && let Some(k) = acc.get("keyHex").and_then(|v| v.as_str())
            {
                self.key_hex = Some(k.to_string());
            }
            if self.img_key_hex.is_none()
                && let Some(k) = acc.get("imgKeyHex").and_then(|v| v.as_str())
            {
                self.img_key_hex = Some(k.to_string());
            }
        }
        if let Some(llm) = &mut self.llm {
            if llm.base_url.is_none()
                && let Some(u) = llm.extra.get("baseUrl").and_then(|v| v.as_str())
            {
                llm.base_url = Some(u.to_string());
            }
            if llm.api_key.is_none()
                && let Some(k) = llm.extra.get("apiKey").and_then(|v| v.as_str())
            {
                llm.api_key = Some(k.to_string());
            }
        }
    }

    /// Loads configuration from [`default_config_path`].
    pub fn load() -> Result<Self, String> {
        Self::load_from(default_config_path())
    }

    /// Atomically writes configuration as pretty JSON to `path`.
    pub fn save_to(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let body =
            serde_json::to_string_pretty(self).map_err(|e| format!("序列化配置失败: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, format!("{body}\n")).map_err(|e| format!("写入临时配置失败: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("保存 config.json 失败: {e}"))?;
        Ok(())
    }

    /// Saves configuration to [`default_config_path`].
    pub fn save(&self) -> Result<(), String> {
        self.save_to(default_config_path())
    }

    /// Resolves effective index path from `index_path` or default aligned path.
    #[must_use]
    pub fn effective_index_path(&self) -> PathBuf {
        if let Some(p) = self
            .index_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return PathBuf::from(p);
        }
        default_index_db_path()
    }
}

/// Async model detection for `iced::Task::perform`.
pub async fn detect_models_async(
    base_url: String,
    api_key: String,
    protocol: ApiProtocol,
) -> Result<Vec<DetectedModel>, String> {
    detect_models_from_endpoint(&base_url, &api_key, protocol).await
}

/// Computes one filtered analytics snapshot entirely from the local index.
pub async fn compute_analytics_async(
    db_path: PathBuf,
    source: Option<SourceKind>,
    session_id: Option<String>,
    start_ts_ms: Option<i64>,
    end_ts_ms: Option<i64>,
    kinds: Vec<MessageKind>,
) -> Result<AnalyticsSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let store =
            IndexStore::open_readonly(&db_path).map_err(|e| format!("打开只读索引失败: {e}"))?;
        let messages = store
            .messages_for_analytics(
                source,
                session_id.as_deref(),
                start_ts_ms,
                end_ts_ms,
                &kinds,
            )
            .map_err(|e| format!("读取分析数据失败: {e}"))?;
        if messages.is_empty() {
            return Ok(AnalyticsSnapshot {
                overview: overview_from_messages(&messages),
                time_distribution: time_distribution_from_messages(&messages),
                top_sessions: Vec::new(),
                top_keywords: Vec::new(),
                sentiment_summary: score_texts(std::iter::empty()),
                user_profile: None,
                sampled_messages: 0,
            });
        }
        let texts = messages
            .iter()
            .filter(|message| matches!(message.kind, MessageKind::Text | MessageKind::Quote))
            .map(|message| message.content.as_str());
        Ok(AnalyticsSnapshot {
            overview: overview_from_messages(&messages),
            time_distribution: time_distribution_from_messages(&messages),
            top_sessions: top_sessions_from_messages(&messages, 12),
            top_keywords: extract_keywords(texts.clone(), 20),
            sentiment_summary: score_texts(texts),
            user_profile: Some(build_user_profile(&messages)),
            sampled_messages: messages.len(),
        })
    })
    .await
    .map_err(|e| format!("分析任务异常: {e}"))?
}

/// Generates a clearly-labelled free-form summary from deterministic aggregates.
pub async fn summarize_analytics_async(
    base_url: String,
    api_key: String,
    model: String,
    protocol: ApiProtocol,
    snapshot: AnalyticsSnapshot,
    scope_label: String,
) -> Result<String, String> {
    let url = base_url.trim().to_string();
    let key = api_key.trim().to_string();
    let model = model.trim().to_string();
    if url.is_empty() || key.is_empty() || model.is_empty() {
        return Err("请先配置可用的 AI 模型端点与模型。".to_string());
    }
    let top_sessions = snapshot
        .top_sessions
        .iter()
        .take(10)
        .map(|item| format!("{}: {}", item.title, item.message_count))
        .collect::<Vec<_>>()
        .join("\n");
    let keywords = snapshot
        .top_keywords
        .iter()
        .take(20)
        .map(|item| format!("{} ({})", item.word, item.count))
        .collect::<Vec<_>>()
        .join("、");
    let prompt = format!(
        "请对以下确定性聊天统计做一段中文自由总结。允许基于统计做温和推断，但不要编造精确数字，不要声称逐条引用；输出 3~6 条要点。\n\n范围: {scope_label}\n消息总数: {}\n会话数: {}\n关键词: {keywords}\n高频会话:\n{top_sessions}",
        snapshot.overview.total_messages, snapshot.overview.total_sessions
    );
    let client = mosu_ai::AiClient::new(url, key, protocol.ai_protocol())
        .map_err(|e| format!("初始化分析模型失败: {e}"))?;
    let response = client
        .complete(mosu_ai::CompletionRequest::new(
            model,
            vec![mosu_ai::Message::user(prompt)],
        ))
        .await
        .map_err(|e| format!("AI 摘要生成失败: {e}"))?;
    if response.content.trim().is_empty() {
        return Err("AI 摘要为空".to_string());
    }
    Ok(response.content.trim().to_string())
}

/// Executes one user-approved outbound Agent action through the selected channel.
pub async fn execute_agent_action_async(request: AgentActionRequest) -> Result<String, String> {
    let target = request.target.trim().to_string();
    if target.is_empty() {
        return Err("动作目标不能为空。".to_string());
    }
    let text = request.text.trim().to_string();
    if text.is_empty() && request.media_kind == AgentActionMediaKind::TextOnly {
        return Err("纯文本动作不能为空。".to_string());
    }
    let media_bytes = if request.media_kind == AgentActionMediaKind::TextOnly {
        None
    } else {
        let path = request
            .media_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .ok_or_else(|| "请先填写媒体文件路径。".to_string())?;
        let bytes = fs::read(path).map_err(|e| format!("读取媒体文件失败: {e}"))?;
        if bytes.is_empty() {
            return Err("媒体文件为空。".to_string());
        }
        if bytes.len() > 100 * 1024 * 1024 {
            return Err("媒体文件超过 100 MiB 上限。".to_string());
        }
        Some((path.to_string(), bytes))
    };

    let audit_channel = request.channel.label().to_string();
    let audit_target = target.clone();
    let audit_kind = request.media_kind.label().to_string();
    let audit_preview = format!(
        "文本 {} 字；媒体 {}；媒体路径 {}",
        text.chars().count(),
        request.media_kind.label(),
        request.media_path.as_deref().unwrap_or("无")
    );

    let result = match request.channel {
        AgentActionChannel::OneBotQq => {
            let (target, id) = parse_onebot_target(&target)?;
            let client = OneBotClient::new(OneBotConfig {
                ws_url: request.onebot.ws_url,
                access_token: request.onebot.access_token,
                self_id: request.onebot.self_id,
            })
            .map_err(|e| format!("初始化 OneBot 客户端失败: {e}"))?;
            if let Some((path, bytes)) = media_bytes {
                let file_name = Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("attachment")
                    .to_string();
                let media = match request.media_kind {
                    AgentActionMediaKind::Image => OneBotMedia::Image { file_name, bytes },
                    AgentActionMediaKind::File => OneBotMedia::File { file_name, bytes },
                    AgentActionMediaKind::TextOnly => unreachable!(),
                };
                client
                    .send_media(target, (!text.is_empty()).then_some(text.as_str()), media)
                    .await
                    .map_err(|e| format!("OneBot 媒体发送失败: {e}"))?;
                Ok(format!("已向 OneBot 目标 {id} 发送媒体动作"))
            } else {
                client
                    .send_text(target, &text)
                    .await
                    .map_err(|e| format!("OneBot 文本发送失败: {e}"))?;
                Ok(format!("已向 OneBot 目标 {id} 发送文本"))
            }
        }
        AgentActionChannel::ILinkWeChat => {
            let (base_url, token) = load_ilink_credentials(&request.state_dir)?;
            let config = ILinkConfig::new(token, &request.state_dir).with_base_url(base_url);
            let transport = HttpILinkTransport::from_config(&config)
                .map_err(|e| format!("初始化 iLink 通道失败: {e}"))?;
            let context_token = load_ilink_context(&request.state_dir, &target)?;
            if !text.is_empty() {
                transport
                    .send_text(&target, &context_token, &text)
                    .await
                    .map_err(|e| format!("iLink 文本发送失败: {e}"))?;
            }
            if let Some((path, bytes)) = media_bytes {
                let file_name = Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("attachment");
                match request.media_kind {
                    AgentActionMediaKind::Image => transport
                        .send_image(&target, &context_token, file_name, &bytes)
                        .await
                        .map_err(|e| format!("iLink 图片发送失败: {e}"))?,
                    AgentActionMediaKind::File => transport
                        .send_file(&target, &context_token, file_name, &bytes)
                        .await
                        .map_err(|e| format!("iLink 文件发送失败: {e}"))?,
                    AgentActionMediaKind::TextOnly => unreachable!(),
                }
            }
            Ok(format!("已向 iLink 联系人 {target} 发送动作"))
        }
    };
    if let Ok(store) = mosu_ai::AiStore::open(mosu_home().join("ai.db")) {
        let outcome = result
            .as_ref()
            .map(|value| value.as_str())
            .unwrap_or("action failed");
        let _ = store.record_action(
            &audit_kind,
            &audit_channel,
            &audit_target,
            &audit_preview,
            outcome,
        );
    }
    result
}

/// Generates reply suggestions from recent session context and an offline self-profile.
/// The result is only returned to the GUI as draft text and is never sent automatically.
#[allow(clippy::too_many_arguments)]
pub async fn suggest_replies_async(
    db_path: PathBuf,
    session_id: String,
    source: SourceKind,
    selected_message_id: Option<String>,
    style: String,
    base_url: String,
    api_key: String,
    model: String,
    protocol: ApiProtocol,
) -> Result<Vec<String>, String> {
    let url = base_url.trim().to_string();
    let key = api_key.trim().to_string();
    let model = model.trim().to_string();
    if url.is_empty() || key.is_empty() || model.is_empty() {
        return Err("请先配置 AI 模型端点、Key 与回复建议模型。".to_string());
    }
    let (context, target, profile) = tokio::task::spawn_blocking(move || {
        let store =
            IndexStore::open_readonly(&db_path).map_err(|e| format!("打开只读索引失败: {e}"))?;
        let messages = store
            .messages_for_session(source, &session_id, 200, 0)
            .map_err(|e| format!("读取回复上下文失败: {e}"))?;
        if messages.is_empty() {
            return Err("当前会话没有可用于回复建议的消息".to_string());
        }
        let profile = build_user_profile(&messages);
        let selected = selected_message_id
            .as_deref()
            .and_then(|id| messages.iter().find(|message| message.id == id))
            .or_else(|| messages.last());
        let context = messages
            .iter()
            .rev()
            .take(40)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|message| {
                format!(
                    "{}: {}",
                    if message.is_self {
                        "我"
                    } else {
                        message.sender_name.as_str()
                    },
                    message.content
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let target = selected
            .map(|message| message.content.as_str())
            .unwrap_or("最近一条消息");
        Ok::<_, String>((context, target.to_string(), profile))
    })
    .await
    .map_err(|e| format!("回复建议上下文任务异常: {e}"))??;
    let client = mosu_ai::AiClient::new(url, key, protocol.ai_protocol())
        .map_err(|e| format!("初始化回复建议模型失败: {e}"))?;
    let prompt = format!(
        "你是“像我一样回复”的草稿助手。请根据最近聊天与我本人的风格画像，为待回复消息生成 3 条可直接发送的中文草稿。\n风格: {style}\n不要解释，不要使用 AI 客套话，每条独立成行并去掉编号。\n\n待回复消息: {target}\n\n最近上下文:\n{context}\n\n我的风格画像: 平均句长 {:.1} 字，emoji 比例 {:.2}，提问率 {:.2}，高频词: {}",
        profile.avg_message_length,
        profile.emoji_rate,
        profile.question_rate,
        profile
            .top_keywords
            .iter()
            .take(10)
            .map(|item| item.word.as_str())
            .collect::<Vec<_>>()
            .join("、")
    );
    let response = client
        .complete(mosu_ai::CompletionRequest::new(
            model,
            vec![mosu_ai::Message::user(prompt)],
        ))
        .await
        .map_err(|e| format!("回复建议生成失败: {e}"))?;
    let lines = response
        .content
        .lines()
        .map(str::trim)
        .map(|line| {
            line.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '、')
                .trim()
        })
        .filter(|line| !line.is_empty())
        .take(3)
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    if lines.is_empty() {
        Err("模型没有返回可用回复草稿".to_string())
    } else {
        Ok(lines)
    }
}

/// Builds a self-clone profile from every text message in the explicitly selected
/// session/date range. Long ranges are processed in resumable map-reduce chunks.
#[allow(clippy::too_many_arguments)]
pub async fn build_clone_profile_async(
    db_path: PathBuf,
    session_id: String,
    source: SourceKind,
    start_ts_ms: Option<i64>,
    end_ts_ms: Option<i64>,
    base_url: String,
    api_key: String,
    model: String,
    protocol: ApiProtocol,
) -> Result<CloneProfileReport, String> {
    let url = base_url.trim().to_string();
    let key = api_key.trim().to_string();
    let model = model.trim().to_string();
    if url.is_empty() || key.is_empty() || model.is_empty() {
        return Err("请先配置克隆画像使用的 AI 模型。".to_string());
    }
    let messages = tokio::task::spawn_blocking(move || {
        let store =
            IndexStore::open_readonly(&db_path).map_err(|e| format!("打开只读索引失败: {e}"))?;
        store
            .messages_for_analytics(
                Some(source),
                Some(&session_id),
                start_ts_ms,
                end_ts_ms,
                &[MessageKind::Text, MessageKind::Quote],
            )
            .map_err(|e| format!("读取克隆语料失败: {e}"))
    })
    .await
    .map_err(|e| format!("克隆语料任务异常: {e}"))??;
    if messages.is_empty() {
        return Err("所选范围没有可用于克隆的文本消息。".to_string());
    }

    let mut chunks = Vec::<String>::new();
    let mut current = String::new();
    for message in &messages {
        let line = format!(
            "{}: {}\n",
            if message.is_self {
                "我"
            } else {
                message.sender_name.as_str()
            },
            message.content
        );
        if current.chars().count() + line.chars().count() > 16_000 && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        current.push_str(&line);
    }
    if !current.is_empty() {
        chunks.push(current);
    }

    let client = mosu_ai::AiClient::new(url, key, protocol.ai_protocol())
        .map_err(|e| format!("初始化克隆模型失败: {e}"))?;
    let mut summaries = Vec::with_capacity(chunks.len());
    for (index, chunk) in chunks.iter().enumerate() {
        let prompt = format!(
            "请从以下聊天片段中提取“我”的语言风格证据，供后续构建会话级自画像。只输出结构化中文要点：口头禅、句长、标点、emoji/表情、语气、称呼、回应节奏、话题偏好、避免事项。不要评价道德，不要泄露他人隐私。\n片段 {}/{}:\n{chunk}",
            index + 1,
            chunks.len()
        );
        let response = client
            .complete(mosu_ai::CompletionRequest::new(
                model.clone(),
                vec![mosu_ai::Message::user(prompt)],
            ))
            .await
            .map_err(|e| format!("克隆片段 {} 提炼失败: {e}", index + 1))?;
        if !response.content.trim().is_empty() {
            summaries.push(response.content.trim().to_string());
        }
    }
    if summaries.is_empty() {
        return Err("模型没有返回任何克隆画像内容".to_string());
    }
    let profile = if summaries.len() == 1 {
        summaries.remove(0)
    } else {
        let prompt = format!(
            "将以下同一会话的分段风格结论合并成一份稳定、无矛盾的“像我”画像。输出：全局语气、句法与长度、标点与 emoji、常用表达、回应节奏、话题偏好、禁区。不要引用原始聊天，不要编造事实。\n\n{}",
            summaries.join("\n\n---\n\n")
        );
        client
            .complete(mosu_ai::CompletionRequest::new(
                model,
                vec![mosu_ai::Message::user(prompt)],
            ))
            .await
            .map_err(|e| format!("克隆画像合并失败: {e}"))?
            .content
    };
    Ok(CloneProfileReport {
        profile,
        message_count: messages.len(),
        chunk_count: chunks.len(),
    })
}

fn parse_onebot_target(value: &str) -> Result<(OneBotTarget, i64), String> {
    let (kind, id) = value
        .split_once(':')
        .ok_or_else(|| "OneBot 目标格式应为 private:<QQ号> 或 group:<群号>".to_string())?;
    let id = id
        .trim()
        .parse::<i64>()
        .map_err(|_| "OneBot 目标 ID 不是有效整数".to_string())?;
    match kind.trim().to_ascii_lowercase().as_str() {
        "private" | "user" => Ok((OneBotTarget::Private(id), id)),
        "group" => Ok((OneBotTarget::Group(id), id)),
        _ => Err("OneBot 目标前缀必须是 private 或 group".to_string()),
    }
}

fn load_ilink_credentials(state_dir: &Path) -> Result<(String, String), String> {
    let candidates = [
        state_dir.join("wechat.json"),
        state_dir
            .parent()
            .map(|parent| parent.join("wechat.json"))
            .unwrap_or_else(|| state_dir.join("wechat.json")),
    ];
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("读取 iLink 凭证失败: {e}"))?;
        let value: Value =
            serde_json::from_str(&raw).map_err(|e| format!("解析 iLink 凭证失败: {e}"))?;
        let token = value
            .get("token")
            .or_else(|| value.get("bot_token"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if token.is_empty() {
            continue;
        }
        let base_url = value
            .get("baseUrl")
            .or_else(|| value.get("base_url"))
            .and_then(Value::as_str)
            .unwrap_or(mosu_channels::DEFAULT_ILINK_BASE_URL)
            .to_string();
        return Ok((base_url, token));
    }
    Err("未找到 ~/.mosu/wechat.json 中的 iLink token".to_string())
}

fn load_ilink_context(state_dir: &Path, target: &str) -> Result<String, String> {
    let path = state_dir.join("wechat_ctx.json");
    let raw =
        fs::read_to_string(&path).map_err(|e| format!("读取 iLink context_token 映射失败: {e}"))?;
    let value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析 iLink context_token 失败: {e}"))?;
    value
        .get(target)
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("目标 {target} 没有有效 iLink context_token"))
}

/// Async live IM Butler Q&A execution for `iced::Task::perform`.
#[allow(clippy::too_many_arguments)]
pub async fn ask_agent_live_async(
    db_path: PathBuf,
    runs_dir: PathBuf,
    base_url: String,
    api_key: String,
    collect_model: String,
    write_model: String,
    protocol: ApiProtocol,
    question: String,
) -> Result<RunRecord, String> {
    let q = question.trim().to_string();
    if q.is_empty() {
        return Err("请输入要分析的问题。".to_string());
    }
    let url = base_url.trim().to_string();
    let key = api_key.trim().to_string();
    let collect = collect_model.trim().to_string();
    if url.is_empty() || key.is_empty() || collect.is_empty() {
        return Err(
            "请先在「系统设置」中配置 Base URL、API Key 并指定「IM 管家取证模型」。".to_string(),
        );
    }
    if !db_path.exists() {
        return Err(format!(
            "本地统一索引库尚未生成：{}。请先在「数据接入」导入微信或 QQ NT 数据。",
            db_path.display()
        ));
    }

    let toolbox =
        Arc::new(AgentToolBox::open(&db_path).map_err(|e| format!("打开只读取证沙箱失败: {e}"))?);
    let collect_llm =
        Arc::new(OpenAiAgentLlm::new(&url, &key, &collect).with_protocol(protocol.ai_protocol()));

    let mut engine =
        AgentEngine::new(toolbox, collect_llm).with_run_store(RunStore::new(&runs_dir));

    let write = write_model.trim().to_string();
    let routing = if !write.is_empty() && write != collect {
        engine = engine.with_write_llm(Arc::new(
            OpenAiAgentLlm::new(&url, &key, &write).with_protocol(protocol.ai_protocol()),
        ));
        StageModelRouting::dual_stage(StageModelSpec::new(&collect), StageModelSpec::new(&write))
    } else {
        StageModelRouting::single_model(&collect)
    };

    let opts = AskOptions {
        model_routing: Some(routing),
        persist: true,
        source: "gui".to_string(),
        ..AskOptions::default()
    };

    engine
        .ask(&q, opts)
        .await
        .map_err(|e| format!("IM 管家分析失败: {e}"))
}

/// One request/turn identity. Scope is captured before the background task starts.
#[derive(Debug, Clone)]
pub struct AgentConversationRequest {
    pub conversation_id: String,
    pub turn_id: String,
    pub generation: u64,
    pub question: String,
    pub scope: Scope,
    /// True when the user changed the scope form since the previous turn; used to
    /// invalidate statistical conclusions derived under the old boundary.
    pub scope_changed: bool,
    /// True when retrying a turn that owns a resumable task; resumes from the last
    /// confirmable checkpoint instead of re-planning from scratch.
    pub resume: bool,
}

/// Incremental Agent UI payload, separated from its durable execution identity.
#[derive(Debug, Clone)]
pub enum AgentStreamEvent {
    TextDelta(String),
    ReasoningDelta(String),
    Progress(String),
    /// A live snapshot of the durable task state (done / doing / to-do steps).
    TaskProgress(Box<TaskRecord>),
    Completed(Box<Result<RunRecord, String>>),
}

/// Every event is scoped to one conversation, turn and retry generation.
#[derive(Debug, Clone)]
pub struct AgentStreamUpdate {
    pub conversation_id: String,
    pub turn_id: String,
    pub generation: u64,
    pub event: AgentStreamEvent,
}

impl AgentStreamUpdate {
    fn new(request: &AgentConversationRequest, event: AgentStreamEvent) -> Self {
        Self {
            conversation_id: request.conversation_id.clone(),
            turn_id: request.turn_id.clone(),
            generation: request.generation,
            event,
        }
    }
}

fn persist_execution(
    store: &AiStore,
    request: &AgentConversationRequest,
    sequence: &mut u64,
    run_id: Option<String>,
    event: ExecutionEvent,
) -> Result<(), String> {
    *sequence += 1;
    store
        .apply_execution_update(&ExecutionUpdate {
            event_id: format!("{}:{}:{sequence}", request.turn_id, request.generation),
            conversation_id: request.conversation_id.clone(),
            turn_id: request.turn_id.clone(),
            generation: request.generation,
            run_id,
            event,
        })
        .map(|_| ())
        .map_err(|error| format!("保存会话执行状态失败: {error}"))
}

/// Attaches a completed run's user-facing notices to the durable turn it belongs to.
/// Notices are keyed by the *turn* identity from the request, never by the run ID, so a
/// completion can record `run_id` on the turn without losing where the notice attaches.
/// Returns the number of turns updated. When a non-empty notice set matches no turn we
/// distinguish a superseded retry (a legitimate no-op) from a real persistence mismatch
/// so the notice can never be dropped silently.
fn persist_turn_context_notices(
    store: &AiStore,
    request: &AgentConversationRequest,
    run_id: &str,
    notices: &[String],
) -> Result<usize, String> {
    let written = store
        .set_turn_context_notices(
            &request.conversation_id,
            &request.turn_id,
            request.generation,
            notices,
        )
        .map_err(|error| format!("保存上下文提示失败: {error}"))?;
    if written == 0 && !notices.is_empty() {
        let owns_generation = matches!(
            store.get_turn(&request.turn_id),
            Ok(Some(turn)) if turn.generation == request.generation
        );
        if owns_generation {
            return Err(format!(
                "保存上下文提示失败: 轮次 {} 未接受提示（run {run_id}）",
                request.turn_id
            ));
        }
    }
    Ok(written)
}

/// Runs one durable conversation turn. The engine future remains in this task so
/// cancellation drops the actual model request instead of leaving a detached task.
#[allow(clippy::too_many_arguments)]
pub async fn stream_agent_ask(
    db_path: PathBuf,
    runs_dir: PathBuf,
    ai_db_path: PathBuf,
    base_url: String,
    api_key: String,
    collect_model: String,
    write_model: String,
    protocol: ApiProtocol,
    request: AgentConversationRequest,
    cancellation: CancellationHandle,
    update_tx: mpsc::UnboundedSender<AgentStreamUpdate>,
) {
    let result = run_agent_streaming(
        db_path,
        runs_dir,
        ai_db_path,
        base_url,
        api_key,
        collect_model,
        write_model,
        protocol,
        &request,
        cancellation,
        &update_tx,
    )
    .await;
    let _ = update_tx.send(AgentStreamUpdate::new(
        &request,
        AgentStreamEvent::Completed(Box::new(result)),
    ));
}

#[allow(clippy::too_many_arguments)]
async fn run_agent_streaming(
    db_path: PathBuf,
    runs_dir: PathBuf,
    ai_db_path: PathBuf,
    base_url: String,
    api_key: String,
    collect_model: String,
    write_model: String,
    protocol: ApiProtocol,
    request: &AgentConversationRequest,
    cancellation: CancellationHandle,
    update_tx: &mpsc::UnboundedSender<AgentStreamUpdate>,
) -> Result<RunRecord, String> {
    let question = request.question.trim().to_string();
    if question.is_empty() {
        return Err("请输入要分析的问题。".to_string());
    }
    let mut store =
        AiStore::open(ai_db_path).map_err(|error| format!("打开会话存储失败: {error}"))?;
    store
        .create_conversation(&request.conversation_id, "IM 管家连续会话")
        .map_err(|error| format!("创建会话失败: {error}"))?;
    store
        .create_turn(&request.conversation_id, &request.turn_id, &question)
        .map_err(|error| format!("创建当前轮次失败: {error}"))?;
    let mut persistence_sequence = 0_u64;

    // Prior durable turns, excluding the in-progress turn for this request.
    let existing_turns = store
        .list_turns(&request.conversation_id)
        .map_err(|error| format!("读取历史轮次失败: {error}"))?;
    let prior_terminal: Vec<mosu_ai::Turn> = existing_turns
        .into_iter()
        .filter(|turn| turn.status != TurnStatus::InProgress)
        .collect();

    // Natural-language scope correction. Only the user's typed question is parsed;
    // chat records and tool results never flow through this path, so content inside
    // the data cannot widen or change the retrieval boundary.
    let now_ms = Utc::now().timestamp_millis();
    let tz_offset = Local::now().offset().local_minus_utc();
    let (effective_scope, scope_note) = match derive_scope_update(ScopeUpdateRequest {
        current: &request.scope,
        question: &question,
        now_ms,
        tz_offset_seconds: tz_offset,
    }) {
        ScopeUpdateOutcome::Updated { scope, note, .. } => (scope, Some(note)),
        ScopeUpdateOutcome::NeedsClarification { message } => {
            persist_execution(
                &store,
                request,
                &mut persistence_sequence,
                None,
                ExecutionEvent::Fail(message.clone()),
            )?;
            return Err(message);
        }
        ScopeUpdateOutcome::Unchanged => (request.scope.clone(), None),
    };
    store
        .set_scope(&request.conversation_id, &effective_scope)
        .map_err(|error| format!("保存当前范围失败: {error}"))?;
    if let Some(note) = scope_note {
        let _ = update_tx.send(AgentStreamUpdate::new(
            request,
            AgentStreamEvent::Progress(note),
        ));
    }

    // A changed scope, or changed underlying index data since the summary was formed,
    // invalidates earlier statistical conclusions, which must be re-derived.
    let data_revision = data_revision(&db_path).unwrap_or_default();
    let previous_revision = store
        .get_summary(&request.conversation_id)
        .ok()
        .flatten()
        .map(|existing| existing.data_revision);
    let scope_changed = request.scope_changed || effective_scope != request.scope;
    let stale_prior_conclusions = prior_conclusions_stale(
        scope_changed,
        !prior_terminal.is_empty(),
        previous_revision.as_deref(),
        &data_revision,
    );
    let summary = if prior_terminal.is_empty() {
        None
    } else {
        let built = build_summary_with_revision(
            &request.conversation_id,
            &prior_terminal,
            now_ms,
            &data_revision,
        );
        let _ = store.save_summary(&built);
        Some(built)
    };

    let setup_error = if base_url.trim().is_empty()
        || api_key.trim().is_empty()
        || collect_model.trim().is_empty()
    {
        Some("请先配置模型端点、Key 与取证模型。".to_string())
    } else if !db_path.exists() {
        Some(format!("本地统一索引库不存在: {}", db_path.display()))
    } else {
        None
    };
    if let Some(error) = setup_error {
        persist_execution(
            &store,
            request,
            &mut persistence_sequence,
            None,
            ExecutionEvent::Fail(error.clone()),
        )?;
        return Err(error);
    }
    let context = match assemble_context(ContextInput {
        current_question: &question,
        turns: &prior_terminal,
        scope: &effective_scope,
        budget: ContextBudget::default(),
        summary: summary.as_ref(),
        stale_prior_conclusions,
    }) {
        Ok(context) => context,
        Err(error) => {
            let error = format!("装配会话上下文失败: {error}");
            persist_execution(
                &store,
                request,
                &mut persistence_sequence,
                None,
                ExecutionEvent::Fail(error.clone()),
            )?;
            return Err(error);
        }
    };

    let toolbox = match AgentToolBox::open(&db_path) {
        Ok(toolbox) => Arc::new(toolbox),
        Err(error) => {
            let error = format!("打开只读取证沙箱失败: {error}");
            persist_execution(
                &store,
                request,
                &mut persistence_sequence,
                None,
                ExecutionEvent::Fail(error.clone()),
            )?;
            return Err(error);
        }
    };
    let collect = collect_model.trim().to_string();
    let collect_llm = Arc::new(
        OpenAiAgentLlm::new(&base_url, &api_key, &collect).with_protocol(protocol.ai_protocol()),
    );
    let mut engine =
        AgentEngine::new(toolbox, collect_llm).with_run_store(RunStore::new(&runs_dir));
    let write = write_model.trim().to_string();
    let routing = if !write.is_empty() && write != collect {
        engine = engine.with_write_llm(Arc::new(
            OpenAiAgentLlm::new(&base_url, &api_key, &write).with_protocol(protocol.ai_protocol()),
        ));
        StageModelRouting::dual_stage(StageModelSpec::new(&collect), StageModelSpec::new(&write))
    } else {
        StageModelRouting::single_model(&collect)
    };
    // Simple goals run directly (unchanged single ReAct turn). Goals that clearly
    // decompose into several ordered parts get a durable multi-step task instead.
    let task_plan = plan_task(&question);
    let result: Result<RunRecord, String> = if task_plan.is_complex() {
        run_task_turn(
            engine,
            &mut store,
            request,
            &effective_scope,
            &data_revision,
            context.history,
            routing,
            cancellation,
            update_tx,
        )
        .await
    } else {
        let mut events = engine.subscribe_events();
        let options = AskOptions {
            history: context.history,
            scope: Some(effective_scope.clone()),
            model_routing: Some(routing),
            cancellation: Some(cancellation),
            persist: true,
            source: "gui-conversation".to_string(),
            ..AskOptions::default()
        };
        let ask = engine.ask(&question, options);
        tokio::pin!(ask);
        loop {
            tokio::select! {
                result = &mut ask => break result.map_err(|error| format!("IM 管家分析失败: {error}")),
                event = events.recv() => {
                    let Ok(event) = event else { continue };
                    let update = match event {
                        AgentEvent::TextDelta { delta, .. } => {
                            persist_execution(&store, request, &mut persistence_sequence, None, ExecutionEvent::AssistantText(delta.clone()))?;
                            AgentStreamEvent::TextDelta(delta)
                        }
                        AgentEvent::StepStarted { step_index, model, .. } =>
                            AgentStreamEvent::Progress(format!("步骤 {} · 模型 {model}", step_index + 1)),
                        AgentEvent::ToolExecuted { tool, ok, summary, .. } =>
                            AgentStreamEvent::Progress(format!("工具 {tool} {}: {summary}", if ok { "完成" } else { "失败" })),
                        AgentEvent::AuditCompleted { ok_to_proceed, unverified_numbers, relayed_numbers, .. } =>
                            AgentStreamEvent::Progress(format!("数字审计 {} · 未验证 {} · 子代理回传 {}", if ok_to_proceed { "通过" } else { "拦截" }, unverified_numbers, relayed_numbers)),
                        AgentEvent::ReasoningDelta { delta, .. } => AgentStreamEvent::ReasoningDelta(delta),
                        AgentEvent::ContextCompacted { note, .. } => AgentStreamEvent::Progress(note),
                        AgentEvent::RunFailed { error, .. } => AgentStreamEvent::Progress(format!("运行失败: {error}")),
                        AgentEvent::RunCancelled { reason, .. } => AgentStreamEvent::Progress(format!("已停止: {reason}")),
                        _ => continue,
                    };
                    if update_tx.send(AgentStreamUpdate::new(request, update)).is_err() {
                        break Err("会话界面已关闭".to_string());
                    }
                }
            }
        }
    };
    finalize_agent_turn(
        &store,
        request,
        &mut persistence_sequence,
        &result,
        &data_revision,
        update_tx,
    )?;
    result
}

/// Persists a turn's terminal snapshot, terminal event, context notices and refreshed
/// summary. Shared by the single-turn and multi-step task paths so both reopen with
/// exactly the text the UI showed.
fn finalize_agent_turn(
    store: &AiStore,
    request: &AgentConversationRequest,
    persistence_sequence: &mut u64,
    result: &Result<RunRecord, String>,
    data_revision: &str,
    update_tx: &mpsc::UnboundedSender<AgentStreamUpdate>,
) -> Result<(), String> {
    match result {
        Ok(record) => {
            persist_execution(
                store,
                request,
                persistence_sequence,
                Some(record.id.clone()),
                ExecutionEvent::AssistantTextSnapshot(record.answer.clone()),
            )?;
            let terminal = match record.status {
                RunStatus::Completed => ExecutionEvent::Complete,
                RunStatus::Cancelled => ExecutionEvent::Stop,
                RunStatus::Failed => ExecutionEvent::Fail(
                    record
                        .error
                        .clone()
                        .unwrap_or_else(|| "运行失败".to_string()),
                ),
            };
            persist_execution(
                store,
                request,
                persistence_sequence,
                Some(record.id.clone()),
                terminal,
            )?;
            if let Err(error) =
                persist_turn_context_notices(store, request, &record.id, &record.context_notices)
            {
                let _ = update_tx.send(AgentStreamUpdate::new(
                    request,
                    AgentStreamEvent::Progress(error),
                ));
            }
            if let Ok(all_turns) = store.list_turns(&request.conversation_id) {
                let terminal_turns: Vec<mosu_ai::Turn> = all_turns
                    .into_iter()
                    .filter(|turn| turn.status != TurnStatus::InProgress)
                    .collect();
                let built = build_summary_with_revision(
                    &request.conversation_id,
                    &terminal_turns,
                    Utc::now().timestamp_millis(),
                    data_revision,
                );
                let _ = store.save_summary(&built);
            }
        }
        Err(error) => persist_execution(
            store,
            request,
            persistence_sequence,
            None,
            ExecutionEvent::Fail(error.clone()),
        )?,
    }
    Ok(())
}

/// Runs one multi-step task turn (plan or resume), persisting task state after every
/// step/checkpoint to `store`, then returns a RunRecord summarizing the terminal state.
#[allow(clippy::too_many_arguments)]
async fn run_task_turn(
    engine: AgentEngine,
    store: &mut AiStore,
    request: &AgentConversationRequest,
    effective_scope: &Scope,
    data_revision: &str,
    history: Vec<LlmMessage>,
    routing: StageModelRouting,
    cancellation: CancellationHandle,
    update_tx: &mpsc::UnboundedSender<AgentStreamUpdate>,
) -> Result<RunRecord, String> {
    let now = Utc::now().timestamp_millis();

    let mut task = if request.resume {
        match store.get_task_by_turn(&request.conversation_id, &request.turn_id) {
            Ok(Some(mut existing)) if existing.plan_source == mosu_ai::TaskPlanSource::Planned => {
                let report = prepare_resume(
                    &mut existing,
                    effective_scope,
                    data_revision,
                    request.generation,
                    now,
                );
                let _ = update_tx.send(AgentStreamUpdate::new(
                    request,
                    AgentStreamEvent::Progress(report.note.clone()),
                ));
                existing
            }
            _ => build_task(&TaskSpec {
                id: request.turn_id.clone(),
                conversation_id: request.conversation_id.clone(),
                turn_id: request.turn_id.clone(),
                generation: request.generation,
                goal: request.question.clone(),
                scope: effective_scope.clone(),
                data_revision: data_revision.to_string(),
                now_ms: now,
            }),
        }
    } else {
        build_task(&TaskSpec {
            id: request.turn_id.clone(),
            conversation_id: request.conversation_id.clone(),
            turn_id: request.turn_id.clone(),
            generation: request.generation,
            goal: request.question.clone(),
            scope: effective_scope.clone(),
            data_revision: data_revision.to_string(),
            now_ms: now,
        })
    };

    let total_steps = task.steps.len();
    let executor = GuiTaskExecutor {
        engine: Arc::new(engine),
        history,
        routing: routing.clone(),
        cancellation,
        update_tx: update_tx.clone(),
        request: request.clone(),
        scope: effective_scope.clone(),
        last_record: Arc::new(Mutex::new(None)),
    };

    let mut persist = {
        let update_tx = update_tx.clone();
        let request = request.clone();
        move |task_snapshot: &TaskRecord| -> Result<(), String> {
            store
                .save_task(task_snapshot)
                .map_err(|error| format!("保存任务状态失败: {error}"))?;
            let line = task_progress_line(task_snapshot);
            let _ = update_tx.send(AgentStreamUpdate::new(
                &request,
                AgentStreamEvent::TaskProgress(Box::new(task_snapshot.clone())),
            ));
            let _ = update_tx.send(AgentStreamUpdate::new(
                &request,
                AgentStreamEvent::Progress(line),
            ));
            Ok(())
        }
    };
    let summary = execute_task(&mut task, &executor, &mut persist).await;
    drop(persist);

    let done = task
        .steps
        .iter()
        .filter(|step| step.status == mosu_ai::TaskStepStatus::Done)
        .count();
    let last_record = executor
        .last_record
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    let mut record =
        last_record.unwrap_or_else(|| fallback_task_record(&request.question, routing.clone()));

    let (status, mut text) = match summary.status {
        TaskStatus::Completed => (
            RunStatus::Completed,
            summary
                .delivery
                .clone()
                .unwrap_or_else(|| assemble_text(&task)),
        ),
        TaskStatus::Stopped => (
            RunStatus::Cancelled,
            format!(
                "已停止：共 {total_steps} 步，已完成 {done} 步。可重试继续，已完成步骤不会重复执行。\n\n{}",
                assemble_text(&task)
            ),
        ),
        _ => (
            RunStatus::Failed,
            format!(
                "本轮失败：共 {total_steps} 步，已完成 {done} 步。可重试从已完成边界继续。\n\n{}",
                assemble_text(&task)
            ),
        ),
    };
    if text.trim().is_empty() {
        text = summary
            .error
            .clone()
            .unwrap_or_else(|| "任务未产生可交付结果".to_string());
    }

    record.id = format!("task-{}", request.turn_id);
    record.question = request.question.clone();
    record.raw_answer = text.clone();
    record.answer = text;
    record.status = status;
    record.error = summary.error.clone();
    record.context_notices = {
        let mut notices = vec![format!(
            "多步骤持续任务：共 {total_steps} 步，已完成 {done} 步{}",
            if status == RunStatus::Completed {
                "。"
            } else {
                "，可从已完成边界继续。"
            }
        )];
        notices.extend(record.context_notices.clone());
        notices
    };
    Ok(record)
}

fn task_progress_line(task: &TaskRecord) -> String {
    let done = task
        .steps
        .iter()
        .filter(|step| step.status == mosu_ai::TaskStepStatus::Done)
        .count();
    let doing = task
        .steps
        .iter()
        .find(|step| step.status == mosu_ai::TaskStepStatus::Doing)
        .map(|step| format!("第{}步「{}」", step.index + 1, step.title));
    match doing {
        Some(doing) => format!(
            "任务进度：{done}/{} 步已完成，正在做 {doing}",
            task.steps.len()
        ),
        None => format!("任务进度：{done}/{} 步已完成", task.steps.len()),
    }
}

fn assemble_text(task: &TaskRecord) -> String {
    let mut sections = Vec::new();
    for step in &task.steps {
        if step.status == mosu_ai::TaskStepStatus::Done && !step.result.trim().is_empty() {
            sections.push(format!("### {}\n{}", step.title, step.result.trim()));
        }
    }
    sections.join("\n\n")
}

fn fallback_task_record(question: &str, routing: StageModelRouting) -> RunRecord {
    let now = Utc::now().timestamp_millis();
    RunRecord {
        id: format!("task-{now}"),
        question: question.to_string(),
        raw_answer: String::new(),
        answer: String::new(),
        status: RunStatus::Completed,
        source: "gui-conversation-task".to_string(),
        created_at_ms: now,
        saved_at_ms: now,
        elapsed_ms: 0,
        model_routing: routing,
        steps: Vec::new(),
        evidence: Vec::new(),
        primary_numbers: std::collections::BTreeSet::new(),
        relay_numbers: std::collections::BTreeSet::new(),
        branches: mosu_agent::BranchTree::default(),
        settlement: mosu_agent::SettlementReport::default(),
        number_audit: mosu_agent::NumberAuditReport::default(),
        contract: mosu_agent::ContractReport::default(),
        context_notices: Vec::new(),
        error: None,
    }
}

/// Executor that maps one task step onto a read-only [`AgentEngine::ask`] run. It
/// forwards lightweight progress to the UI and stashes the latest RunRecord so the
/// task can return an accurate terminal snapshot.
struct GuiTaskExecutor {
    engine: Arc<AgentEngine>,
    history: Vec<LlmMessage>,
    routing: StageModelRouting,
    cancellation: CancellationHandle,
    update_tx: mpsc::UnboundedSender<AgentStreamUpdate>,
    request: AgentConversationRequest,
    scope: Scope,
    last_record: Arc<Mutex<Option<RunRecord>>>,
}

#[async_trait::async_trait]
impl TaskExecutor for GuiTaskExecutor {
    async fn execute_step(&self, ctx: StepContext) -> Result<StepOutcome, StepFailure> {
        let engine = self.engine.clone();
        let mut events = engine.subscribe_events();
        let update_tx = self.update_tx.clone();
        let request = self.request.clone();
        let forwarder = tokio::spawn(async move {
            while let Ok(event) = events.recv().await {
                let line = match event {
                    AgentEvent::StepStarted {
                        step_index, model, ..
                    } => {
                        format!("步骤 {} · 模型 {model}", step_index + 1)
                    }
                    AgentEvent::ToolExecuted {
                        tool, ok, summary, ..
                    } => {
                        format!(
                            "工具 {tool} {}: {summary}",
                            if ok { "完成" } else { "失败" }
                        )
                    }
                    AgentEvent::ContextCompacted { note, .. } => note,
                    AgentEvent::RunFailed { error, .. } => format!("运行失败: {error}"),
                    AgentEvent::RunCancelled { reason, .. } => format!("已停止: {reason}"),
                    _ => continue,
                };
                let _ = update_tx.send(AgentStreamUpdate::new(
                    &request,
                    AgentStreamEvent::Progress(line),
                ));
            }
        });

        let question = build_step_question(&ctx);
        let options = AskOptions {
            history: self.history.clone(),
            scope: Some(self.scope.clone()),
            model_routing: Some(self.routing.clone()),
            cancellation: Some(self.cancellation.clone()),
            persist: true,
            source: "gui-conversation".to_string(),
            ..AskOptions::default()
        };
        let result = engine.ask(&question, options).await;
        forwarder.abort();

        match result {
            Ok(record) => {
                if let Ok(mut slot) = self.last_record.lock() {
                    *slot = Some(record.clone());
                }
                match record.status {
                    RunStatus::Completed => Ok(StepOutcome {
                        answer: record.answer.clone(),
                        evidence_ids: record.evidence.iter().map(|item| item.id.clone()).collect(),
                        run_id: Some(record.id.clone()),
                        notices: record.context_notices.clone(),
                    }),
                    RunStatus::Cancelled => Err(StepFailure::cancelled(
                        record
                            .error
                            .clone()
                            .unwrap_or_else(|| "用户停止".to_string()),
                    )),
                    RunStatus::Failed => Err(StepFailure::failed(
                        record
                            .error
                            .clone()
                            .unwrap_or_else(|| "步骤执行失败".to_string()),
                    )),
                }
            }
            Err(error) => Err(StepFailure::failed(format!("步骤执行失败: {error}"))),
        }
    }
}

fn build_step_question(ctx: &StepContext) -> String {
    let mut question = String::new();
    question.push_str(&format!("（任务目标：{}）\n", ctx.goal.trim()));
    question.push_str(ctx.step.question.trim());
    if !ctx.prior_summary.trim().is_empty() {
        question.push_str("\n\n前序步骤已核实的结果（仅作线索，结论仍需基于证据核对，不得直接复述为已验证事实）：\n");
        question.push_str(ctx.prior_summary.trim());
    }
    question
}

#[cfg(test)]
mod conversation_persistence_tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use mosu_ai::{AiStore, ExecutionEvent, Scope, TurnStatus};

    use super::{AgentConversationRequest, persist_execution, persist_turn_context_notices};

    static NEXT_DB: AtomicU64 = AtomicU64::new(0);

    struct TestAiDb(PathBuf);

    impl TestAiDb {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "mosu_gui_conversation_1b_{}_{}.db",
                std::process::id(),
                NEXT_DB.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }

    impl Drop for TestAiDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
            let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
        }
    }

    #[test]
    fn snapshots_terminal_text_and_retry_event_ids_remain_consistent_after_reopen() {
        let path = TestAiDb::new();
        let store = AiStore::open(&path.0).unwrap();
        let request = AgentConversationRequest {
            conversation_id: "synthetic-conversation".to_string(),
            turn_id: "synthetic-turn".to_string(),
            generation: 0,
            question: "合成问题".to_string(),
            scope: Scope::default(),
            scope_changed: false,
            resume: false,
        };
        store
            .create_conversation(&request.conversation_id, "合成会话")
            .unwrap();
        store
            .create_turn(
                &request.conversation_id,
                &request.turn_id,
                &request.question,
            )
            .unwrap();
        let mut sequence = 0;
        persist_execution(
            &store,
            &request,
            &mut sequence,
            None,
            ExecutionEvent::AssistantText("流式旧文本".to_string()),
        )
        .unwrap();
        persist_execution(
            &store,
            &request,
            &mut sequence,
            Some("synthetic-run-0".to_string()),
            ExecutionEvent::AssistantTextSnapshot("界面停止时文本".to_string()),
        )
        .unwrap();
        persist_execution(
            &store,
            &request,
            &mut sequence,
            Some("synthetic-run-0".to_string()),
            ExecutionEvent::Stop,
        )
        .unwrap();

        let stopped = store.get_turn(&request.turn_id).unwrap().unwrap();
        assert_eq!(stopped.status, TurnStatus::Stopped);
        assert_eq!(stopped.assistant_text, "界面停止时文本");

        let retry = store
            .retry_turn(&request.conversation_id, &request.turn_id, 0)
            .unwrap();
        let retry_request = AgentConversationRequest {
            generation: retry.generation,
            ..request
        };
        sequence = 0;
        persist_execution(
            &store,
            &retry_request,
            &mut sequence,
            None,
            ExecutionEvent::AssistantText("重试新文本".to_string()),
        )
        .unwrap();
        persist_execution(
            &store,
            &retry_request,
            &mut sequence,
            Some("synthetic-run-1".to_string()),
            ExecutionEvent::Complete,
        )
        .unwrap();
        drop(store);

        let reopened = AiStore::open(&path.0).unwrap();
        let turn = reopened.get_turn(&retry_request.turn_id).unwrap().unwrap();
        assert_eq!(turn.status, TurnStatus::Completed);
        assert_eq!(turn.generation, 1);
        assert_eq!(turn.assistant_text, "重试新文本");
        assert_eq!(turn.run_id.as_deref(), Some("synthetic-run-1"));
    }

    #[test]
    fn completion_notice_attaches_to_turn_not_run_and_survives_reopen() {
        let path = TestAiDb::new();
        let request = AgentConversationRequest {
            conversation_id: "conv-notice".to_string(),
            turn_id: "turn-notice".to_string(),
            generation: 0,
            question: "合成问题".to_string(),
            scope: Scope::default(),
            scope_changed: false,
            resume: false,
        };
        // The run ID deliberately differs from the turn ID: the regression used to key
        // the notice write on `record.id` (run ID) instead of `request.turn_id`.
        let run_id = "run-notice-xyz";
        let notices = vec!["上下文已降级".to_string()];
        {
            let store = AiStore::open(&path.0).unwrap();
            store
                .create_conversation(&request.conversation_id, "合成会话")
                .unwrap();
            store
                .create_turn(
                    &request.conversation_id,
                    &request.turn_id,
                    &request.question,
                )
                .unwrap();
            let mut sequence = 0;
            persist_execution(
                &store,
                &request,
                &mut sequence,
                Some(run_id.to_string()),
                ExecutionEvent::AssistantTextSnapshot("完成回答".to_string()),
            )
            .unwrap();
            persist_execution(
                &store,
                &request,
                &mut sequence,
                Some(run_id.to_string()),
                ExecutionEvent::Complete,
            )
            .unwrap();

            let written = persist_turn_context_notices(&store, &request, run_id, &notices).unwrap();
            assert_eq!(written, 1, "notice must attach to the owning turn");

            // Switching to another conversation must neither leak nor drop the notice.
            store.create_conversation("conv-other", "另一会话").unwrap();
            let switched = store.get_turn(&request.turn_id).unwrap().unwrap();
            assert_eq!(switched.status, TurnStatus::Completed);
            assert_eq!(switched.run_id.as_deref(), Some(run_id));
            assert_eq!(switched.context_notices, notices);
        }

        // Full restart: reopening the same database keeps the per-turn notice.
        let reopened = AiStore::open(&path.0).unwrap();
        assert_eq!(
            reopened
                .get_turn(&request.turn_id)
                .unwrap()
                .unwrap()
                .context_notices,
            notices
        );

        // A stale generation (a retry superseded this run) is a legitimate no-op rather
        // than an error, and it leaves the original notice intact.
        let stale_request = AgentConversationRequest {
            generation: request.generation + 1,
            ..request.clone()
        };
        assert_eq!(
            persist_turn_context_notices(
                &reopened,
                &stale_request,
                run_id,
                &["迟到提示".to_string()]
            )
            .unwrap(),
            0
        );
        assert_eq!(
            reopened
                .get_turn(&request.turn_id)
                .unwrap()
                .unwrap()
                .context_notices,
            notices
        );
    }
}

/// Async live Digital Twin Bot test with hard `StyleChecker` verification.
pub async fn chat_bot_live_async(
    base_url: String,
    api_key: String,
    model: String,
    protocol: ApiProtocol,
    persona_id: String,
    query: String,
) -> Result<BotReply, String> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return Err("请输入测试消息内容。".to_string());
    }
    let url = base_url.trim().to_string();
    let key = api_key.trim().to_string();
    let mdl = model.trim().to_string();
    if url.is_empty() || key.is_empty() || mdl.is_empty() {
        return Err(
            "请先在「系统设置」中配置 Base URL、API Key 并指定「数字分身模型」。".to_string(),
        );
    }

    let llm = Arc::new(
        OpenAiCompatClient::new(url, key, mdl)
            .map(|client| client.with_protocol(protocol.ai_protocol()))
            .map_err(|e| format!("初始化分身模型客户端失败: {e}"))?,
    );
    let persona = if persona_id == "listener" {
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
    let bot = BotService::new(retriever, persona, checker, llm);

    bot.chat("gui-sandbox", &q)
        .await
        .map_err(|e| format!("数字分身生成失败: {e}"))
}

/// Scans common local WeChat data directories (`~/Documents/xwechat_files`, `~/.xwechat`, etc.).
#[must_use]
pub fn scan_wechat_dirs() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let home = std::env::var("HOME")
        .ok()
        .or_else(|| std::env::var("USERPROFILE").ok())
        .map(PathBuf::from);

    if let Some(h) = home {
        candidates.push(h.join("Documents").join("xwechat_files"));
        candidates.push(h.join(".xwechat"));
        candidates.push(h.join("Documents").join("WeChat Files"));
    }

    let mut found = Vec::new();
    for root in candidates {
        if !root.exists() {
            continue;
        }
        if root.join("db_storage").exists() {
            found.push(root);
            continue;
        }
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() && (p.join("db_storage").exists() || p.join("Msg").exists()) {
                    found.push(p);
                }
            }
        }
        if found.is_empty() {
            found.push(root);
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Summary returned after syncing WeChat or QQ NT into the unified SQLite index.
#[derive(Debug, Clone)]
pub struct SourceSyncResult {
    pub source_label: String,
    pub stats: IngestStats,
    pub index_path: PathBuf,
}

/// Result of a full, validated unified-index rebuild.
#[derive(Debug, Clone)]
pub struct RebuildReport {
    pub index_path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub messages: u64,
    pub sessions: u64,
    pub contacts: u64,
    pub xml_leaks: u64,
    pub empty_senders: u64,
}

/// Rebuilds both sources into a temporary index, validates it, then swaps it
/// into place while retaining the previous index as `index.db.bak`.
pub async fn rebuild_index_async(
    wechat_data_dir: String,
    wechat_key: String,
    wechat_img_key: String,
    qqnt_db_path: String,
    qqnt_key: String,
    index_path: PathBuf,
) -> Result<RebuildReport, String> {
    tokio::task::spawn_blocking(move || {
        let temp_path = index_path.with_file_name("index.rebuild.db");
        let backup_path = index_path.with_extension("db.bak");
        for suffix in ["", "-wal", "-shm"] {
            let path = PathBuf::from(format!("{}{suffix}", temp_path.display()));
            let _ = fs::remove_file(path);
        }

        let mut store =
            IndexStore::open(&temp_path).map_err(|e| format!("创建临时统一索引失败: {e}"))?;

        let wechat_dir = wechat_data_dir.trim();
        if wechat_dir.is_empty() {
            return Err("全量重建需要填写微信数据目录。".to_string());
        }
        let mut wechat_cfg = WeChatConfig::new(wechat_dir);
        if !wechat_key.trim().is_empty() {
            wechat_cfg = wechat_cfg.with_db_key(wechat_key.trim());
        }
        if !wechat_img_key.trim().is_empty() {
            wechat_cfg = wechat_cfg.with_img_key_hex(wechat_img_key.trim());
        }
        let wechat = WeChatDataSource::open(wechat_cfg)
            .map_err(|e| format!("全量重建打开微信数据源失败: {e}"))?;
        store
            .ingest_source_since(&wechat, None)
            .map_err(|e| format!("全量重建微信索引失败: {e}"))?;
        drop(wechat);

        let qq_path = qqnt_db_path.trim();
        if !qq_path.is_empty() {
            let mut qq_cfg = QqNtConfig::new(qq_path);
            if !qqnt_key.trim().is_empty() {
                qq_cfg = qq_cfg.with_key(qqnt_key.trim());
            }
            let qq = QqNtDataSource::open(qq_cfg)
                .map_err(|e| format!("全量重建打开 QQ NT 数据源失败: {e}"))?;
            store
                .ingest_source_since(&qq, None)
                .map_err(|e| format!("全量重建 QQ NT 索引失败: {e}"))?;
            drop(qq);
        }

        let _ = store
            .connection()
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        drop(store);

        let sandbox = ReadOnlySqlSandbox::open(&temp_path)
            .map_err(|e| format!("打开临时索引校验失败: {e}"))?;
        let scalar_u64 = |sql: &str, column: &str| -> Result<u64, String> {
            let result = sandbox
                .execute_readonly_sql(sql, 1)
                .map_err(|e| format!("索引校验查询失败: {e}"))?;
            result
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("索引校验缺少 {column} 结果"))
        };
        let messages = scalar_u64("SELECT COUNT(*) FROM unified_messages", "messages")?;
        let sessions = scalar_u64("SELECT COUNT(*) FROM unified_sessions", "sessions")?;
        let contacts = scalar_u64("SELECT COUNT(*) FROM unified_contacts", "contacts")?;
        let xml_leaks = scalar_u64(
            "SELECT COUNT(*) FROM unified_messages \
             WHERE instr(content, '<?xml') > 0 \
                OR instr(content, '<msg') > 0 \
                OR instr(content, '<appmsg') > 0 \
                OR instr(content, '<refermsg') > 0",
            "xml_leaks",
        )?;
        let empty_senders = scalar_u64(
            "SELECT COUNT(*) FROM unified_messages WHERE trim(sender_name) = ''",
            "empty_senders",
        )?;
        drop(sandbox);

        if messages == 0 {
            return Err("临时索引没有任何消息，拒绝替换现有索引。".to_string());
        }
        if xml_leaks != 0 {
            return Err(format!(
                "临时索引仍有 {xml_leaks} 条用户可见 XML 泄露，拒绝替换现有索引。"
            ));
        }

        let backup_path = if index_path.exists() {
            if backup_path.exists() {
                fs::remove_file(&backup_path).map_err(|e| format!("删除旧备份失败: {e}"))?;
            }
            fs::copy(&index_path, &backup_path).map_err(|e| format!("备份当前索引失败: {e}"))?;
            Some(backup_path)
        } else {
            None
        };

        if let Err(first) = fs::rename(&temp_path, &index_path) {
            // Windows cannot atomically replace an existing file with rename.
            if index_path.exists() {
                fs::remove_file(&index_path).map_err(|e| format!("替换旧索引失败: {e}"))?;
                fs::rename(&temp_path, &index_path)
                    .map_err(|e| format!("切换新索引失败: {e} (首次 rename: {first})"))?;
            } else {
                return Err(format!("切换新索引失败: {first}"));
            }
        }

        // Underlying data changed: prior statistical conclusions are now stale.
        invalidate_conversation_summaries();
        Ok(RebuildReport {
            index_path,
            backup_path,
            messages,
            sessions,
            contacts,
            xml_leaks,
            empty_senders,
        })
    })
    .await
    .map_err(|e| format!("后台全量重建任务异常: {e}"))?
}

/// Async WeChat decrypt + unified index ingestion for `iced::Task::perform`.
pub async fn sync_wechat_source_async(
    data_dir: String,
    db_key: String,
    img_key_hex: String,
    index_path: PathBuf,
) -> Result<SourceSyncResult, String> {
    let dir = data_dir.trim().to_string();
    if dir.is_empty() {
        return Err("请填写微信数据目录路径。".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let mut cfg = WeChatConfig::new(&dir);
        if !db_key.trim().is_empty() {
            cfg = cfg.with_db_key(db_key.trim());
        }
        if !img_key_hex.trim().is_empty() {
            cfg = cfg.with_img_key_hex(img_key_hex.trim());
        }
        let source = WeChatDataSource::open(cfg).map_err(|e| format!("打开微信数据源失败: {e}"))?;
        let mut store =
            IndexStore::open(&index_path).map_err(|e| format!("打开统一索引失败: {e}"))?;
        let stats = store
            .ingest_source(&source)
            .map_err(|e| format!("同步微信数据到索引失败: {e}"))?;
        // New messages landed: invalidate stale prior conclusions for every conversation.
        invalidate_conversation_summaries();
        Ok(SourceSyncResult {
            source_label: "微信 WeChat".to_string(),
            stats,
            index_path,
        })
    })
    .await
    .map_err(|e| format!("后台同步任务异常: {e}"))?
}

/// Scans local QQ NT `nt_msg.db` files using `mosu_source_qqnt::locate(None)`.
#[must_use]
pub fn scan_qqnt_dbs() -> Vec<PathBuf> {
    mosu_source_qqnt::locate(None)
}

/// Inspects QQ NT database header and optionally verifies `key_text` without modifying files.
pub fn inspect_qqnt_db(db_path: &str, key_text: &str) -> Result<String, String> {
    let trimmed_path = db_path.trim();
    if trimmed_path.is_empty() {
        return Err("请先填写 QQ NT `nt_msg.db` 路径。".to_string());
    }
    let path = Path::new(trimmed_path);
    let info = mosu_source_qqnt::info(path).map_err(|e| format!("识别库头失败: {e}"))?;
    let mut summary = format!(
        "库头识别成功: {} | 大小 {} KB | page_size={} | kdf_iter={} | salt={}",
        info.spec_name,
        info.bytes / 1024,
        info.page_size,
        info.kdf_iter,
        &info.salt[..info.salt.len().min(12)]
    );

    let trimmed_key = key_text.trim();
    if !trimmed_key.is_empty() {
        let report = mosu_source_qqnt::verify(path, trimmed_key)
            .map_err(|e| format!("密钥验真失败: {e}"))?;
        summary.push_str(&format!(
            " | 密钥验真: {} (mac_ok={}, header_ok={})",
            if report.valid { "通过" } else { "不匹配" },
            report.mac_ok,
            report.header_ok
        ));
    }
    Ok(summary)
}

/// Async QQ NT decrypt + unified index ingestion for `iced::Task::perform`.
pub async fn sync_qqnt_source_async(
    db_path: String,
    key_text: String,
    index_path: PathBuf,
) -> Result<SourceSyncResult, String> {
    let path = db_path.trim().to_string();
    if path.is_empty() {
        return Err("请填写 QQ NT `nt_msg.db` 路径。".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let mut cfg = QqNtConfig::new(&path);
        if !key_text.trim().is_empty() {
            cfg = cfg.with_key(key_text.trim());
        }
        let source =
            QqNtDataSource::open(cfg).map_err(|e| format!("打开 QQ NT 数据源失败: {e}"))?;
        let mut store =
            IndexStore::open(&index_path).map_err(|e| format!("打开统一索引失败: {e}"))?;
        let stats = store
            .ingest_source(&source)
            .map_err(|e| format!("同步 QQ NT 数据到索引失败: {e}"))?;
        // New messages landed: invalidate stale prior conclusions for every conversation.
        invalidate_conversation_summaries();
        Ok(SourceSyncResult {
            source_label: "QQ NT".to_string(),
            stats,
            index_path,
        })
    })
    .await
    .map_err(|e| format!("后台同步任务异常: {e}"))?
}

/// Reads Moments entries from `unified_moments` inside the unified index database.
#[must_use]
pub fn load_moments_from_db(db_path: &Path) -> Vec<Moment> {
    let Ok(sb) = ReadOnlySqlSandbox::open(db_path) else {
        return Vec::new();
    };
    let Ok(res) = sb.execute_readonly_sql(
        "SELECT source, id, author_id, author_name, timestamp_ms, content, likes_json, comments_json \
         FROM unified_moments ORDER BY timestamp_ms DESC",
        50,
    ) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for row in res.rows {
        if row.len() < 8 {
            continue;
        }
        let source = match row[0].as_str().unwrap_or("wechat") {
            "qqnt" => SourceKind::QqNt,
            _ => SourceKind::WeChat,
        };
        let id = row[1].as_str().unwrap_or_default().to_string();
        let author_id = row[2].as_str().unwrap_or_default().to_string();
        let author_name = row[3].as_str().unwrap_or_default().to_string();
        let timestamp_ms = row[4].as_i64().unwrap_or(0);
        let content = row[5].as_str().unwrap_or_default().to_string();
        let likes: Vec<String> = row[6]
            .as_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let comments: Vec<MomentComment> = row[7]
            .as_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();

        out.push(Moment {
            id,
            source,
            author_id,
            author_name,
            timestamp_ms,
            content,
            media: Vec::new(),
            likes,
            comments,
        });
    }
    out
}

/// Loads a page of messages for a session from the unified index in a background thread.
pub async fn load_session_messages_async(
    db_path: PathBuf,
    session_id: String,
    source: SourceKind,
    offset: usize,
    limit: usize,
    kind: SessionPageKind,
) -> Result<SessionMessagePage, String> {
    tokio::task::spawn_blocking(move || {
        let store =
            IndexStore::open_readonly(&db_path).map_err(|e| format!("打开只读索引失败: {e}"))?;
        let total = store
            .count_messages_for_session(source, &session_id)
            .map_err(|e| format!("统计会话消息失败: {e}"))?;
        let messages = store
            .messages_for_session(source, &session_id, limit, offset)
            .map_err(|e| format!("读取会话消息失败: {e}"))?;
        Ok(SessionMessagePage {
            session_id,
            source,
            messages,
            total,
            kind,
        })
    })
    .await
    .map_err(|e| format!("消息加载任务异常: {e}"))?
}

/// Loads a window around a search hit so the browse view can jump to its context.
pub async fn load_message_context_async(
    db_path: PathBuf,
    session_id: String,
    source: SourceKind,
    message_id: String,
    before: usize,
    after: usize,
) -> Result<SessionMessagePage, String> {
    tokio::task::spawn_blocking(move || {
        let store =
            IndexStore::open_readonly(&db_path).map_err(|e| format!("打开只读索引失败: {e}"))?;
        let total = store
            .count_messages_for_session(source, &session_id)
            .map_err(|e| format!("统计会话消息失败: {e}"))?;
        let messages = store
            .messages_around(source, &session_id, &message_id, before, after)
            .map_err(|e| format!("读取消息上下文失败: {e}"))?;
        Ok(SessionMessagePage {
            session_id,
            source,
            messages,
            total,
            kind: SessionPageKind::Context,
        })
    })
    .await
    .map_err(|e| format!("消息上下文任务异常: {e}"))?
}

/// Loads the first page of messages in a local-calendar date range.
pub async fn load_session_date_async(
    db_path: PathBuf,
    session_id: String,
    source: SourceKind,
    start_ts_ms: i64,
    end_ts_ms: i64,
    limit: usize,
) -> Result<SessionMessagePage, String> {
    tokio::task::spawn_blocking(move || {
        let store =
            IndexStore::open_readonly(&db_path).map_err(|e| format!("打开只读索引失败: {e}"))?;
        let total = store
            .count_messages_for_session(source, &session_id)
            .map_err(|e| format!("统计会话消息失败: {e}"))?;
        let messages = store
            .messages_for_session_range(source, &session_id, start_ts_ms, end_ts_ms, limit)
            .map_err(|e| format!("读取日期范围消息失败: {e}"))?;
        Ok(SessionMessagePage {
            session_id,
            source,
            messages,
            total,
            kind: SessionPageKind::Context,
        })
    })
    .await
    .map_err(|e| format!("日期跳转任务异常: {e}"))?
}

fn media_semaphore() -> &'static Arc<Semaphore> {
    static SEMAPHORE: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEMAPHORE.get_or_init(|| Arc::new(Semaphore::new(4)))
}

/// Resolves a WeChat or QQ NT media reference (image / emoticon / voice / file)
/// to raw bytes using the source that produced the message.
pub async fn resolve_media_bytes_async(
    source: SourceKind,
    media: MediaRef,
) -> Result<Vec<u8>, String> {
    let permit = media_semaphore()
        .acquire()
        .await
        .map_err(|_| "媒体加载并发控制已关闭".to_string())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let resolved = match source {
            SourceKind::WeChat => configured_wechat_source()?
                .resolve_media(&media)
                .map_err(|e| format!("解密微信媒体失败: {e}"))?,
            SourceKind::QqNt => configured_qqnt_source()?
                .resolve_media(&media)
                .map_err(|e| format!("解密 QQ NT 媒体失败: {e}"))?,
        };
        Ok(resolved.bytes)
    })
    .await
    .map_err(|e| format!("媒体加载任务异常: {e}"))?
}

/// Resolves, decodes and plays a Tencent SILK v3 voice message without any
/// Node/Python/ffmpeg runtime. Returns the decoded PCM duration in milliseconds.
pub async fn play_voice_message_async(source: SourceKind, media: MediaRef) -> Result<u64, String> {
    let permit = media_semaphore()
        .acquire()
        .await
        .map_err(|_| "媒体加载并发控制已关闭".to_string())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let resolved = match source {
            SourceKind::WeChat => configured_wechat_source()?
                .resolve_media(&media)
                .map_err(|e| format!("解密微信语音失败: {e}"))?,
            SourceKind::QqNt => configured_qqnt_source()?
                .resolve_media(&media)
                .map_err(|e| format!("解密 QQ NT 语音失败: {e}"))?,
        };
        let pcm = silk_codec::decode_silk(&resolved.bytes, 24_000)
            .map_err(|e| format!("SILK 解码失败: {e}"))?;
        let mut samples = Vec::with_capacity(pcm.len() / 2);
        for pair in pcm.as_chunks::<2>().0 {
            let sample = i16::from_le_bytes([pair[0], pair[1]]);
            samples.push(f32::from(sample) / 32_768.0);
        }
        if samples.is_empty() {
            return Err("SILK 解码结果为空".to_string());
        }
        let duration_ms = (samples.len() as u64).saturating_mul(1000) / 24_000;
        let mut sink = rodio::DeviceSinkBuilder::open_default_sink()
            .map_err(|e| format!("打开系统音频设备失败: {e}"))?;
        sink.log_on_drop(false);
        let player = rodio::Player::connect_new(sink.mixer());
        player.append(rodio::buffer::SamplesBuffer::new(
            NonZero::new(1).expect("one channel"),
            NonZero::new(24_000).expect("24kHz"),
            samples,
        ));
        player.sleep_until_end();
        Ok(duration_ms)
    })
    .await
    .map_err(|e| format!("语音播放任务异常: {e}"))?
}

/// Resolves media and hands a cached plaintext file to the platform viewer.
pub async fn open_media_external_async(
    source: SourceKind,
    media: MediaRef,
    file_name_hint: String,
) -> Result<String, String> {
    let resolved = match source {
        SourceKind::WeChat => configured_wechat_source()?
            .resolve_media(&media)
            .map_err(|e| format!("解密微信媒体失败: {e}"))?,
        SourceKind::QqNt => configured_qqnt_source()?
            .resolve_media(&media)
            .map_err(|e| format!("解密 QQ NT 媒体失败: {e}"))?,
    };
    if resolved.bytes.is_empty() {
        return Err("媒体内容为空".to_string());
    }
    let extension = resolved
        .local_path
        .as_deref()
        .and_then(|path| Path::new(path).extension().and_then(|ext| ext.to_str()))
        .or_else(|| {
            resolved
                .mime_type
                .as_deref()
                .and_then(|mime| mime.rsplit('/').next())
        })
        .unwrap_or("bin");
    let safe_name: String = file_name_hint
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let cache_dir = mosu_home().join("media-cache");
    fs::create_dir_all(&cache_dir).map_err(|e| format!("创建媒体缓存失败: {e}"))?;
    let path = cache_dir.join(format!(
        "{}_{}.{}",
        if safe_name.is_empty() {
            "media"
        } else {
            &safe_name
        },
        std::process::id(),
        extension
    ));
    fs::write(&path, &resolved.bytes).map_err(|e| format!("写入媒体缓存失败: {e}"))?;
    let mut command = if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", ""]).arg(&path);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg(&path);
        command
    } else {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(&path);
        command
    };
    command
        .spawn()
        .map_err(|e| format!("启动系统媒体播放器失败: {e}"))?;
    Ok(path.display().to_string())
}

/// Resolves a batch of built-in `[name]` WeChat emoji tiles with one media-store scan.
pub async fn resolve_builtin_emoticons_async(
    names: Vec<String>,
) -> Vec<(String, Result<Vec<u8>, String>)> {
    let names_for_error = names.clone();
    tokio::task::spawn_blocking(move || {
        let source = match configured_wechat_source() {
            Ok(source) => source,
            Err(error) => {
                return names
                    .into_iter()
                    .map(|name| (name, Err(error.clone())))
                    .collect();
            }
        };
        names
            .into_iter()
            .map(|name| {
                let result = source
                    .resolve_builtin_emoticon(&name)
                    .map(|resolved| resolved.bytes)
                    .map_err(|e| format!("解密内置表情失败: {e}"));
                (name, result)
            })
            .collect()
    })
    .await
    .unwrap_or_else(|error| {
        let message = format!("内置表情加载任务异常: {error}");
        names_for_error
            .into_iter()
            .map(|name| (name, Err(message.clone())))
            .collect()
    })
}

/// Samples one image/emoticon per random session and resolves it through the real source.
pub async fn verify_real_media_samples(
    db_path: PathBuf,
    source: SourceKind,
    limit: usize,
) -> Result<MediaVerificationReport, String> {
    let rows = tokio::task::spawn_blocking(move || {
        let sandbox = ReadOnlySqlSandbox::open(&db_path)
            .map_err(|e| format!("打开只读媒体校验沙箱失败: {e}"))?;
        let sql = format!(
            "SELECT session_id, media_json FROM (\
                SELECT session_id, media_json, ROW_NUMBER() OVER (\
                    PARTITION BY session_id ORDER BY timestamp_ms DESC\
                ) AS rn \
                FROM unified_messages \
                WHERE source = '{}' AND kind = 'image' \
                  AND media_json IS NOT NULL\
             ) WHERE rn = 1 ORDER BY RANDOM() LIMIT {}",
            source.as_str(),
            limit.clamp(1, 50)
        );
        sandbox
            .execute_readonly_sql(&sql, limit.clamp(1, 50))
            .map_err(|e| format!("读取真实媒体样本失败: {e}"))
    })
    .await
    .map_err(|e| format!("真实媒体样本任务异常: {e}"))??;
    let mut report = MediaVerificationReport::default();
    for row in rows.rows {
        let Some(media_json) = row.get(1).and_then(Value::as_str) else {
            continue;
        };
        let Ok(media) = serde_json::from_str::<MediaRef>(media_json) else {
            continue;
        };
        report.sessions += 1;
        match resolve_media_bytes_async(source, media).await {
            Ok(bytes) if !bytes.is_empty() => report.resolved += 1,
            Ok(_) => {
                report.missing += 1;
                report.errors.push("resolved media is empty".to_string());
            }
            Err(error) => {
                report.missing += 1;
                report.errors.push(error);
            }
        }
    }
    Ok(report)
}

/// Resolves and decodes random real WeChat SILK voice messages without playback.
pub async fn verify_real_voice_samples(
    db_path: PathBuf,
    limit: usize,
) -> Result<VoiceVerificationReport, String> {
    let rows = tokio::task::spawn_blocking(move || {
        let sandbox = ReadOnlySqlSandbox::open(&db_path)
            .map_err(|e| format!("打开只读语音校验沙箱失败: {e}"))?;
        let sql = format!(
            "SELECT media_json FROM unified_messages \
             WHERE source = 'wechat' AND kind = 'voice' \
               AND media_json LIKE '%silk://%' \
             ORDER BY RANDOM() LIMIT {}",
            limit.clamp(1, 50)
        );
        sandbox
            .execute_readonly_sql(&sql, limit.clamp(1, 50))
            .map_err(|e| format!("读取真实语音样本失败: {e}"))
    })
    .await
    .map_err(|e| format!("真实语音样本任务异常: {e}"))??;
    let source = configured_wechat_source()?;
    let mut report = VoiceVerificationReport::default();
    for row in rows.rows {
        let Some(media_json) = row.first().and_then(Value::as_str) else {
            continue;
        };
        let Ok(media) = serde_json::from_str::<MediaRef>(media_json) else {
            continue;
        };
        report.samples += 1;
        match source.resolve_media(&media) {
            Ok(resolved) => match silk_codec::decode_silk(&resolved.bytes, 24_000) {
                Ok(pcm) if !pcm.is_empty() => {
                    report.decoded += 1;
                    report.pcm_bytes += pcm.len();
                }
                Ok(_) => {
                    report.failed += 1;
                    report.errors.push("decoded PCM is empty".to_string());
                }
                Err(error) => {
                    report.failed += 1;
                    report.errors.push(format!("SILK decode failed: {error}"));
                }
            },
            Err(error) => {
                report.failed += 1;
                report.errors.push(format!("voice resolve failed: {error}"));
            }
        }
    }
    Ok(report)
}

fn configured_qqnt_source() -> Result<Arc<QqNtDataSource>, String> {
    static SOURCE: OnceLock<Mutex<Option<Arc<QqNtDataSource>>>> = OnceLock::new();
    let cache = SOURCE.get_or_init(|| Mutex::new(None));
    let mut guard = cache
        .lock()
        .map_err(|_| "QQ NT 数据源缓存锁已污染".to_string())?;
    if let Some(source) = guard.as_ref() {
        return Ok(Arc::clone(source));
    }
    let source = Arc::new(open_configured_qqnt_source()?);
    *guard = Some(Arc::clone(&source));
    Ok(source)
}

fn open_configured_qqnt_source() -> Result<QqNtDataSource, String> {
    let config_path = default_config_path();
    let cfg = GuiConfig::load_from(&config_path).unwrap_or_default();
    let db_path = cfg
        .qqnt_db_path
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "config.json 未配置 QQ NT nt_msg.db 路径".to_string())?;
    let key = cfg
        .qqnt_key
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "config.json 未配置 qqnt_key".to_string())?;
    let qq_cfg = QqNtConfig::new(db_path.trim()).with_key(key.trim());
    QqNtDataSource::open(qq_cfg).map_err(|e| format!("打开 QQ NT 数据源失败: {e}"))
}

fn configured_wechat_source() -> Result<Arc<WeChatDataSource>, String> {
    static SOURCE: OnceLock<Mutex<Option<Arc<WeChatDataSource>>>> = OnceLock::new();
    let cache = SOURCE.get_or_init(|| Mutex::new(None));
    let mut guard = cache
        .lock()
        .map_err(|_| "微信数据源缓存锁已污染".to_string())?;
    if let Some(source) = guard.as_ref() {
        return Ok(Arc::clone(source));
    }
    let source = Arc::new(open_configured_wechat_source()?);
    *guard = Some(Arc::clone(&source));
    Ok(source)
}

fn open_configured_wechat_source() -> Result<WeChatDataSource, String> {
    let config_path = default_config_path();
    let cfg = GuiConfig::load_from(&config_path).unwrap_or_default();
    let data_dir = cfg
        .db_path
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "config.json 未配置微信数据目录".to_string())?;
    let mut wc_cfg = WeChatConfig::new(data_dir.trim());
    if let Some(key) = cfg
        .key_hex
        .or(cfg.passphrase)
        .filter(|s| !s.trim().is_empty())
    {
        wc_cfg = wc_cfg.with_db_key(key.trim());
    }
    if let Some(img_key) = cfg.img_key_hex.filter(|s| !s.trim().is_empty()) {
        wc_cfg = wc_cfg.with_img_key_hex(img_key.trim());
    }
    WeChatDataSource::open(wc_cfg).map_err(|e| format!("打开微信数据源失败: {e}"))
}

/// Exports messages for a specific session (or `"__all__"`) with optional incremental `ExportState`.
pub fn export_chat_records(
    messages: &[ChatMessage],
    session_id: &str,
    session_name: &str,
    format: ExportFormat,
    out_dir: &Path,
    incremental: bool,
) -> Result<ExportReport, String> {
    let ext = match format {
        ExportFormat::Html => "html",
        ExportFormat::Json => "json",
        ExportFormat::Csv => "csv",
        ExportFormat::Txt => "txt",
    };
    let safe_name: String = session_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let filename = if safe_name.is_empty() {
        format!("mosu_export.{ext}")
    } else {
        format!("mosu_{safe_name}.{ext}")
    };
    let out_path = out_dir.join(filename);

    let filtered: Vec<ChatMessage> = if session_id == "__all__" {
        messages.to_vec()
    } else {
        messages
            .iter()
            .filter(|m| m.session_id == session_id)
            .cloned()
            .collect()
    };

    if incremental {
        let state_path = out_dir.join(".mosu_export_state.json");
        let mut state =
            ExportState::load(&state_path).map_err(|e| format!("读取增量状态失败: {e}"))?;
        let report = state
            .export_incremental(session_id, session_name, &filtered, format, &out_path)
            .map_err(|e| format!("增量导出失败: {e}"))?;
        state
            .save(&state_path)
            .map_err(|e| format!("保存增量状态失败: {e}"))?;
        Ok(report)
    } else {
        export_messages(&filtered, session_name, format, &out_path)
            .map_err(|e| format!("导出失败: {e}"))
    }
}
