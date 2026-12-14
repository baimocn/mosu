//! Persistent `~/.mosu/config.json` integration, async LLM operations,
//! WeChat / QQ NT source synchronization, Moments loading, and export helpers.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use mosu_agent::{
    AgentEngine, AgentToolBox, ApiProtocol, AskOptions, DetectedModel, OpenAiAgentLlm, RunRecord,
    RunStore, StageModelRouting, StageModelSpec, detect_models_from_endpoint,
};
use mosu_analytics::{ExportFormat, ExportReport, ExportState, export_messages};
use mosu_bot::{
    BotReply, BotService, OpenAiCompatClient, Persona, StyleChecker, StyleRetriever,
    load_corpus_from_str,
};
use mosu_index::{IndexStore, IngestStats, ReadOnlySqlSandbox};
use mosu_model::{
    MediaRef, MediaResolver, Message as ChatMessage, Moment, MomentComment, SourceKind,
};
use mosu_source_qqnt::{QqNtConfig, QqNtDataSource};
use mosu_source_wechat::{WeChatConfig, WeChatDataSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Semaphore;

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detected_models: Vec<DetectedModel>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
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
    pub dispatch_token: Option<String>,

    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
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

/// Async live IM Butler Q&A execution for `iced::Task::perform`.
pub async fn ask_agent_live_async(
    db_path: PathBuf,
    runs_dir: PathBuf,
    base_url: String,
    api_key: String,
    collect_model: String,
    write_model: String,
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
    let collect_llm = Arc::new(OpenAiAgentLlm::new(&url, &key, &collect));

    let mut engine =
        AgentEngine::new(toolbox, collect_llm).with_run_store(RunStore::new(&runs_dir));

    let write = write_model.trim().to_string();
    let routing = if !write.is_empty() && write != collect {
        engine = engine.with_write_llm(Arc::new(OpenAiAgentLlm::new(&url, &key, &write)));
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

/// Async live Digital Twin Bot test with hard `StyleChecker` verification.
pub async fn chat_bot_live_async(
    base_url: String,
    api_key: String,
    model: String,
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

fn media_semaphore() -> &'static Arc<Semaphore> {
    static SEMAPHORE: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEMAPHORE.get_or_init(|| Arc::new(Semaphore::new(4)))
}

/// Resolves a WeChat or QQ NT media reference (image / emoticon / voice / file)
/// to raw bytes using the source that produced the message.
pub async fn resolve_media_bytes_async(source: SourceKind, media: MediaRef) -> Result<Vec<u8>, String> {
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
