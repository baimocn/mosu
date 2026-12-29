//! Read-only startup data, separate from explicit search and analysis.
use std::path::Path;

use mosu_agent::{RunStore, RunSummary};
use mosu_analytics::AnalyticsEngine;
use mosu_index::{IndexStore, ReadOnlySqlSandbox, SourceFreshness};
use mosu_model::{Message as ChatMessage, SearchQuery, Session, SessionKind, SourceKind};
use serde::{Deserialize, Serialize};

use crate::backend::{self, AnalyticsSnapshot, MomentPage};
use crate::samples::build_sample_snapshot;

/// Startup snapshot returned to desktop frontends.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedSnapshot {
    pub using_demo_fallback: bool,
    pub report: AnalyticsSnapshot,
    pub sessions: Vec<Session>,
    pub all_messages: Vec<ChatMessage>,
    pub moments: MomentPage,
    pub run_summaries: Vec<RunSummary>,
    pub freshness: Vec<SourceFreshness>,
}

impl LoadedSnapshot {
    #[must_use]
    pub fn unavailable() -> Self {
        Self {
            using_demo_fallback: false,
            report: backend::analyze_messages(&[]),
            sessions: Vec::new(),
            all_messages: Vec::new(),
            moments: MomentPage::default(),
            run_summaries: Vec::new(),
            freshness: Vec::new(),
        }
    }
}

pub fn load_snapshot(
    db_path: &Path,
    runs_dir: &Path,
    require_index: bool,
) -> Result<LoadedSnapshot, String> {
    let mut snapshot = if db_path
        .try_exists()
        .map_err(|e| format!("无法检查索引路径。{e}"))?
    {
        read_index(db_path)?
    } else if require_index {
        return Err("找不到索引文件，请检查数据目录后重试。".into());
    } else {
        build_sample_snapshot()
    };
    snapshot.run_summaries = RunStore::new(runs_dir).list(20).unwrap_or_default();
    Ok(snapshot)
}

fn read_index(db_path: &Path) -> Result<LoadedSnapshot, String> {
    let sandbox = ReadOnlySqlSandbox::open(db_path).map_err(|e| format!("无法打开索引。{e}"))?;
    let has_timeline = sandbox
        .describe_schema()
        .tables
        .iter()
        .any(|t| t.name == "unified_moments");
    let engine = AnalyticsEngine::new(sandbox);
    let overview = engine
        .overview(None)
        .map_err(|e| format!("读取索引概览失败。{e}"))?;
    let moments = if has_timeline {
        backend::read_moments_page(db_path, 0)?
    } else {
        MomentPage::default()
    };
    let freshness = IndexStore::open_readonly(db_path)
        .and_then(|s| s.source_freshness())
        .unwrap_or_default();
    if overview.total_messages == 0 && overview.total_sessions == 0 && moments.items.is_empty() {
        let mut sample = build_sample_snapshot();
        if !freshness.is_empty() {
            sample.freshness = freshness;
        }
        return Ok(sample);
    }
    let (sessions, all_messages) = load_sessions_and_messages_from_db(db_path)?;
    let mut report = backend::analyze_messages(&all_messages);
    report.overview = overview;
    report.top_sessions = engine
        .top_sessions(20, None)
        .map_err(|e| format!("读取会话排名失败。{e}"))?;
    report.time_distribution = engine
        .time_distribution(None, None)
        .map_err(|e| format!("读取时间分布失败。{e}"))?;
    report.top_keywords = engine
        .top_keywords(None, 16)
        .map_err(|e| format!("读取关键词失败。{e}"))?;
    Ok(LoadedSnapshot {
        using_demo_fallback: false,
        report,
        sessions,
        all_messages,
        moments,
        run_summaries: Vec::new(),
        freshness,
    })
}

/// Lightweight hot-reload payload pushed after incremental live sync without recomputing
/// full-archive analytics (keywords / time distribution / top sessions).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightweightSyncUpdate {
    pub sessions: Vec<Session>,
    pub freshness: Vec<SourceFreshness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moments: Option<MomentPage>,
}

/// Fast read-only query (<3 ms) returning updated sessions, per-source freshness, and
/// optionally the first page of Moments so live sync updates the UI without scanning
/// hundreds of thousands of messages for analytics.
pub fn load_lightweight_sessions_update(
    db_path: &Path,
    include_moments: bool,
) -> Result<LightweightSyncUpdate, String> {
    let sessions = load_sessions_only(db_path)?;
    let freshness = IndexStore::open_readonly(db_path)
        .and_then(|s| s.source_freshness())
        .unwrap_or_default();
    let moments = if include_moments {
        backend::read_moments_page(db_path, 0).ok()
    } else {
        None
    };
    Ok(LightweightSyncUpdate {
        sessions,
        freshness,
        moments,
    })
}

fn load_sessions_only(db_path: &Path) -> Result<Vec<Session>, String> {
    let store = IndexStore::open_readonly(db_path).map_err(|e| format!("读取索引失败。{e}"))?;
    let mut stmt = store
        .connection()
        .prepare(
            "SELECT id, source, kind, title, last_message_ts_ms, last_message_preview, message_count, unread_count, is_pinned, is_muted \
             FROM unified_sessions ORDER BY COALESCE(last_message_ts_ms, 0) DESC, source, id",
        )
        .map_err(|e| format!("读取会话目录失败。{e}"))?;
    let rows = stmt
        .query_map([], |row| {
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
        })
        .map_err(|e| format!("查询会话失败。{e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("解析会话失败。{e}"))
}

fn load_sessions_and_messages_from_db(
    db_path: &Path,
) -> Result<(Vec<Session>, Vec<ChatMessage>), String> {
    let sessions = load_sessions_only(db_path)?;
    let store = IndexStore::open_readonly(db_path).map_err(|e| format!("读取索引失败。{e}"))?;
    let mut query = SearchQuery::new("");
    query.limit = 500;
    let mut messages = store
        .search(&query)
        .map(|res| res.hits.into_iter().map(|h| h.message).collect::<Vec<_>>())
        .map_err(|e| format!("读取消息预览失败。{e}"))?;
    messages.sort_by_key(|m| m.timestamp_ms);
    Ok((sessions, messages))
}
