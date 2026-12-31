//! Shared backend runtime state synchronized across all Tauri windows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use mosu_agent::CancellationHandle;
use mosu_desktop_core::{Archive, LoadedSnapshot, backend, notebook, samples};
use mosu_model::{Message as ChatMessage, Session};
use serde::{Deserialize, Serialize};

/// Cross-window synchronized UI state broadcast via `mosu:state-changed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalUiState {
    pub theme: String,
    pub demo_mode: bool,
    pub privacy_locked: bool,
    pub using_demo_fallback: bool,
    pub start_tab: Option<String>,
    pub archive_error: Option<String>,
    pub mosu_home: String,
    pub index_path: String,
    pub version: String,
    pub close_to_tray: bool,
}

#[derive(Debug)]
struct InnerState {
    theme: String,
    demo_mode: bool,
    privacy_locked: bool,
    using_demo_fallback: bool,
    archive_error: Option<String>,
    db_path: PathBuf,
    sample_sessions: Vec<Session>,
    sample_messages: Vec<ChatMessage>,
    active_cancellations: HashMap<String, CancellationHandle>,
}

/// Process-wide singleton managed by Tauri (`app.manage(...)`).
pub struct AppRuntimeState {
    inner: Mutex<InnerState>,
    quitting: AtomicBool,
}

impl AppRuntimeState {
    #[must_use]
    pub fn initialize() -> Self {
        let env_demo = std::env::var("MOSU_DEMO")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let env_theme = std::env::var("MOSU_GUI_START_THEME")
            .ok()
            .filter(|v| v == "dark" || v == "light");

        let db_path = resolve_index_path();
        let is_sample = !db_path.exists();
        let nb_path = notebook::notebook_path(&backend::mosu_home(), is_sample);
        let nb = notebook::load_notebook(&nb_path);
        let theme = env_theme.unwrap_or_else(|| {
            if nb.book.night {
                "dark".to_string()
            } else {
                "light".to_string()
            }
        });

        let sample = samples::build_sample_snapshot();

        Self {
            inner: Mutex::new(InnerState {
                theme,
                demo_mode: env_demo,
                privacy_locked: false,
                using_demo_fallback: is_sample,
                archive_error: None,
                db_path,
                sample_sessions: sample.sessions,
                sample_messages: sample.all_messages,
                active_cancellations: HashMap::new(),
            }),
            quitting: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    pub fn mark_quitting(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn global_ui_state(&self) -> GlobalUiState {
        let guard = self.inner.lock().expect("state lock");
        let cfg = backend::GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
        GlobalUiState {
            theme: guard.theme.clone(),
            demo_mode: guard.demo_mode,
            privacy_locked: guard.privacy_locked,
            using_demo_fallback: guard.using_demo_fallback,
            start_tab: std::env::var("MOSU_GUI_START_TAB").ok(),
            archive_error: guard.archive_error.clone(),
            mosu_home: backend::mosu_home().display().to_string(),
            index_path: guard.db_path.display().to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            close_to_tray: cfg.close_to_tray,
        }
    }

    pub fn set_theme(&self, theme: String) -> GlobalUiState {
        let normalized = if theme == "dark" { "dark" } else { "light" }.to_string();
        let is_sample = {
            let mut guard = self.inner.lock().expect("state lock");
            guard.theme = normalized.clone();
            guard.using_demo_fallback
        };
        let nb_path = notebook::notebook_path(&backend::mosu_home(), is_sample);
        let mut loaded = notebook::load_notebook(&nb_path);
        if loaded.problem.is_none() {
            loaded.book.night = normalized == "dark";
            let _ = notebook::save_notebook(&nb_path, &loaded.book);
        }
        self.global_ui_state()
    }

    pub fn set_demo_mode(&self, enabled: bool) -> GlobalUiState {
        {
            let mut guard = self.inner.lock().expect("state lock");
            guard.demo_mode = enabled;
        }
        self.global_ui_state()
    }

    pub fn toggle_privacy_lock(&self, explicit: Option<bool>) -> GlobalUiState {
        {
            let mut guard = self.inner.lock().expect("state lock");
            guard.privacy_locked = explicit.unwrap_or(!guard.privacy_locked);
        }
        self.global_ui_state()
    }

    #[must_use]
    pub fn is_media_blocked(&self) -> bool {
        let guard = self.inner.lock().expect("state lock");
        guard.demo_mode || guard.privacy_locked
    }

    pub fn update_from_snapshot(&self, snapshot: &LoadedSnapshot, archive_error: Option<String>) {
        let mut guard = self.inner.lock().expect("state lock");
        guard.db_path = resolve_index_path();
        guard.using_demo_fallback = snapshot.using_demo_fallback;
        guard.archive_error = archive_error;
        if snapshot.using_demo_fallback {
            guard.sample_sessions = snapshot.sessions.clone();
            guard.sample_messages = snapshot.all_messages.clone();
        }
    }

    #[must_use]
    pub fn archive(&self) -> Archive {
        let guard = self.inner.lock().expect("state lock");
        if guard.using_demo_fallback {
            Archive::Sample(guard.sample_messages.clone())
        } else {
            Archive::Index(guard.db_path.clone())
        }
    }

    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.inner.lock().expect("state lock").db_path.clone()
    }

    #[must_use]
    pub fn using_demo_fallback(&self) -> bool {
        self.inner.lock().expect("state lock").using_demo_fallback
    }

    #[must_use]
    pub fn demo_mode(&self) -> bool {
        self.inner.lock().expect("state lock").demo_mode
    }

    #[must_use]
    pub fn sample_sessions(&self) -> Vec<Session> {
        self.inner
            .lock()
            .expect("state lock")
            .sample_sessions
            .clone()
    }

    #[must_use]
    pub fn sample_messages(&self) -> Vec<ChatMessage> {
        self.inner
            .lock()
            .expect("state lock")
            .sample_messages
            .clone()
    }

    pub fn register_cancellation(&self, conversation_id: String, handle: CancellationHandle) {
        let mut guard = self.inner.lock().expect("state lock");
        if let Some(prev) = guard.active_cancellations.insert(conversation_id, handle) {
            prev.cancel();
        }
    }

    pub fn cancel_conversation(&self, conversation_id: &str) -> bool {
        let mut guard = self.inner.lock().expect("state lock");
        if let Some(handle) = guard.active_cancellations.remove(conversation_id) {
            handle.cancel();
            true
        } else {
            false
        }
    }

    pub fn clear_cancellation(&self, conversation_id: &str) {
        let mut guard = self.inner.lock().expect("state lock");
        guard.active_cancellations.remove(conversation_id);
    }
}

#[must_use]
pub fn resolve_index_path() -> PathBuf {
    let cfg = backend::GuiConfig::load_from(backend::default_config_path()).unwrap_or_default();
    if let Some(raw) = cfg.index_path.filter(|s| !s.trim().is_empty()) {
        return PathBuf::from(raw.trim());
    }
    backend::default_index_db_path()
}

#[must_use]
pub fn ai_db_path() -> PathBuf {
    backend::mosu_home().join("ai.db")
}

#[must_use]
pub fn runs_dir() -> PathBuf {
    backend::mosu_home().join("runs")
}

/// An explicit destination applies only to this export. Never silently redirect
/// private records to another folder when a configured path is invalid.
pub fn exports_dir(requested: Option<String>) -> Result<PathBuf, String> {
    let chosen = match requested {
        Some(dir) => Some(dir),
        None => backend::GuiConfig::load()?.export_dir,
    };
    match chosen {
        Some(dir) => validate_export_dir(dir),
        None => Ok(backend::mosu_home().join("exports")),
    }
}

fn validate_export_dir(dir: String) -> Result<PathBuf, String> {
    let path = PathBuf::from(dir);
    if !path.is_absolute() {
        return Err("请填写完整的导出路径，或点击「选择目录」。".into());
    }
    if path.is_file() {
        return Err("导出路径指向了文件，请选择文件夹。".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_directory_accepts_unicode_and_rejects_relative_paths_and_files() {
        let dir = std::env::temp_dir().join("导出 测试");
        assert_eq!(exports_dir(Some(dir.display().to_string())).unwrap(), dir);
        for invalid in ["", "   ", "relative/path", "~/folder"] {
            assert!(exports_dir(Some(invalid.into())).is_err());
        }
        let file = std::env::current_exe().unwrap();
        assert!(exports_dir(Some(file.display().to_string())).is_err());
    }
}
