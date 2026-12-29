//! Per-session attachment manifest, local verification, same-name disambiguation,
//! and two-step safe copy without overwriting existing files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use md5::{Digest, Md5};
use mosu_index::IndexStore;
use mosu_model::{MediaKind, Message as ChatMessage, MessageKind, Session, SourceKind};
use mosu_source_wechat::{FileMatchResult, MediaStore};
use serde::{Deserialize, Serialize};

use crate::backend;
use crate::services::Archive;

/// Logical attachment kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentCategory {
    File,
    Image,
    Video,
    Link,
    Uncertain,
}

/// Verification status of an attachment against local storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentStatus {
    /// Verified unique local file ready to preview or copy.
    Verified,
    /// Metadata present in chat, but local file is not present/downloaded.
    PendingDownload,
    /// External URL / shared link rather than a local binary file.
    Link,
    /// Ambiguous match (e.g. multiple same-named files across months or metadata mismatch).
    Uncertain,
}

/// Direction filter for attachment queries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentDirection {
    #[default]
    All,
    SelfOnly,
    OtherOnly,
}

/// Query filters shared by the Attachment Organizer UI and IM Butler flows.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AttachmentQuery {
    #[serde(default)]
    pub source: Option<SourceKind>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub start_ts_ms: Option<i64>,
    #[serde(default)]
    pub end_ts_ms: Option<i64>,
    #[serde(default)]
    pub direction: AttachmentDirection,
    #[serde(default)]
    pub category: Option<AttachmentCategory>,
    #[serde(default)]
    pub status: Option<AttachmentStatus>,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// One classified attachment or link entry bound back to its original chat message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentEntry {
    pub entry_id: String,
    pub source: SourceKind,
    pub session_id: String,
    pub session_title: String,
    pub message_id: String,
    pub timestamp_ms: i64,
    pub sender_name: String,
    pub is_self: bool,
    pub category: AttachmentCategory,
    pub status: AttachmentStatus,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md5: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    #[serde(default)]
    pub candidate_paths: Vec<String>,
    pub disambiguated_filename: String,
    pub content_preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_reason: Option<String>,
}

/// Counts grouped by verification status.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentManifestSummary {
    pub total: usize,
    pub verified: usize,
    pub pending_download: usize,
    pub links: usize,
    pub uncertain: usize,
}

/// Result returned by [`query_attachments_async`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AttachmentManifest {
    pub summary: AttachmentManifestSummary,
    pub items: Vec<AttachmentEntry>,
}

/// Preview entry shown in the explicit confirmation dialog before copying to disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyPlanItem {
    pub entry_id: String,
    pub source_name: String,
    pub status: AttachmentStatus,
    pub will_copy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<String>,
}

/// Complete dry-run plan shown to the user before touching the target folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyPlanPreview {
    pub target_dir: String,
    pub total_selected: usize,
    pub copyable_count: usize,
    pub skipped_count: usize,
    pub items: Vec<CopyPlanItem>,
}

/// Execution receipt after user-confirmed non-destructive copy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyExecutionReport {
    pub target_dir: String,
    pub copied_count: usize,
    pub skipped_existing_count: usize,
    pub skipped_unavailable_count: usize,
    pub errors: Vec<String>,
    pub copied_paths: Vec<String>,
}

/// Queries attachment entries from an archive (real index or sample fallback) and verifies
/// local files against configured WeChat / QQ NT storage without ever mutating source data.
pub async fn query_attachments_async(
    archive: Archive,
    sessions: Vec<Session>,
    query: AttachmentQuery,
) -> Result<AttachmentManifest, String> {
    tokio::task::spawn_blocking(move || {
        let wechat_store = backend::configured_wechat_user_dir()
            .filter(|dir| dir.is_dir())
            .map(|dir| MediaStore::scan(&dir));
        query_attachments_sync(&archive, &sessions, &query, wechat_store.as_ref())
    })
    .await
    .map_err(|e| format!("附件查询任务中断：{e}"))?
}

/// Synchronous attachment classification core (also directly testable with synthetic stores).
pub fn query_attachments_sync(
    archive: &Archive,
    sessions: &[Session],
    query: &AttachmentQuery,
    wechat_store: Option<&MediaStore>,
) -> Result<AttachmentManifest, String> {
    let limit = query.limit.unwrap_or(300).clamp(1, 2000);
    let is_self_filter = match query.direction {
        AttachmentDirection::All => None,
        AttachmentDirection::SelfOnly => Some(true),
        AttachmentDirection::OtherOnly => Some(false),
    };

    let raw_messages: Vec<ChatMessage> = match archive {
        Archive::Index(path) => {
            let store =
                IndexStore::open_readonly(path).map_err(|e| format!("打开只读索引失败：{e}"))?;
            store
                .list_attachment_messages(
                    query.source,
                    query.session_id.as_deref(),
                    query.start_ts_ms,
                    query.end_ts_ms,
                    is_self_filter,
                    query.keyword.as_deref(),
                    limit,
                )
                .map_err(|e| format!("查询附件记录失败：{e}"))?
        }
        Archive::Sample(messages) => {
            let kw_lower = query
                .keyword
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase);
            let mut list: Vec<ChatMessage> = messages
                .iter()
                .filter(|m| is_attachment_candidate(m))
                .filter(|m| query.source.is_none_or(|s| m.source == s))
                .filter(|m| {
                    query
                        .session_id
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .is_none_or(|sid| m.session_id == sid)
                })
                .filter(|m| query.start_ts_ms.is_none_or(|ts| m.timestamp_ms >= ts))
                .filter(|m| query.end_ts_ms.is_none_or(|ts| m.timestamp_ms <= ts))
                .filter(|m| is_self_filter.is_none_or(|flag| m.is_self == flag))
                .filter(|m| {
                    kw_lower.as_deref().is_none_or(|kw| {
                        m.content.to_lowercase().contains(kw)
                            || m.media
                                .as_ref()
                                .and_then(|mr| mr.local_path.as_deref())
                                .is_some_and(|p| p.to_lowercase().contains(kw))
                    })
                })
                .cloned()
                .collect();
            list.sort_by(|a, b| {
                b.timestamp_ms
                    .cmp(&a.timestamp_ms)
                    .then_with(|| b.id.cmp(&a.id))
            });
            list.truncate(limit);
            list
        }
    };

    let session_titles: HashMap<(SourceKind, &str), &str> = sessions
        .iter()
        .map(|s| ((s.source, s.id.as_str()), s.title.as_str()))
        .collect();

    let mut entries = Vec::with_capacity(raw_messages.len());
    for msg in &raw_messages {
        let Some(entry) = classify_message(msg, &session_titles, wechat_store) else {
            continue;
        };
        if let Some(cat) = query.category
            && entry.category != cat
        {
            continue;
        }
        if let Some(st) = query.status
            && entry.status != st
        {
            continue;
        }
        entries.push(entry);
    }

    assign_disambiguated_filenames(&mut entries);

    let mut summary = AttachmentManifestSummary {
        total: entries.len(),
        ..AttachmentManifestSummary::default()
    };
    for item in &entries {
        match item.status {
            AttachmentStatus::Verified => summary.verified += 1,
            AttachmentStatus::PendingDownload => summary.pending_download += 1,
            AttachmentStatus::Link => summary.links += 1,
            AttachmentStatus::Uncertain => summary.uncertain += 1,
        }
    }

    Ok(AttachmentManifest {
        summary,
        items: entries,
    })
}

/// Computes an exact dry-run preview of copying `entries` into `target_dir` without modifying disk.
#[must_use]
pub fn preview_attachment_copy(entries: &[AttachmentEntry], target_dir: &Path) -> CopyPlanPreview {
    let mut used_targets: HashSet<PathBuf> = HashSet::new();
    let mut items = Vec::with_capacity(entries.len());
    let mut copyable_count = 0usize;
    let mut skipped_count = 0usize;

    for entry in entries {
        if entry.status != AttachmentStatus::Verified {
            skipped_count += 1;
            let reason = match entry.status {
                AttachmentStatus::PendingDownload => "本机尚未下载该文件，已跳过",
                AttachmentStatus::Link => "该条目为网页链接，不包含本地实体文件",
                AttachmentStatus::Uncertain => entry
                    .status_reason
                    .as_deref()
                    .unwrap_or("存在同名冲突或不确定匹配，已跳过以防误选"),
                AttachmentStatus::Verified => "",
            };
            items.push(CopyPlanItem {
                entry_id: entry.entry_id.clone(),
                source_name: entry.name.clone(),
                status: entry.status,
                will_copy: false,
                source_path: entry.local_path.clone(),
                target_path: None,
                skip_reason: Some(reason.to_string()),
            });
            continue;
        }

        let Some(src_str) = entry.local_path.as_deref() else {
            skipped_count += 1;
            items.push(CopyPlanItem {
                entry_id: entry.entry_id.clone(),
                source_name: entry.name.clone(),
                status: AttachmentStatus::PendingDownload,
                will_copy: false,
                source_path: None,
                target_path: None,
                skip_reason: Some("缺少本地源文件路径".to_string()),
            });
            continue;
        };

        let src_path = Path::new(src_str);
        if !src_path.is_file() {
            skipped_count += 1;
            items.push(CopyPlanItem {
                entry_id: entry.entry_id.clone(),
                source_name: entry.name.clone(),
                status: AttachmentStatus::PendingDownload,
                will_copy: false,
                source_path: Some(src_str.to_string()),
                target_path: None,
                skip_reason: Some("源文件已不存在或无法读取".to_string()),
            });
            continue;
        }

        let safe_name = sanitize_filename(&entry.disambiguated_filename);
        let candidate = target_dir.join(safe_name);
        let final_target = ensure_non_clobbering_target(&candidate, src_path, &used_targets);
        match final_target {
            TargetResolution::AlreadyIdentical(existing) => {
                skipped_count += 1;
                items.push(CopyPlanItem {
                    entry_id: entry.entry_id.clone(),
                    source_name: entry.name.clone(),
                    status: entry.status,
                    will_copy: false,
                    source_path: Some(src_str.to_string()),
                    target_path: Some(existing.display().to_string()),
                    skip_reason: Some("目标目录已存在同内容文件，重复运行不覆盖原件".to_string()),
                });
            }
            TargetResolution::CopyTo(dest) => {
                used_targets.insert(dest.clone());
                copyable_count += 1;
                items.push(CopyPlanItem {
                    entry_id: entry.entry_id.clone(),
                    source_name: entry.name.clone(),
                    status: entry.status,
                    will_copy: true,
                    source_path: Some(src_str.to_string()),
                    target_path: Some(dest.display().to_string()),
                    skip_reason: None,
                });
            }
        }
    }

    CopyPlanPreview {
        target_dir: target_dir.display().to_string(),
        total_selected: entries.len(),
        copyable_count,
        skipped_count,
        items,
    }
}

/// Executes a non-destructive copy of `entries` into `target_dir`. Never overwrites existing files.
pub fn execute_attachment_copy(
    entries: &[AttachmentEntry],
    target_dir: &Path,
) -> Result<CopyExecutionReport, String> {
    fs::create_dir_all(target_dir).map_err(|e| format!("创建目标整理目录失败：{e}"))?;
    let plan = preview_attachment_copy(entries, target_dir);

    let mut copied_count = 0usize;
    let mut skipped_existing_count = 0usize;
    let mut skipped_unavailable_count = 0usize;
    let mut errors = Vec::new();
    let mut copied_paths = Vec::new();

    for item in plan.items {
        if !item.will_copy {
            if item
                .skip_reason
                .as_deref()
                .is_some_and(|r| r.contains("已存在同内容文件"))
            {
                skipped_existing_count += 1;
            } else {
                skipped_unavailable_count += 1;
            }
            continue;
        }
        let (Some(src), Some(dst)) = (item.source_path.as_deref(), item.target_path.as_deref())
        else {
            skipped_unavailable_count += 1;
            continue;
        };
        let dst_path = Path::new(dst);
        if dst_path.exists() {
            // Race guard: never overwrite an existing file.
            skipped_existing_count += 1;
            continue;
        }
        match fs::copy(src, dst_path) {
            Ok(_) => {
                copied_count += 1;
                copied_paths.push(dst.to_string());
            }
            Err(e) => {
                errors.push(format!("复制 `{}` 失败：{e}", item.source_name));
            }
        }
    }

    Ok(CopyExecutionReport {
        target_dir: target_dir.display().to_string(),
        copied_count,
        skipped_existing_count,
        skipped_unavailable_count,
        errors,
        copied_paths,
    })
}

fn is_attachment_candidate(m: &ChatMessage) -> bool {
    matches!(
        m.kind,
        MessageKind::File | MessageKind::Image | MessageKind::Video
    ) || m.content.starts_with("[文件]")
        || m.content.starts_with("[链接]")
        || m.content.contains("http://")
        || m.content.contains("https://")
        || m.media.as_ref().is_some_and(|mr| {
            matches!(
                mr.kind,
                MediaKind::File | MediaKind::Image | MediaKind::Video
            )
        })
}

fn classify_message(
    msg: &ChatMessage,
    session_titles: &HashMap<(SourceKind, &str), &str>,
    wechat_store: Option<&MediaStore>,
) -> Option<AttachmentEntry> {
    let url = extract_first_url(&msg.content);
    let category = match msg.kind {
        MessageKind::File => AttachmentCategory::File,
        MessageKind::Image => AttachmentCategory::Image,
        MessageKind::Video => AttachmentCategory::Video,
        _ if msg.content.starts_with("[文件]") => AttachmentCategory::File,
        _ if url.is_some() || msg.content.starts_with("[链接]") => AttachmentCategory::Link,
        _ if msg
            .media
            .as_ref()
            .is_some_and(|m| m.kind == MediaKind::File) =>
        {
            AttachmentCategory::File
        }
        _ => return None,
    };

    let session_title = session_titles
        .get(&(msg.source, msg.session_id.as_str()))
        .copied()
        .unwrap_or(&msg.session_id)
        .to_string();

    let raw_name = msg
        .media
        .as_ref()
        .and_then(|m| m.local_path.as_deref())
        .map(|p| {
            Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(p)
                .to_string()
        })
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            msg.content
                .strip_prefix("[文件]")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            msg.content
                .strip_prefix("[链接]")
                .and_then(|s| s.lines().next())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            if category == AttachmentCategory::Image {
                let id = msg
                    .media
                    .as_ref()
                    .and_then(|m| m.md5.as_deref())
                    .unwrap_or(&msg.id);
                Some(format!("image_{id}.jpg"))
            } else if category == AttachmentCategory::Video {
                let id = msg
                    .media
                    .as_ref()
                    .and_then(|m| m.md5.as_deref())
                    .unwrap_or(&msg.id);
                Some(format!("video_{id}.mp4"))
            } else {
                url.clone()
            }
        })
        .unwrap_or_else(|| "未命名附件".to_string());

    let size_bytes = msg.media.as_ref().and_then(|m| m.size_bytes);
    let md5 = msg.media.as_ref().and_then(|m| m.md5.clone());

    let (status, local_path, candidate_paths, status_reason) = match category {
        AttachmentCategory::Link => (
            AttachmentStatus::Link,
            None,
            Vec::new(),
            Some("外部网页或在线文档链接".to_string()),
        ),
        AttachmentCategory::File => {
            verify_file_attachment(msg, &raw_name, size_bytes, md5.as_deref(), wechat_store)
        }
        AttachmentCategory::Image => verify_image_or_video(msg, wechat_store, true),
        AttachmentCategory::Video => verify_image_or_video(msg, wechat_store, false),
        AttachmentCategory::Uncertain => (
            AttachmentStatus::Uncertain,
            None,
            Vec::new(),
            Some("附件元数据不完整".to_string()),
        ),
    };

    Some(AttachmentEntry {
        entry_id: format!("{}:{}:{}", msg.source.as_str(), msg.session_id, msg.id),
        source: msg.source,
        session_id: msg.session_id.clone(),
        session_title,
        message_id: msg.id.clone(),
        timestamp_ms: msg.timestamp_ms,
        sender_name: if msg.is_self {
            "我".to_string()
        } else {
            msg.sender_name.clone()
        },
        is_self: msg.is_self,
        category,
        status,
        name: raw_name,
        size_bytes,
        md5,
        url,
        local_path,
        candidate_paths,
        disambiguated_filename: String::new(),
        content_preview: msg.content.chars().take(160).collect(),
        status_reason,
    })
}

fn verify_file_attachment(
    msg: &ChatMessage,
    filename: &str,
    size_bytes: Option<u64>,
    md5: Option<&str>,
    wechat_store: Option<&MediaStore>,
) -> (
    AttachmentStatus,
    Option<String>,
    Vec<String>,
    Option<String>,
) {
    // 1. Direct absolute path already on disk (common for QQ NT or pre-resolved files).
    if let Some(raw_path) = msg.media.as_ref().and_then(|m| m.local_path.as_deref()) {
        let p = Path::new(raw_path);
        if p.is_absolute() && p.is_file() {
            return (
                AttachmentStatus::Verified,
                Some(p.display().to_string()),
                vec![p.display().to_string()],
                None,
            );
        }
    }

    // 2. WeChat MediaStore multi-month disambiguation.
    if msg.source == SourceKind::WeChat
        && let Some(store) = wechat_store
    {
        return match store.match_file(filename, size_bytes, md5, Some(msg.timestamp_ms)) {
            FileMatchResult::Verified(path) => (
                AttachmentStatus::Verified,
                Some(path.display().to_string()),
                vec![path.display().to_string()],
                None,
            ),
            FileMatchResult::Ambiguous(paths) => (
                AttachmentStatus::Uncertain,
                None,
                paths.iter().map(|p| p.display().to_string()).collect(),
                Some(format!(
                    "发现 {} 个同名候选文件或校验不一致，需人工核对，避免误选",
                    paths.len()
                )),
            ),
            FileMatchResult::Missing => (
                AttachmentStatus::PendingDownload,
                None,
                Vec::new(),
                Some("仅存在文件名记录，本机微信目录中未找到已下载文件".to_string()),
            ),
        };
    }

    (
        AttachmentStatus::PendingDownload,
        None,
        Vec::new(),
        Some("本机未检测到可用源文件（可能未下载或未配置数据目录）".to_string()),
    )
}

fn verify_image_or_video(
    msg: &ChatMessage,
    wechat_store: Option<&MediaStore>,
    is_image: bool,
) -> (
    AttachmentStatus,
    Option<String>,
    Vec<String>,
    Option<String>,
) {
    if let Some(raw_path) = msg.media.as_ref().and_then(|m| m.local_path.as_deref()) {
        let p = Path::new(raw_path);
        if p.is_absolute() && p.is_file() {
            return (
                AttachmentStatus::Verified,
                Some(p.display().to_string()),
                vec![p.display().to_string()],
                None,
            );
        }
    }
    if msg.source == SourceKind::WeChat
        && let Some(store) = wechat_store
        && let Some(md5) = msg.media.as_ref().and_then(|m| m.md5.as_deref())
    {
        if !is_image
            && let Some(path) = store.get_video(md5)
            && path.is_file()
        {
            return (
                AttachmentStatus::Verified,
                Some(path.display().to_string()),
                vec![path.display().to_string()],
                None,
            );
        }
        if is_image && store.get_image(md5, true, None).is_some() {
            return (
                AttachmentStatus::Verified,
                None,
                Vec::new(),
                Some("加密缓存图片（可在聊天灯箱内查看）".to_string()),
            );
        }
    }
    (
        AttachmentStatus::PendingDownload,
        None,
        Vec::new(),
        Some("媒体缓存未在本地找到".to_string()),
    )
}

fn assign_disambiguated_filenames(entries: &mut [AttachmentEntry]) {
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for entry in entries.iter() {
        let sanitized = sanitize_filename(&entry.name);
        *name_counts.entry(sanitized.to_lowercase()).or_insert(0) += 1;
    }

    for entry in entries.iter_mut() {
        let sanitized = sanitize_filename(&entry.name);
        let duplicate = name_counts
            .get(&sanitized.to_lowercase())
            .copied()
            .unwrap_or(0)
            > 1;
        if !duplicate {
            entry.disambiguated_filename = sanitized;
            continue;
        }
        let date_tag = Local
            .timestamp_millis_opt(entry.timestamp_ms)
            .single()
            .map_or_else(
                || "undated".to_string(),
                |dt| dt.format("%Y%m%d").to_string(),
            );
        let short_hash = short_identity_hash(entry);
        entry.disambiguated_filename =
            insert_suffix(&sanitized, &format!("{date_tag}_{short_hash}"));
    }
}

fn short_identity_hash(entry: &AttachmentEntry) -> String {
    if let Some(local) = entry.local_path.as_deref()
        && let Ok(bytes) = fs::read(local)
    {
        let mut h = Md5::new();
        h.update(&bytes);
        return hex::encode(h.finalize())[..6].to_string();
    }
    if let Some(md5) = entry.md5.as_deref()
        && md5.len() >= 6
    {
        return md5[..6].to_ascii_lowercase();
    }
    let mut h = Md5::new();
    h.update(entry.entry_id.as_bytes());
    hex::encode(h.finalize())[..6].to_string()
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches([' ', '.']);
    if trimmed.is_empty() {
        return "attachment.bin".to_string();
    }
    // Truncate excessively long filenames by UTF-8 byte length (<= 190 bytes so suffixes stay
    // safely under Linux/macOS/Windows 255-byte NAME_MAX limits).
    const MAX_FILENAME_BYTES: usize = 190;
    if trimmed.len() > MAX_FILENAME_BYTES {
        let p = Path::new(trimmed);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| e.len() <= 24)
            .unwrap_or("");
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(trimmed);
        let max_stem_bytes =
            MAX_FILENAME_BYTES.saturating_sub(ext.len() + usize::from(!ext.is_empty()));
        let mut short_stem = String::new();
        for ch in stem.chars() {
            if short_stem.len() + ch.len_utf8() > max_stem_bytes {
                break;
            }
            short_stem.push(ch);
        }
        let short_stem = short_stem.trim_matches([' ', '.']);
        let safe_stem = if short_stem.is_empty() {
            "attachment"
        } else {
            short_stem
        };
        return if ext.is_empty() {
            safe_stem.to_string()
        } else {
            format!("{safe_stem}.{ext}")
        };
    }
    trimmed.to_string()
}

fn insert_suffix(filename: &str, suffix: &str) -> String {
    let p = Path::new(filename);
    match (
        p.file_stem().and_then(|s| s.to_str()),
        p.extension().and_then(|e| e.to_str()),
    ) {
        (Some(stem), Some(ext)) if !stem.is_empty() && !ext.is_empty() => {
            format!("{stem}__{suffix}.{ext}")
        }
        _ => format!("{filename}__{suffix}"),
    }
}

enum TargetResolution {
    AlreadyIdentical(PathBuf),
    CopyTo(PathBuf),
}

fn ensure_non_clobbering_target(
    candidate: &Path,
    src_path: &Path,
    used: &HashSet<PathBuf>,
) -> TargetResolution {
    if !candidate.exists() && !used.contains(candidate) {
        return TargetResolution::CopyTo(candidate.to_path_buf());
    }
    if candidate.is_file() && files_identical(candidate, src_path) {
        return TargetResolution::AlreadyIdentical(candidate.to_path_buf());
    }
    let parent = candidate.parent().unwrap_or_else(|| Path::new("."));
    let fname = candidate
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("attachment");
    for idx in 2..=999 {
        let alt = parent.join(insert_suffix(fname, &format!("copy{idx}")));
        if alt.is_file() && files_identical(&alt, src_path) {
            return TargetResolution::AlreadyIdentical(alt);
        }
        if !alt.exists() && !used.contains(&alt) {
            return TargetResolution::CopyTo(alt);
        }
    }
    TargetResolution::CopyTo(parent.join(insert_suffix(fname, "copy")))
}

fn files_identical(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(ba), Ok(bb)) = (fs::read(a), fs::read(b)) else {
        return false;
    };
    ba == bb
}

fn extract_first_url(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        if token.starts_with("http://") || token.starts_with("https://") {
            return Some(
                token
                    .trim_end_matches(['"', '\'', ')', ']', '>', ',', '。', '；'])
                    .to_string(),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mosu_model::{MediaRef, SessionKind};

    #[test]
    fn organizer_classifies_disambiguates_and_never_overwrites_on_rerun() {
        let tmp = tempfile::tempdir().unwrap();
        let wx_root = tmp.path().join("wechat_user");
        let jan = wx_root.join("msg/file/2026-01");
        let feb = wx_root.join("msg/file/2026-02");
        fs::create_dir_all(&jan).unwrap();
        fs::create_dir_all(&feb).unwrap();

        let p_jan = jan.join("课件.pdf");
        let p_feb = feb.join("课件.pdf");
        fs::write(&p_jan, b"jan-content-v1").unwrap();
        fs::write(&p_feb, b"feb-content-version-2").unwrap();
        let store = MediaStore::scan(&wx_root);

        let messages = vec![
            ChatMessage {
                id: "m1".into(),
                session_id: "s1".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: 1_768_478_400_000, // 2026-01-15
                is_self: false,
                sender_id: "u1".into(),
                sender_name: "老师".into(),
                content: "[文件] 课件.pdf".into(),
                media: Some(
                    MediaRef::new(MediaKind::File)
                        .with_local_path("课件.pdf")
                        .with_size_bytes(14),
                ),
                raw_type: 49,
            },
            ChatMessage {
                id: "m2".into(),
                session_id: "s1".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: 1_771_156_800_000, // 2026-02-15
                is_self: true,
                sender_id: "me".into(),
                sender_name: "我".into(),
                content: "[文件] 课件.pdf".into(),
                media: Some(
                    MediaRef::new(MediaKind::File)
                        .with_local_path("课件.pdf")
                        .with_size_bytes(21),
                ),
                raw_type: 49,
            },
            ChatMessage {
                id: "m3".into(),
                session_id: "s1".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: 1_771_200_000_000,
                is_self: false,
                sender_id: "u1".into(),
                sender_name: "老师".into(),
                content: "[文件] 未下载讲义.pptx".into(),
                media: Some(MediaRef::new(MediaKind::File).with_local_path("未下载讲义.pptx")),
                raw_type: 49,
            },
            ChatMessage {
                id: "m4".into(),
                session_id: "s1".into(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: 1_771_250_000_000,
                is_self: false,
                sender_id: "u1".into(),
                sender_name: "老师".into(),
                content: "[链接] 课程资料\nhttps://example.edu/notes".into(),
                media: None,
                raw_type: 49,
            },
        ];

        let sessions = vec![Session {
            id: "s1".into(),
            source: SourceKind::WeChat,
            kind: SessionKind::Group,
            title: "操作系统课程群".into(),
            last_message_ts_ms: None,
            last_message_preview: None,
            message_count: 4,
            unread_count: 0,
            is_pinned: false,
            is_muted: false,
            avatar: None,
        }];

        let manifest = query_attachments_sync(
            &Archive::Sample(messages),
            &sessions,
            &AttachmentQuery::default(),
            Some(&store),
        )
        .unwrap();

        assert_eq!(manifest.summary.total, 4);
        assert_eq!(manifest.summary.verified, 2);
        assert_eq!(manifest.summary.pending_download, 1);
        assert_eq!(manifest.summary.links, 1);

        let verified_names: HashSet<_> = manifest
            .items
            .iter()
            .filter(|i| i.status == AttachmentStatus::Verified)
            .map(|i| i.disambiguated_filename.clone())
            .collect();
        assert_eq!(
            verified_names.len(),
            2,
            "same-named different files must disambiguate"
        );

        let out_dir = tmp.path().join("organized");
        let preview = preview_attachment_copy(&manifest.items, &out_dir);
        assert_eq!(preview.copyable_count, 2);
        assert_eq!(preview.skipped_count, 2);

        let first = execute_attachment_copy(&manifest.items, &out_dir).unwrap();
        assert_eq!(first.copied_count, 2);
        assert_eq!(first.errors.len(), 0);

        // Second run must never overwrite existing files.
        let second = execute_attachment_copy(&manifest.items, &out_dir).unwrap();
        assert_eq!(second.copied_count, 0);
        assert_eq!(second.skipped_existing_count, 2);
    }
}
