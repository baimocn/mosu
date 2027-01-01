//! Background live-sync watcher for WeChat (`-wal`-aware) and QQ NT.
//!
//! Uses lightweight `stat`-only database + `-wal` fingerprinting so idle CPU and disk I/O
//! stay near zero. When a real modification is detected, waits briefly for debounce,
//! performs strict read-only incremental ingestion into `$MOSU_HOME/index.db`, archives
//! newly discovered Moments media, and broadcasts live updates to all Tauri windows.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use chrono::Utc;
use mosu_desktop_core::{
    backend::{self, GuiConfig},
    load_lightweight_sessions_update,
    moments_archive::MomentsArchiveQueue,
};
use mosu_source_wechat::WeChatDataSource;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Mutex, Notify};

use crate::state::{AppRuntimeState, resolve_index_path, runs_dir};

/// Minimum interval (seconds) between full analytics snapshot recomputations triggered by
/// background incremental sync. Session list & active chat view always update immediately.
const FULL_ANALYTICS_THROTTLE_SECS: i64 = 300;

/// Live background synchronization state surfaced in the header pill and Data/Settings views.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSyncStatus {
    pub enabled: bool,
    pub interval_secs: u64,
    /// `"watching"` | `"syncing"` | `"paused"` | `"unconfigured"` | `"error"`
    pub state: String,
    pub last_checked_at_ms: Option<i64>,
    pub last_sync_at_ms: Option<i64>,
    pub last_new_messages: usize,
    pub last_new_moments: usize,
    pub last_archived_media: usize,
    pub last_error: Option<String>,
    pub watcher_cycles: u64,
}

impl Default for LiveSyncStatus {
    fn default() -> Self {
        let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
        let configured = is_any_source_configured(&cfg);
        Self {
            enabled: cfg.auto_sync_enabled,
            interval_secs: cfg.auto_sync_interval_secs.clamp(3, 300),
            state: if !configured {
                "unconfigured".to_string()
            } else if cfg.auto_sync_enabled {
                "watching".to_string()
            } else {
                "paused".to_string()
            },
            last_checked_at_ms: None,
            last_sync_at_ms: None,
            last_new_messages: 0,
            last_new_moments: 0,
            last_archived_media: 0,
            last_error: None,
            watcher_cycles: 0,
        }
    }
}

/// Thread-safe handle managed by Tauri to query, wake, or force-run live synchronization.
#[derive(Clone)]
pub struct LiveSyncController {
    status: Arc<std::sync::Mutex<LiveSyncStatus>>,
    sync_lock: Arc<Mutex<()>>,
    wake: Arc<Notify>,
    moments_wake: Arc<Notify>,
    force_requested: Arc<AtomicBool>,
    last_full_snapshot_ms: Arc<AtomicI64>,
}

impl Default for LiveSyncController {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveSyncController {
    #[must_use]
    pub fn new() -> Self {
        Self {
            status: Arc::new(std::sync::Mutex::new(LiveSyncStatus::default())),
            sync_lock: Arc::new(Mutex::new(())),
            wake: Arc::new(Notify::new()),
            moments_wake: Arc::new(Notify::new()),
            force_requested: Arc::new(AtomicBool::new(false)),
            last_full_snapshot_ms: Arc::new(AtomicI64::new(Utc::now().timestamp_millis())),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> LiveSyncStatus {
        self.status.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Wakes the background loop immediately after configuration edits.
    pub fn notify_config_changed(&self) {
        self.notify_moments_archive();
        self.wake.notify_one();
    }

    /// Queues a low-priority Moments media archive pass without blocking message sync.
    pub fn notify_moments_archive(&self) {
        self.moments_wake.notify_one();
    }

    /// Requests an immediate incremental sync pass (even if fingerprint looks unchanged).
    pub fn request_immediate_sync(&self) {
        self.force_requested.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    fn update_status<F>(&self, app: &AppHandle, f: F) -> LiveSyncStatus
    where
        F: FnOnce(&mut LiveSyncStatus),
    {
        let next = {
            let mut guard = self.status.lock().expect("live sync status mutex");
            f(&mut guard);
            guard.clone()
        };
        let _ = app.emit("mosu:live-sync-status", &next);
        next
    }
}

fn is_any_source_configured(cfg: &GuiConfig) -> bool {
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
    has_wc || has_qq
}

fn qqnt_fingerprint(db_path: &str) -> String {
    let p = Path::new(db_path.trim());
    let mut parts = Vec::new();
    for cand in [
        p.to_path_buf(),
        Path::new(&format!("{}-wal", p.display())).to_path_buf(),
    ] {
        if let Ok(meta) = std::fs::metadata(&cand) {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0u128, |d| d.as_nanos());
            parts.push(format!("{}:{mtime}", meta.len()));
        }
    }
    parts.join("|")
}

/// Spawns the lightweight background live-sync daemon inside Tauri's async runtime.
pub fn spawn_live_sync_watcher(app: AppHandle) {
    // Skip watcher in headless demo/screenshot runs when explicitly requested.
    if std::env::var("MOSU_DISABLE_LIVE_SYNC")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return;
    }

    // Dedicated low-priority background queue for archiving newly discovered Moments media
    // so HTTP image/video fetches never block real-time chat message synchronization.
    let moments_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let ctrl = moments_app.state::<LiveSyncController>().inner().clone();
        // Keep the independent service idle even during privacy lock / demo mode.
        #[cfg(target_os = "linux")]
        let _lease = mosu_desktop_core::moments_archive::watcher_lease(&backend::mosu_home())
            .and_then(|file| {
                file.lock_shared()?;
                Ok(file)
            });
        let mut queue = MomentsArchiveQueue::default();
        ctrl.notify_moments_archive();
        loop {
            // Wake even on an idle index so transient network errors can heal.
            let _ = tokio::time::timeout(queue.next_wait(), ctrl.moments_wake.notified()).await;

            let Ok(cfg) = GuiConfig::load_from(backend::default_config_path()) else {
                continue;
            };
            let runtime = moments_app.state::<AppRuntimeState>();
            let index_path = resolve_index_path();
            if runtime.is_media_blocked()
                || runtime.using_demo_fallback()
                || !cfg.moments_download_media
                || !index_path.is_file()
            {
                continue;
            }
            let Ok(rep) = queue
                .run(index_path.clone(), backend::mosu_home(), true, 3)
                .await
            else {
                continue;
            };
            if queue.more {
                ctrl.notify_moments_archive();
            }
            if rep.updated_moments > 0 || rep.failed_files > 0 || rep.cached_files > 0 {
                let _ = moments_app.emit("mosu:moments-archived", &rep);
            }
            if rep.updated_moments > 0 {
                ctrl.update_status(&moments_app, |s| {
                    s.last_archived_media = rep.archived_files;
                });
                let db_clone = index_path.clone();
                if let Ok(Ok(update)) = tokio::task::spawn_blocking(move || {
                    load_lightweight_sessions_update(&db_clone, true)
                })
                .await
                {
                    let _ = moments_app.emit("mosu:sessions-updated", &update);
                }
            }
        }
    });

    tauri::async_runtime::spawn(async move {
        let ctrl = app.state::<LiveSyncController>().inner().clone();
        let mut last_wc_fp: Option<String> = None;
        let mut last_qq_fp: Option<String> = None;

        // Short startup settle delay so initial UI render stays instant
        tokio::time::sleep(Duration::from_secs(2)).await;

        loop {
            let cfg = GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
            let interval = cfg.auto_sync_interval_secs.clamp(3, 300);
            let forced = ctrl.force_requested.swap(false, Ordering::SeqCst);

            let wc_dir = cfg
                .db_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && Path::new(s).exists())
                .map(ToOwned::to_owned);
            let qq_path = cfg
                .qqnt_db_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && Path::new(s).exists())
                .map(ToOwned::to_owned);

            if wc_dir.is_none() && qq_path.is_none() {
                ctrl.update_status(&app, |s| {
                    s.enabled = cfg.auto_sync_enabled;
                    s.interval_secs = interval;
                    s.state = "unconfigured".to_string();
                    s.last_checked_at_ms = Some(Utc::now().timestamp_millis());
                });
            } else if !cfg.auto_sync_enabled && !forced {
                ctrl.update_status(&app, |s| {
                    s.enabled = false;
                    s.interval_secs = interval;
                    s.state = "paused".to_string();
                    s.last_checked_at_ms = Some(Utc::now().timestamp_millis());
                });
            } else {
                let cur_wc_fp = wc_dir
                    .as_deref()
                    .map(|d| WeChatDataSource::db_fingerprint(Path::new(d)));
                let cur_qq_fp = qq_path.as_deref().map(qqnt_fingerprint);

                let wc_changed = forced || (cur_wc_fp.is_some() && cur_wc_fp != last_wc_fp);
                let qq_changed = forced || (cur_qq_fp.is_some() && cur_qq_fp != last_qq_fp);

                if wc_changed || qq_changed {
                    // Debounce automatic triggers briefly so WeChat finishes flushing WAL frames
                    if !forced && last_wc_fp.is_some() {
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                    }
                    let _ = run_sync_pass(&app, &ctrl, &cfg, wc_changed, qq_changed).await;
                    // Refresh fingerprints AFTER syncing so our own pass doesn't retrigger
                    last_wc_fp = wc_dir
                        .as_deref()
                        .map(|d| WeChatDataSource::db_fingerprint(Path::new(d)));
                    last_qq_fp = qq_path.as_deref().map(qqnt_fingerprint);
                } else {
                    ctrl.update_status(&app, |s| {
                        s.enabled = cfg.auto_sync_enabled;
                        s.interval_secs = interval;
                        if s.state != "error" {
                            s.state = "watching".to_string();
                        }
                        s.last_checked_at_ms = Some(Utc::now().timestamp_millis());
                        s.watcher_cycles = s.watcher_cycles.saturating_add(1);
                    });
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
                _ = ctrl.wake.notified() => {}
            }
        }
    });
}

/// Runs one serialized incremental sync pass (safe to invoke from both background watcher
/// and manual "立即增量同步" command).
pub async fn run_sync_pass(
    app: &AppHandle,
    ctrl: &LiveSyncController,
    cfg: &GuiConfig,
    sync_wc: bool,
    sync_qq: bool,
) -> Result<LiveSyncStatus, String> {
    let _guard = ctrl.sync_lock.lock().await;
    let interval = cfg.auto_sync_interval_secs.clamp(3, 300);
    ctrl.update_status(app, |s| {
        s.enabled = cfg.auto_sync_enabled;
        s.interval_secs = interval;
        s.state = "syncing".to_string();
        s.last_checked_at_ms = Some(Utc::now().timestamp_millis());
    });

    let index_path = resolve_index_path();
    let mut total_msgs = 0usize;
    let mut total_moments = 0usize;
    let mut last_err: Option<String> = None;

    if sync_wc
        && let Some(dir) = cfg
            .db_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let key = cfg
            .key_hex
            .clone()
            .or_else(|| cfg.passphrase.clone())
            .unwrap_or_default();
        let img_key = cfg.img_key_hex.clone().unwrap_or_default();
        match backend::sync_wechat_source_async(dir.to_string(), key, img_key, index_path.clone())
            .await
        {
            Ok(res) => {
                total_msgs += res.stats.messages_upserted;
                total_moments += res.stats.moments_upserted;
                if cfg.moments_download_media && res.stats.moments_upserted > 0 {
                    ctrl.notify_moments_archive();
                }
                let _ = app.emit("mosu:freshness-changed", "wechat");
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
    }

    if sync_qq
        && let Some(dbp) = cfg
            .qqnt_db_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let key = cfg.qqnt_key.clone().unwrap_or_default();
        match backend::sync_qqnt_source_async(dbp.to_string(), key, index_path.clone()).await {
            Ok(res) => {
                total_msgs += res.stats.messages_upserted;
                total_moments += res.stats.moments_upserted;
                let _ = app.emit("mosu:freshness-changed", "qqnt");
            }
            Err(e) => {
                last_err = Some(match last_err {
                    Some(prev) => format!("{prev}；{e}"),
                    None => e,
                });
            }
        }
    }

    let runtime = app.state::<AppRuntimeState>();
    // Fast lightweight hot-reload (<3 ms): push updated session list, freshness, and
    // newly ingested moments immediately so ChatView updates seamlessly without scanning
    // 690k+ rows for full analytics. Full analytics refresh is throttled to once per 5 min.
    let now = Utc::now().timestamp_millis();
    if index_path.is_file() {
        let was_demo_fallback = runtime.using_demo_fallback();
        let db_clone = index_path.clone();
        let include_moments = total_moments > 0;
        if let Ok(Ok(update)) = tokio::task::spawn_blocking(move || {
            load_lightweight_sessions_update(&db_clone, include_moments)
        })
        .await
        {
            let _ = app.emit("mosu:sessions-updated", &update);
        }

        let prev_full_ms = ctrl.last_full_snapshot_ms.load(Ordering::Relaxed);
        let analytics_due = was_demo_fallback
            || ((total_msgs > 0 || total_moments > 0)
                && now.saturating_sub(prev_full_ms) >= FULL_ANALYTICS_THROTTLE_SECS * 1000);
        if analytics_due {
            let rdir = runs_dir();
            let db_clone = index_path.clone();
            if let Ok(Ok(snap)) = tokio::task::spawn_blocking(move || {
                mosu_desktop_core::services::snapshot::load_snapshot(&db_clone, &rdir, false)
            })
            .await
            {
                ctrl.last_full_snapshot_ms.store(now, Ordering::Relaxed);
                runtime.update_from_snapshot(&snap, None);
                let ui = runtime.global_ui_state();
                let _ = app.emit("mosu:index-reloaded", &ui);
            }
        }
    }

    let final_status = ctrl.update_status(app, |s| {
        s.enabled = cfg.auto_sync_enabled;
        s.interval_secs = interval;
        s.last_checked_at_ms = Some(now);
        s.watcher_cycles = s.watcher_cycles.saturating_add(1);
        if let Some(err) = &last_err {
            s.state = "error".to_string();
            s.last_error = Some(err.clone());
        } else {
            s.state = if cfg.auto_sync_enabled {
                "watching".to_string()
            } else {
                "paused".to_string()
            };
            s.last_sync_at_ms = Some(now);
            s.last_new_messages = total_msgs;
            s.last_new_moments = total_moments;
            s.last_error = None;
        }
    });

    if let Some(err) = last_err {
        Err(err)
    } else {
        Ok(final_status)
    }
}
