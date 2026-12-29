//! System diagnostics, cache storage analytics/cleanup, session media gallery, and
//! two-person interaction ("双人互动") reports + offline HTML souvenir export.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone, Timelike};
use mosu_analytics::escape_html;
use mosu_crypto::{WECHAT_PC, parse_key, verify_key};
use mosu_index::IndexStore;
use mosu_model::{MediaKind, Message, MessageKind, SourceKind};
use serde::{Deserialize, Serialize};

use crate::backend::{self, GuiConfig};
use crate::demo;
use crate::moments_archive::compute_moments_vault_stats;
use crate::services::Archive;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheBucketStat {
    pub id: String,
    pub label: String,
    pub path: String,
    pub bytes: u64,
    pub file_count: usize,
    pub cleanable: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStorageStats {
    pub total_bytes: u64,
    pub cleanable_bytes: u64,
    pub buckets: Vec<CacheBucketStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheCleanupReport {
    pub removed_files: usize,
    pub reclaimed_bytes: u64,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticItem {
    pub id: String,
    pub title: String,
    /// `"ok"` | `"warn"` | `"err"`
    pub status: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_hint: Option<String>,
    /// Optional workspace target (`"data:sync"`, `"settings"`, `"insights:moments"`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_target: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticReport {
    pub checked_at_ms: i64,
    pub ok_count: usize,
    pub warn_count: usize,
    pub err_count: usize,
    pub items: Vec<DiagnosticItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaGalleryItem {
    pub message_id: String,
    pub session_id: String,
    pub source: SourceKind,
    pub kind: MediaKind,
    pub timestamp_ms: i64,
    pub sender_name: String,
    pub is_self: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md5: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuoMonthlyPoint {
    pub month: String,
    pub my_count: u64,
    pub peer_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuoInteractionReport {
    pub source: SourceKind,
    pub session_id: String,
    pub title: String,
    pub total_messages: u64,
    pub my_messages: u64,
    pub peer_messages: u64,
    pub my_chars: u64,
    pub peer_chars: u64,
    pub my_initiations: u64,
    pub peer_initiations: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub my_avg_reply_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_avg_reply_secs: Option<u64>,
    pub late_night_messages: u64,
    pub active_days: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_day: Option<String>,
    pub peak_day_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_message_ts_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_ts_ms: Option<i64>,
    pub top_keywords: Vec<(String, u64)>,
    pub monthly: Vec<DuoMonthlyPoint>,
    pub kind_breakdown: Vec<(String, u64)>,
}

fn dir_stats(dir: &Path) -> (u64, usize) {
    if !dir.exists() {
        return (0, 0);
    }
    let mut bytes = 0u64;
    let mut count = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(meta) = entry.metadata() {
                bytes = bytes.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    (bytes, count)
}

fn resolve_wechat_cache_dir(wechat_dir: Option<&Path>) -> Option<PathBuf> {
    let dir = wechat_dir?;
    if !dir.exists() {
        return None;
    }
    let direct = dir.join(".mosu_cache");
    if direct.exists() {
        return Some(direct);
    }
    let parent_cache = dir.parent().map(|p| p.join(".mosu_cache"));
    parent_cache.filter(|p| p.exists()).or(Some(direct))
}

/// Computes disk usage across Mosu's local cache, permanent media vaults, and run artifacts.
#[must_use]
pub fn compute_cache_storage_stats(
    mosu_home: &Path,
    wechat_dir: Option<&Path>,
    demo_mode: bool,
) -> CacheStorageStats {
    let mut buckets = Vec::new();
    let fmt_path = |p: &Path| demo::mask_path(&p.display().to_string(), demo_mode);

    if let Some(wc_cache) = resolve_wechat_cache_dir(wechat_dir) {
        let (bytes, file_count) = dir_stats(&wc_cache);
        buckets.push(CacheBucketStat {
            id: "wechat_cache".to_string(),
            label: "微信解密基座与快照缓存".to_string(),
            path: fmt_path(&wc_cache),
            bytes,
            file_count,
            cleanable: true,
            description: "存放增量解密明文基座与 WAL 快照；清理过期快照不会影响原始微信与索引。"
                .to_string(),
        });
    }

    let qq_cache = mosu_home.join("qqnt-cache");
    let (qq_bytes, qq_count) = dir_stats(&qq_cache);
    buckets.push(CacheBucketStat {
        id: "qqnt_cache".to_string(),
        label: "QQ NT 解密基座缓存".to_string(),
        path: fmt_path(&qq_cache),
        bytes: qq_bytes,
        file_count: qq_count,
        cleanable: true,
        description: "存放 QQ NT 增量解密基座与临时文件；清理后下次同步会按需自动重建。"
            .to_string(),
    });

    let moments_dir = mosu_home.join("moments_media");
    let (m_bytes, m_count) = dir_stats(&moments_dir);
    buckets.push(CacheBucketStat {
        id: "moments_media".to_string(),
        label: "朋友圈永久媒体库（只增不删）".to_string(),
        path: fmt_path(&moments_dir),
        bytes: m_bytes,
        file_count: m_count,
        cleanable: false,
        description: "已解密固化的朋友圈原图与视频，永久保留，一键清理绝不删除此目录。".to_string(),
    });

    let avatars_dir = mosu_home.join("avatars");
    let (a_bytes, a_count) = dir_stats(&avatars_dir);
    buckets.push(CacheBucketStat {
        id: "avatars".to_string(),
        label: "联系人离线头像缓存".to_string(),
        path: fmt_path(&avatars_dir),
        bytes: a_bytes,
        file_count: a_count,
        cleanable: true,
        description: "用于聊天列表与朋友圈离线展示的联系人头像；清理后可按需重新缓存。".to_string(),
    });

    let runs_dir = mosu_home.join("runs");
    let (r_bytes, r_count) = dir_stats(&runs_dir);
    buckets.push(CacheBucketStat {
        id: "runs".to_string(),
        label: "IM 管家证据与运行记录".to_string(),
        path: fmt_path(&runs_dir),
        bytes: r_bytes,
        file_count: r_count,
        cleanable: false,
        description: "保存历史管家分析报告与原文证据链，清理缓存时自动保留。".to_string(),
    });

    let total_bytes = buckets.iter().map(|b| b.bytes).sum();
    let cleanable_bytes = buckets
        .iter()
        .filter(|b| b.cleanable)
        .map(|b| b.bytes)
        .sum();

    CacheStorageStats {
        total_bytes,
        cleanable_bytes,
        buckets,
    }
}

/// Safely removes stale decrypted snapshots, legacy `_plain_*.db` files, `.part` leftovers,
/// and optionally avatar cache files. Never touches `index.db`, `ai.db`, `config.json`, or
/// permanent `moments_media/`.
pub fn cleanup_stale_caches(
    mosu_home: &Path,
    wechat_dir: Option<&Path>,
    include_avatars: bool,
) -> CacheCleanupReport {
    let mut removed_files = 0usize;
    let mut reclaimed_bytes = 0u64;

    // 1. Clean legacy & temporary files in WeChat .mosu_cache (keep active base + .macs + newest active)
    if let Some(wc_cache) = resolve_wechat_cache_dir(wechat_dir)
        && let Ok(rd) = fs::read_dir(&wc_cache)
    {
        let mut active_by_stem: HashMap<String, Vec<(u128, PathBuf, u64)>> = HashMap::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if name.contains("_plain_")
                || name.ends_with(".part")
                || name.ends_with("-shm")
                || name.ends_with("-wal")
            {
                if fs::remove_file(&p).is_ok() {
                    removed_files += 1;
                    reclaimed_bytes = reclaimed_bytes.saturating_add(len);
                }
            } else if let Some((stem, _)) = name.split_once("_active_") {
                let mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0u128, |d| d.as_nanos());
                active_by_stem
                    .entry(stem.to_string())
                    .or_default()
                    .push((mtime, p, len));
            }
        }
        // Keep only the newest _active_ snapshot per stem
        for mut items in active_by_stem.into_values() {
            items.sort_by_key(|a| std::cmp::Reverse(a.0));
            for (_, p, len) in items.into_iter().skip(1) {
                if fs::remove_file(&p).is_ok() {
                    removed_files += 1;
                    reclaimed_bytes = reclaimed_bytes.saturating_add(len);
                }
            }
        }
    }

    // 2. Clean transient .part / -shm / -wal leftovers in qqnt-cache
    let qq_cache = mosu_home.join("qqnt-cache");
    if let Ok(rd) = fs::read_dir(&qq_cache) {
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if (name.ends_with(".part") || name.ends_with("-shm") || name.ends_with("-wal"))
                && fs::remove_file(&p).is_ok()
            {
                removed_files += 1;
                reclaimed_bytes = reclaimed_bytes.saturating_add(len);
            }
        }
    }

    // 3. Optionally clear rebuildable avatar cache
    if include_avatars {
        let avatars_dir = mosu_home.join("avatars");
        if let Ok(rd) = fs::read_dir(&avatars_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(&p).is_ok() {
                        removed_files += 1;
                        reclaimed_bytes = reclaimed_bytes.saturating_add(len);
                    }
                }
            }
        }
    }

    let summary = if removed_files == 0 {
        "缓存目录已经非常干净，未发现过期快照或残余临时文件。".to_string()
    } else {
        format!(
            "已清理 {removed_files} 个过期/临时缓存文件，释放 {:.1} MB（本地索引与朋友圈永久媒体库均完好保留）。",
            reclaimed_bytes as f64 / (1024.0 * 1024.0)
        )
    };

    CacheCleanupReport {
        removed_files,
        reclaimed_bytes,
        summary,
    }
}

/// Runs a comprehensive read-only end-to-end health check across index, WeChat, QQ NT,
/// Moments vault, cache hygiene, and LLM endpoint reachability.
pub async fn run_system_diagnostics_async(
    index_path: PathBuf,
    config: GuiConfig,
    demo_mode: bool,
) -> DiagnosticReport {
    let mosu_home = backend::mosu_home();
    let cfg_clone = config.clone();
    let idx_clone = index_path.clone();
    let home_clone = mosu_home.clone();

    let mut items = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();

        // 1. Unified index.db integrity & freshness
        if idx_clone.is_file() {
            match IndexStore::open_readonly(&idx_clone) {
                Ok(store) => {
                    let freshness = store.source_freshness().unwrap_or_default();
                    let total_msgs: u64 = freshness.iter().map(|f| f.message_count).sum();
                    let total_sessions: u64 = freshness.iter().map(|f| f.session_count).sum();
                    let size_mb = fs::metadata(&idx_clone)
                        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
                        .unwrap_or(0.0);
                    out.push(DiagnosticItem {
                        id: "index_db".to_string(),
                        title: "统一本地索引 (index.db)".to_string(),
                        status: if total_msgs > 0 { "ok" } else { "warn" }.to_string(),
                        detail: format!(
                            "只读打开正常 · 共 {total_msgs} 条消息 / {total_sessions} 个会话 · 索引体积 {size_mb:.1} MB"
                        ),
                        action_hint: (total_msgs == 0)
                            .then(|| "前往数据中心执行一次双源同步以写入聊天记录".to_string()),
                        nav_target: (total_msgs == 0).then(|| "data:sync".to_string()),
                    });
                }
                Err(e) => {
                    out.push(DiagnosticItem {
                        id: "index_db".to_string(),
                        title: "统一本地索引 (index.db)".to_string(),
                        status: "err".to_string(),
                        detail: format!("索引文件无法读取：{e}"),
                        action_hint: Some("检查文件权限或在数据中心重建本地索引".to_string()),
                        nav_target: Some("data:sync".to_string()),
                    });
                }
            }
        } else {
            out.push(DiagnosticItem {
                id: "index_db".to_string(),
                title: "统一本地索引 (index.db)".to_string(),
                status: "warn".to_string(),
                detail: "尚未建立真实本地索引，当前处于内置演示数据模式。".to_string(),
                action_hint: Some("前往数据中心接入微信或 QQ NT 数据目录".to_string()),
                nav_target: Some("data:sync".to_string()),
            });
        }

        // 2. WeChat directory, SQLCipher key & live WAL check
        let wc_dir = cfg_clone
            .db_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(dir_str) = wc_dir {
            let dir = Path::new(dir_str);
            if !dir.exists() {
                out.push(DiagnosticItem {
                    id: "wechat_source".to_string(),
                    title: "微信数据源与 WAL 实时链路".to_string(),
                    status: "err".to_string(),
                    detail: "配置的微信目录不存在或已被移动。".to_string(),
                    action_hint: Some("前往数据中心重新扫描并选择微信账号目录".to_string()),
                    nav_target: Some("data:sync".to_string()),
                });
            } else {
                let sample_db = [
                    dir.join("db_storage/session/session.db"),
                    dir.join("db_storage/contact/contact.db"),
                    dir.join("db_storage/message/message_0.db"),
                    dir.join("session.db"),
                ]
                .into_iter()
                .find(|p| p.is_file());
                let key_str = cfg_clone
                    .key_hex
                    .as_deref()
                    .or(cfg_clone.passphrase.as_deref())
                    .map(str::trim)
                    .unwrap_or("");
                match sample_db {
                    Some(db) if !key_str.is_empty() => {
                        let key_ok = parse_key(key_str)
                            .ok()
                            .and_then(|k| verify_key(&db, &k, &WECHAT_PC).ok())
                            .is_some_and(|r| r.valid);
                        let wal_exists = Path::new(&format!("{}-wal", db.display())).is_file();
                        out.push(DiagnosticItem {
                            id: "wechat_source".to_string(),
                            title: "微信数据源与 WAL 实时链路".to_string(),
                            status: if key_ok { "ok" } else { "err" }.to_string(),
                            detail: if key_ok {
                                format!(
                                    "数据库密钥校验通过 · 增量 WAL 侧车{} · 严格只读模式",
                                    if wal_exists { "活跃在线" } else { "已合并就绪" }
                                )
                            } else {
                                "微信目录存在，但当前密钥校验未通过（可能已重新登录换密钥或密钥填写有误）。"
                                    .to_string()
                            },
                            action_hint: (!key_ok)
                                .then(|| "前往数据中心更新 64 位微信数据库密钥".to_string()),
                            nav_target: (!key_ok).then(|| "data:sync".to_string()),
                        });
                    }
                    Some(_) => {
                        out.push(DiagnosticItem {
                            id: "wechat_source".to_string(),
                            title: "微信数据源与 WAL 实时链路".to_string(),
                            status: "warn".to_string(),
                            detail: "检测到微信数据库文件，但尚未填写 SQLCipher 解密密钥（仅明文备份可直接读取）。"
                                .to_string(),
                            action_hint: Some("如需读取加密微信库，请在数据中心填入数据库密钥".to_string()),
                            nav_target: Some("data:sync".to_string()),
                        });
                    }
                    None => {
                        out.push(DiagnosticItem {
                            id: "wechat_source".to_string(),
                            title: "微信数据源与 WAL 实时链路".to_string(),
                            status: "warn".to_string(),
                            detail: "目录中未找到 db_storage/ 下的核心数据库文件。".to_string(),
                            action_hint: Some("请选择具体的 wxid_* 账号目录而非上级目录".to_string()),
                            nav_target: Some("data:sync".to_string()),
                        });
                    }
                }
            }
        } else {
            out.push(DiagnosticItem {
                id: "wechat_source".to_string(),
                title: "微信数据源与 WAL 实时链路".to_string(),
                status: "warn".to_string(),
                detail: "尚未配置微信本地数据目录。".to_string(),
                action_hint: Some("点击数据中心的「扫描本机数据源」自动发现".to_string()),
                nav_target: Some("data:sync".to_string()),
            });
        }

        // 3. WeChat V2 Image Key
        let img_key_len = cfg_clone
            .img_key_hex
            .as_deref()
            .map(str::trim)
            .map_or(0, str::len);
        out.push(DiagnosticItem {
            id: "wechat_img_key".to_string(),
            title: "微信图片 V2 AES 解密密钥".to_string(),
            status: if img_key_len == 32 { "ok" } else { "warn" }.to_string(),
            detail: if img_key_len == 32 {
                "已配置 32 位十六进制图片密钥，可解码微信 4.x V2 加密图片与表情。".to_string()
            } else {
                "未配置 32 位图片密钥（V0 旧版图片仍可解码，微信 4.x 新版 V2 加密图片将无法预览）。"
                    .to_string()
            },
            action_hint: (img_key_len != 32)
                .then(|| "在数据中心微信配置中补充 32 位图片 AES 密钥".to_string()),
            nav_target: (img_key_len != 32).then(|| "data:sync".to_string()),
        });

        // 4. QQ NT Database & key verification
        let qq_path = cfg_clone
            .qqnt_db_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(p_str) = qq_path {
            let p = Path::new(p_str);
            if !p.is_file() {
                out.push(DiagnosticItem {
                    id: "qqnt_source".to_string(),
                    title: "QQ NT 数据源与增量基座".to_string(),
                    status: "err".to_string(),
                    detail: "配置的 nt_msg.db 路径不存在。".to_string(),
                    action_hint: Some("前往数据中心重新扫描定位 nt_msg.db".to_string()),
                    nav_target: Some("data:sync".to_string()),
                });
            } else {
                let qq_key = cfg_clone.qqnt_key.as_deref().map(str::trim).unwrap_or("");
                if mosu_source_qqnt::is_qqnt(p) {
                    if qq_key.is_empty() {
                        out.push(DiagnosticItem {
                            id: "qqnt_source".to_string(),
                            title: "QQ NT 数据源与增量基座".to_string(),
                            status: "warn".to_string(),
                            detail: "检测到加密 QQ NT 数据库，尚未提供解密密钥。".to_string(),
                            action_hint: Some("在数据中心填入 QQ NT 解密密钥".to_string()),
                            nav_target: Some("data:sync".to_string()),
                        });
                    } else {
                        let ok = mosu_source_qqnt::verify(p, qq_key)
                            .map(|r| r.valid)
                            .unwrap_or(false);
                        out.push(DiagnosticItem {
                            id: "qqnt_source".to_string(),
                            title: "QQ NT 数据源与增量基座".to_string(),
                            status: if ok { "ok" } else { "err" }.to_string(),
                            detail: if ok {
                                "QQ NT 数据库密钥校验通过，已启用页级 MAC 差分 + COW 零拷贝增量。"
                                    .to_string()
                            } else {
                                "QQ NT 密钥校验失败，请核对当前登录账号的解密密钥。".to_string()
                            },
                            action_hint: (!ok)
                                .then(|| "前往数据中心更新 QQ NT 密钥后测试检验".to_string()),
                            nav_target: (!ok).then(|| "data:sync".to_string()),
                        });
                    }
                } else {
                    out.push(DiagnosticItem {
                        id: "qqnt_source".to_string(),
                        title: "QQ NT 数据源与增量基座".to_string(),
                        status: "ok".to_string(),
                        detail: "已接入明文 QQ NT SQLite 数据库，可直接只读同步。".to_string(),
                        action_hint: None,
                        nav_target: None,
                    });
                }
            }
        } else {
            out.push(DiagnosticItem {
                id: "qqnt_source".to_string(),
                title: "QQ NT 数据源与增量基座".to_string(),
                status: "warn".to_string(),
                detail: "未配置 QQ NT 数据源（仅使用微信时可忽略）。".to_string(),
                action_hint: Some("如需跨平台统一检索，可在数据中心接入 nt_msg.db".to_string()),
                nav_target: Some("data:sync".to_string()),
            });
        }

        // 5. Moments permanent media vault
        if idx_clone.is_file()
            && let Ok(vault) = compute_moments_vault_stats(&idx_clone, &home_clone)
        {
            let pending = vault.pending_media_items;
            let (vault_bytes, _) = dir_stats(&home_clone.join("moments_media"));
            out.push(DiagnosticItem {
                id: "moments_vault".to_string(),
                title: "朋友圈永久媒体库".to_string(),
                status: if pending == 0 { "ok" } else { "warn" }.to_string(),
                detail: format!(
                    "已入库 {} 条动态 · 媒体永久固化 {}/{} 项（占 {:.1} MB）",
                    vault.total_moments,
                    vault.archived_media_items,
                    vault.total_media_items,
                    vault_bytes as f64 / (1024.0 * 1024.0)
                ),
                action_hint: (pending > 0)
                    .then(|| format!("还有 {pending} 项朋友圈媒体待固化，可去洞察→朋友圈一键固化")),
                nav_target: (pending > 0).then(|| "insights:moments".to_string()),
            });
        }

        // 6. Cache hygiene check
        let cache_stats = compute_cache_storage_stats(
            &home_clone,
            wc_dir.map(Path::new),
            demo_mode,
        );
        let cache_gb = cache_stats.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        out.push(DiagnosticItem {
            id: "cache_hygiene".to_string(),
            title: "本地缓存与磁盘空间".to_string(),
            status: if cache_gb < 2.0 { "ok" } else { "warn" }.to_string(),
            detail: format!(
                "总占用 {:.1} MB（可安全清理 {:.1} MB 过期快照与临时缓存）",
                cache_stats.total_bytes as f64 / (1024.0 * 1024.0),
                cache_stats.cleanable_bytes as f64 / (1024.0 * 1024.0),
            ),
            action_hint: (cache_gb >= 2.0)
                .then(|| "建议点击下方「一键清理过期缓存」释放空间".to_string()),
            nav_target: None,
        });

        out
    })
    .await
    .unwrap_or_default();

    // 7. LLM Gateway connectivity check (skip outbound traffic in demo_mode)
    if demo_mode {
        items.push(DiagnosticItem {
            id: "llm_gateway".to_string(),
            title: "AI 模型网关连通性".to_string(),
            status: "warn".to_string(),
            detail: "演示脱敏模式已开启，体检已自动拦截外部模型端点探测。".to_string(),
            action_hint: Some("关闭演示脱敏后可实测模型网关连通性".to_string()),
            nav_target: Some("settings".to_string()),
        });
    } else if let Some(llm) = &config.llm
        && let Some(base_url) = llm
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let api_key = llm.api_key.clone().unwrap_or_default();
        match backend::detect_models_async(base_url.to_string(), api_key, llm.protocol).await {
            Ok(models) => {
                items.push(DiagnosticItem {
                    id: "llm_gateway".to_string(),
                    title: "AI 模型网关连通性".to_string(),
                    status: "ok".to_string(),
                    detail: format!(
                        "模型端点连通正常 · 探测到 {} 个可用模型 · 默认模型：{}",
                        models.len(),
                        llm.model.as_deref().unwrap_or("未指定")
                    ),
                    action_hint: None,
                    nav_target: None,
                });
            }
            Err(err) => {
                items.push(DiagnosticItem {
                    id: "llm_gateway".to_string(),
                    title: "AI 模型网关连通性".to_string(),
                    status: "err".to_string(),
                    detail: format!("模型网关连接失败：{err}"),
                    action_hint: Some(
                        "检查本地网关是否启动，或前往设置重新核对 API Key 与协议".to_string(),
                    ),
                    nav_target: Some("settings".to_string()),
                });
            }
        }
    } else {
        items.push(DiagnosticItem {
            id: "llm_gateway".to_string(),
            title: "AI 模型网关连通性".to_string(),
            status: "warn".to_string(),
            detail: "尚未配置模型端点（聊天浏览、检索与导出不受影响，IM 管家与总结需要配置）。"
                .to_string(),
            action_hint: Some("前往系统设置配置本地或云端模型".to_string()),
            nav_target: Some("settings".to_string()),
        });
    }

    let ok_count = items.iter().filter(|i| i.status == "ok").count();
    let warn_count = items.iter().filter(|i| i.status == "warn").count();
    let err_count = items.iter().filter(|i| i.status == "err").count();

    DiagnosticReport {
        checked_at_ms: chrono::Utc::now().timestamp_millis(),
        ok_count,
        warn_count,
        err_count,
        items,
    }
}

/// Loads media items (images, videos, custom emoticons) for one conversation, newest first.
pub fn load_session_media_gallery(
    archive: &Archive,
    source: SourceKind,
    session_id: &str,
    limit: usize,
) -> Result<Vec<MediaGalleryItem>, String> {
    let cap = limit.clamp(1, 600);
    let msgs: Vec<Message> = match archive {
        Archive::Index(path) => {
            let store =
                IndexStore::open_readonly(path).map_err(|e| format!("读取索引失败：{e}"))?;
            let mut stmt = store
                .connection()
                .prepare(
                    "SELECT source, id, session_id, kind, timestamp_ms, is_self, sender_id, sender_name, content, media_json, raw_type \
                     FROM unified_messages \
                     WHERE source = ?1 AND session_id = ?2 AND kind IN ('image', 'video', 'emoticon') \
                     ORDER BY timestamp_ms DESC LIMIT ?3",
                )
                .map_err(|e| format!("查询媒体画廊失败：{e}"))?;
            let rows = stmt
                .query_map(
                    rusqlite::params![source.as_str(), session_id, cap as i64],
                    |r| {
                        let kind_str: String = r.get(3)?;
                        let media_json: Option<String> = r.get(9)?;
                        let media = media_json
                            .as_deref()
                            .and_then(|j| serde_json::from_str::<mosu_model::MediaRef>(j).ok());
                        let kind = match kind_str.as_str() {
                            "video" => MessageKind::Video,
                            "emoticon" => MessageKind::Emoticon,
                            _ => MessageKind::Image,
                        };
                        Ok(Message {
                            source,
                            id: r.get(1)?,
                            session_id: r.get(2)?,
                            kind,
                            timestamp_ms: r.get(4)?,
                            is_self: r.get::<_, i64>(5)? != 0,
                            sender_id: r.get(6)?,
                            sender_name: r.get(7)?,
                            content: r.get(8)?,
                            media,
                            raw_type: r.get(10)?,
                        })
                    },
                )
                .map_err(|e| format!("遍历媒体画廊失败：{e}"))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("解析媒体画廊失败：{e}"))?
        }
        Archive::Sample(all) => {
            let mut v: Vec<Message> = all
                .iter()
                .filter(|m| {
                    m.source == source
                        && m.session_id == session_id
                        && matches!(
                            m.kind,
                            MessageKind::Image | MessageKind::Video | MessageKind::Emoticon
                        )
                })
                .cloned()
                .collect();
            v.sort_by_key(|a| std::cmp::Reverse(a.timestamp_ms));
            v.truncate(cap);
            v
        }
    };

    Ok(msgs
        .into_iter()
        .map(|m| {
            let kind = match m.kind {
                MessageKind::Video => MediaKind::Video,
                MessageKind::Emoticon => MediaKind::Emoticon,
                _ => MediaKind::Image,
            };
            let caption = (!m.content.trim().is_empty()).then_some(m.content);
            MediaGalleryItem {
                message_id: m.id,
                session_id: m.session_id,
                source: m.source,
                kind,
                timestamp_ms: m.timestamp_ms,
                sender_name: m.sender_name,
                is_self: m.is_self,
                md5: m.media.as_ref().and_then(|r| r.md5.clone()),
                local_path: m.media.as_ref().and_then(|r| r.local_path.clone()),
                caption,
            }
        })
        .collect())
}

/// Computes a rich two-person interaction report ("双人互动报告") for a single conversation.
pub fn compute_duo_report(
    archive: &Archive,
    source: SourceKind,
    session_id: &str,
    session_title: &str,
    demo_mode: bool,
) -> Result<DuoInteractionReport, String> {
    let mut rows_data: Vec<(i64, bool, String, String)> = match archive {
        Archive::Index(path) => {
            let store =
                IndexStore::open_readonly(path).map_err(|e| format!("读取索引失败：{e}"))?;
            let mut stmt = store
                .connection()
                .prepare(
                    "SELECT timestamp_ms, is_self, kind, content \
                     FROM unified_messages \
                     WHERE source = ?1 AND session_id = ?2 \
                     ORDER BY timestamp_ms ASC",
                )
                .map_err(|e| format!("查询双人互动失败：{e}"))?;
            let mapped = stmt
                .query_map(rusqlite::params![source.as_str(), session_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)? != 0,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|e| format!("读取双人记录失败：{e}"))?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("解析双人记录失败：{e}"))?
        }
        Archive::Sample(all) => {
            let mut v: Vec<(i64, bool, String, String)> = all
                .iter()
                .filter(|m| m.source == source && m.session_id == session_id)
                .map(|m| {
                    let k = match m.kind {
                        MessageKind::Text => "text",
                        MessageKind::Image => "image",
                        MessageKind::Voice => "voice",
                        MessageKind::Video => "video",
                        MessageKind::File => "file",
                        MessageKind::Emoticon => "emoticon",
                        MessageKind::Quote => "quote",
                        MessageKind::Forward => "forward",
                        MessageKind::System => "system",
                        MessageKind::Unknown => "unknown",
                    };
                    (m.timestamp_ms, m.is_self, k.to_string(), m.content.clone())
                })
                .collect();
            v.sort_by_key(|r| r.0);
            v
        }
    };

    rows_data.retain(|r| r.0 > 0);

    let mut my_messages = 0u64;
    let mut peer_messages = 0u64;
    let mut my_chars = 0u64;
    let mut peer_chars = 0u64;
    let mut my_initiations = 0u64;
    let mut peer_initiations = 0u64;
    let mut my_reply_sum = 0u64;
    let mut my_reply_cnt = 0u64;
    let mut peer_reply_sum = 0u64;
    let mut peer_reply_cnt = 0u64;
    let mut late_night_messages = 0u64;
    let mut by_day: HashMap<String, u64> = HashMap::new();
    let mut by_month: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut by_kind: HashMap<String, u64> = HashMap::new();
    let mut word_freq: HashMap<String, u64> = HashMap::new();

    const NEW_TOPIC_GAP_MS: i64 = 4 * 3600 * 1000;
    const MAX_REPLY_WINDOW_MS: i64 = 6 * 3600 * 1000;

    let mut prev: Option<(i64, bool)> = None;
    for (ts_ms, is_self, kind, content) in &rows_data {
        if kind == "system" {
            continue;
        }
        if *is_self {
            my_messages += 1;
            my_chars += content.chars().count() as u64;
        } else {
            peer_messages += 1;
            peer_chars += content.chars().count() as u64;
        }

        let kind_label = match kind.as_str() {
            "text" | "quote" => "文字",
            "image" => "图片",
            "emoticon" => "表情",
            "voice" => "语音",
            "video" => "视频",
            "file" => "文件",
            "forward" => "合并转发",
            _ => "其他",
        };
        *by_kind.entry(kind_label.to_string()).or_default() += 1;

        match prev {
            None => {
                if *is_self {
                    my_initiations += 1;
                } else {
                    peer_initiations += 1;
                }
            }
            Some((prev_ts, prev_self)) => {
                let gap = ts_ms.saturating_sub(prev_ts);
                if gap >= NEW_TOPIC_GAP_MS {
                    if *is_self {
                        my_initiations += 1;
                    } else {
                        peer_initiations += 1;
                    }
                } else if prev_self != *is_self && gap > 0 && gap <= MAX_REPLY_WINDOW_MS {
                    let secs = (gap / 1000) as u64;
                    if *is_self {
                        my_reply_sum += secs;
                        my_reply_cnt += 1;
                    } else {
                        peer_reply_sum += secs;
                        peer_reply_cnt += 1;
                    }
                }
            }
        }
        prev = Some((*ts_ms, *is_self));

        if let Some(dt) = Local.timestamp_millis_opt(*ts_ms).single() {
            let h = dt.hour();
            if !(5..23).contains(&h) {
                late_night_messages += 1;
            }
            let day = dt.format("%Y-%m-%d").to_string();
            *by_day.entry(day).or_default() += 1;
            let month = dt.format("%Y-%m").to_string();
            let entry = by_month.entry(month).or_default();
            if *is_self {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
        }

        // Lightweight CJK/word bigram & token frequency for non-demo text messages
        if !demo_mode && (kind == "text" || kind == "quote") && !content.starts_with('[') {
            extract_duo_tokens(content, &mut word_freq);
        }
    }

    let (peak_day, peak_day_count) = by_day
        .iter()
        .max_by_key(|(_, cnt)| **cnt)
        .map(|(d, c)| (Some(d.clone()), *c))
        .unwrap_or((None, 0));

    let mut top_keywords: Vec<(String, u64)> =
        word_freq.into_iter().filter(|(_, c)| *c >= 2).collect();
    top_keywords.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_keywords.truncate(14);
    if demo_mode && top_keywords.is_empty() {
        top_keywords = vec![
            ("演示词一".to_string(), 18),
            ("周末".to_string(), 12),
            ("咖啡".to_string(), 9),
        ];
    }

    let mut kind_breakdown: Vec<(String, u64)> = by_kind.into_iter().collect();
    kind_breakdown.sort_by_key(|a| std::cmp::Reverse(a.1));

    let monthly = by_month
        .into_iter()
        .map(|(month, (my_count, peer_count))| DuoMonthlyPoint {
            month,
            my_count,
            peer_count,
        })
        .collect();

    let display_title = demo::mask_name(session_title, demo_mode);

    Ok(DuoInteractionReport {
        source,
        session_id: session_id.to_string(),
        title: display_title,
        total_messages: my_messages + peer_messages,
        my_messages,
        peer_messages,
        my_chars,
        peer_chars,
        my_initiations,
        peer_initiations,
        my_avg_reply_secs: (my_reply_cnt > 0).then(|| my_reply_sum / my_reply_cnt),
        peer_avg_reply_secs: (peer_reply_cnt > 0).then(|| peer_reply_sum / peer_reply_cnt),
        late_night_messages,
        active_days: by_day.len() as u64,
        peak_day,
        peak_day_count,
        first_message_ts_ms: rows_data.first().map(|r| r.0),
        last_message_ts_ms: rows_data.last().map(|r| r.0),
        top_keywords,
        monthly,
        kind_breakdown,
    })
}

fn extract_duo_tokens(text: &str, freq: &mut HashMap<String, u64>) {
    const STOP: &[&str] = &[
        "的",
        "了",
        "是",
        "我",
        "你",
        "他",
        "她",
        "它",
        "在",
        "有",
        "不",
        "就",
        "都",
        "也",
        "吗",
        "吧",
        "啊",
        "哦",
        "嗯",
        "哈",
        "哈哈",
        "哈哈哈",
        "好",
        "好的",
        "可以",
        "这个",
        "那个",
        "什么",
        "怎么",
        "没有",
        "不是",
        "还是",
        "但是",
        "因为",
        "所以",
        "如果",
        "就是",
        "一个",
        "我们",
        "你们",
        "他们",
        "自己",
        "知道",
        "觉得",
        "现在",
        "今天",
        "明天",
        "昨天",
        "http",
        "https",
        "www",
        "com",
    ];
    let mut cjk_run = Vec::new();
    let mut latin_run = String::new();

    let flush_cjk = |run: &mut Vec<char>, freq: &mut HashMap<String, u64>| {
        if run.len() >= 2 && run.len() <= 8 {
            let whole: String = run.iter().collect();
            if !STOP.contains(&whole.as_str()) {
                *freq.entry(whole).or_default() += 1;
            }
        } else if run.len() > 8 {
            for win in run.windows(2).take(12) {
                let s: String = win.iter().collect();
                if !STOP.contains(&s.as_str()) {
                    *freq.entry(s).or_default() += 1;
                }
            }
        }
        run.clear();
    };
    let flush_latin = |run: &mut String, freq: &mut HashMap<String, u64>| {
        if run.len() >= 3 && run.len() <= 20 {
            let lower = run.to_ascii_lowercase();
            if !STOP.contains(&lower.as_str()) && !lower.chars().all(|c| c.is_ascii_digit()) {
                *freq.entry(lower).or_default() += 1;
            }
        }
        run.clear();
    };

    for ch in text.chars() {
        if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            flush_latin(&mut latin_run, freq);
            cjk_run.push(ch);
        } else if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk_run, freq);
            latin_run.push(ch);
        } else {
            flush_cjk(&mut cjk_run, freq);
            flush_latin(&mut latin_run, freq);
        }
    }
    flush_cjk(&mut cjk_run, freq);
    flush_latin(&mut latin_run, freq);
}

/// Exports a standalone, print-ready offline HTML souvenir page for a two-person report.
pub fn export_duo_report_html(
    report: &DuoInteractionReport,
    out_dir: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("创建导出目录失败：{e}"))?;
    let slug: String = report
        .title
        .chars()
        .filter(|c| c.is_alphanumeric() || ('\u{4E00}'..='\u{9FFF}').contains(c))
        .take(24)
        .collect();
    let safe_slug = if slug.is_empty() {
        "duo".to_string()
    } else {
        slug
    };
    let out_path = out_dir.join(format!("mosu_duo_{safe_slug}.html"));

    let total = report.total_messages.max(1);
    let my_pct = (report.my_messages as f64 * 100.0) / total as f64;
    let peer_pct = 100.0 - my_pct;
    let fmt_secs = |v: Option<u64>| match v {
        None => "暂无样本".to_string(),
        Some(s) if s < 60 => format!("{s} 秒"),
        Some(s) if s < 3600 => format!("{:.1} 分钟", s as f64 / 60.0),
        Some(s) => format!("{:.1} 小时", s as f64 / 3600.0),
    };
    let fmt_ts = |v: Option<i64>| {
        v.and_then(|ms| Local.timestamp_millis_opt(ms).single())
            .map(|dt| dt.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| "—".to_string())
    };

    let kw_chips: String = report
        .top_keywords
        .iter()
        .map(|(w, c)| {
            format!(
                "<span class=\"chip\">{} <b>{}</b></span>",
                escape_html(w),
                c
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let max_month = report
        .monthly
        .iter()
        .map(|m| m.my_count + m.peer_count)
        .max()
        .unwrap_or(1)
        .max(1);
    let month_bars: String = report
        .monthly
        .iter()
        .rev()
        .take(18)
        .rev()
        .map(|m| {
            let sum = m.my_count + m.peer_count;
            let pct = ((sum as f64 / max_month as f64) * 100.0).round() as u32;
            format!(
                "<div class=\"mrow\"><span>{}</span><div class=\"track\"><div class=\"fill\" style=\"width:{pct}%\"></div></div><b>{sum}</b></div>",
                escape_html(&m.month)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let html = format!(
        r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>墨溯 · 与 {title} 的双人互动纪念页</title>
<style>
:root{{--bg:#F4F2EA;--card:#FFFFFF;--pine:#102B22;--jade:#087A50;--mint:#70DBAE;--ink:#14231D;--muted:#5F7368;--line:#DCE3DD}}
*{{box-sizing:border-box}}
body{{margin:0;background:var(--bg);color:var(--ink);font:14px/1.6 "Noto Sans CJK SC","PingFang SC",system-ui,sans-serif;padding:32px 16px 64px}}
.wrap{{max-width:780px;margin:0 auto}}
.hero{{background:linear-gradient(135deg,#102B22 0%,#1B4A3A 100%);color:#F7F3E8;border-radius:20px;padding:28px 30px;box-shadow:0 16px 40px rgba(16,43,34,.18)}}
.hero .tag{{font-size:12px;letter-spacing:.18em;color:var(--mint);text-transform:uppercase}}
.hero h1{{font-family:"Noto Serif CJK SC",Georgia,serif;margin:8px 0 6px;font-size:26px;font-weight:600}}
.hero .sub{{opacity:.84;font-size:13px}}
.grid{{display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:14px;margin-top:18px}}
.card{{background:var(--card);border:1px solid var(--line);border-radius:16px;padding:18px}}
.k{{font-size:12px;color:var(--muted)}}
.v{{font-family:"Noto Serif CJK SC",Georgia,serif;font-size:24px;font-weight:600;margin-top:4px;color:var(--pine)}}
.bar{{height:10px;border-radius:999px;overflow:hidden;display:flex;background:#E5ECE7;margin:12px 0 8px}}
.bar .me{{background:var(--jade)}}.bar .peer{{background:#4D8FB8}}
.chips{{display:flex;flex-wrap:wrap;gap:8px;margin-top:10px}}
.chip{{background:#EEF5F0;color:var(--pine);border:1px solid var(--line);padding:4px 10px;border-radius:999px;font-size:12.5px}}
.chip b{{color:var(--jade);margin-left:4px}}
.mrow{{display:grid;grid-template-columns:72px 1fr 56px;align-items:center;gap:10px;font-size:12px;margin:6px 0}}
.track{{height:8px;border-radius:999px;background:#E9EFEA;overflow:hidden}}
.fill{{height:100%;background:linear-gradient(90deg,var(--pine),var(--jade));border-radius:999px}}
footer{{text-align:center;color:var(--muted);font-size:12px;margin-top:32px}}
</style>
</head>
<body>
<div class="wrap">
  <section class="hero">
    <div class="tag">MOSU · 双人互动纪念页</div>
    <h1>与「{title}」的对话记忆</h1>
    <div class="sub">时间跨度：{first} 至 {last} · 共交流 {days} 天 · 累计 {total} 条消息</div>
  </section>
  <div class="grid">
    <div class="card"><div class="k">我发出的消息</div><div class="v">{my_msg}</div><div class="k">占比 {my_pct:.1}% · {my_chars} 字</div></div>
    <div class="card"><div class="k">对方发出的消息</div><div class="v">{peer_msg}</div><div class="k">占比 {peer_pct:.1}% · {peer_chars} 字</div></div>
    <div class="card"><div class="k">开启新话题</div><div class="v">{my_init} : {peer_init}</div><div class="k">我 vs 对方（间隔 &gt;4h）</div></div>
    <div class="card"><div class="k">深夜对话 (23:00–05:00)</div><div class="v">{night}</div><div class="k">最热日：{peak}（{peak_c} 条）</div></div>
  </div>
  <div class="card" style="margin-top:16px">
    <div class="k">双方互动节奏与响应</div>
    <div class="bar"><div class="me" style="width:{my_pct:.1}%"></div><div class="peer" style="width:{peer_pct:.1}%"></div></div>
    <div class="k">我的平均回复：{my_reply} · 对方平均回复：{peer_reply}</div>
  </div>
  <div class="card" style="margin-top:16px">
    <div class="k">共同高频词</div>
    <div class="chips">{kw_chips}</div>
  </div>
  <div class="card" style="margin-top:16px">
    <div class="k">近期月度对话曲线</div>
    {month_bars}
  </div>
  <footer>由 墨溯 Mosu 全本地离线生成 · 不上传任何云端服务器</footer>
</div>
</body>
</html>"#,
        title = escape_html(&report.title),
        first = fmt_ts(report.first_message_ts_ms),
        last = fmt_ts(report.last_message_ts_ms),
        days = report.active_days,
        total = report.total_messages,
        my_msg = report.my_messages,
        my_pct = my_pct,
        my_chars = report.my_chars,
        peer_msg = report.peer_messages,
        peer_pct = peer_pct,
        peer_chars = report.peer_chars,
        my_init = report.my_initiations,
        peer_init = report.peer_initiations,
        night = report.late_night_messages,
        peak = report.peak_day.as_deref().unwrap_or("—"),
        peak_c = report.peak_day_count,
        my_reply = fmt_secs(report.my_avg_reply_secs),
        peer_reply = fmt_secs(report.peer_avg_reply_secs),
        kw_chips = if kw_chips.is_empty() {
            "<span class=\"k\">暂无足够文本样本</span>".to_string()
        } else {
            kw_chips
        },
        month_bars = month_bars,
    );

    fs::write(&out_path, html).map_err(|e| format!("写入双人纪念页失败：{e}"))?;
    Ok(out_path)
}
