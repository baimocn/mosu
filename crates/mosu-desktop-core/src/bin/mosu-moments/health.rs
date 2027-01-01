use super::*;
use chrono::{DateTime, Local};
use mosu_desktop_core::compute_moments_vault_stats;
use serde_json::{Value, json};
use std::io::Write;

fn inspect(home: &Path, state: &str) -> Value {
    let Ok(cfg) = GuiConfig::load_from(backend::default_config_path()) else {
        return json!({"issue":"invalid_config"});
    };
    if !cfg.moments_download_media
        || demo::is_demo_env_enabled()
        || !backend::default_config_path().is_file()
    {
        return json!({"issue":"paused"});
    }
    let source = cfg
        .db_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| snapshot(Path::new(s)))
        .map(|s| s.main.0.max(s.wal.map_or(s.main.0, |v| v.0)));
    let index = cfg.effective_index_path();
    let Ok(stats) = compute_moments_vault_stats(&index, home) else {
        return json!({"issue":"index_unavailable"});
    };
    let latest = IndexStore::open_readonly(&index)
        .ok()
        .and_then(|s| s.query_moments(None, None, None, false, 1, 0).ok())
        .and_then(|(rows, _, _)| rows.first().map(|m| m.timestamp_ms))
        .and_then(DateTime::from_timestamp_millis)
        .map(|t| t.with_timezone(&Local).to_rfc3339());
    json!({
        "issue":issue(cfg.auto_sync_enabled,state,source.and_then(|s|s.elapsed().ok()),stats.pending_media_items),
        "source_modified":source.map(|t|DateTime::<Local>::from(t).to_rfc3339()),
        "latest_post":latest,"posts":stats.total_moments,"media":stats.total_media_items,
        "saved":stats.archived_media_items,"missing":stats.pending_media_items,
        "scheduled":stats.scheduled_items,"waiting":stats.waiting_items,
        "preview_only":stats.preview_only_items
    })
}

fn issue(enabled: bool, state: &str, age: Option<Duration>, missing: usize) -> &'static str {
    if state == "archive busy or failed" {
        return "archive_busy_or_failed";
    }
    if !enabled {
        return "auto_sync_off";
    }
    if state == "source sync failed" {
        return "sync_failed";
    }
    match age {
        None => "source_unavailable_or_clock_skew",
        Some(d) if d.as_secs() >= 24 * 3600 => "source_quiet_24h",
        Some(_) if missing > 0 => "missing_media",
        _ => "ok",
    }
}

pub(super) fn record(home: &Path, state: &str, previous: &mut Value) -> std::io::Result<()> {
    let mut value = inspect(home, state);
    value["owner_state"] = json!(state);
    if value != *previous {
        eprintln!("health={value}");
    }
    let mut tmp = tempfile::NamedTempFile::new_in(home)?;
    let mut report = value.clone();
    report["checked_at"] = json!(Local::now().to_rfc3339());
    writeln!(tmp, "{}", serde_json::to_string_pretty(&report)?)?;
    tmp.persist(home.join("moments-health.json"))?;
    *previous = value;
    Ok(())
}

#[test]
fn idle_source_is_not_sync_failure() {
    let age = Some(Duration::from_secs(86400));
    assert_eq!(issue(true, "desktop", age, 1), "source_quiet_24h");
    assert_eq!(issue(true, "source sync failed", age, 0), "sync_failed");
    assert_eq!(issue(false, "desktop", None, 0), "auto_sync_off");
    assert_eq!(
        issue(true, "watching", None, 0),
        "source_unavailable_or_clock_skew"
    );
    assert_eq!(
        issue(true, "watching", Some(Duration::ZERO), 2),
        "missing_media"
    );
    assert_eq!(issue(true, "watching", Some(Duration::ZERO), 0), "ok");
}
