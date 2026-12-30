//! Multi-window management (detached chat, agent, media lightbox, always-on-top reminder)
//! and system tray residency with cross-window event broadcasting.

use serde::{Deserialize, Serialize};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use crate::state::AppRuntimeState;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedWindowGeometry {
    width: u32,
    height: u32,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
    #[serde(default)]
    maximized: bool,
}

fn window_state_path() -> std::path::PathBuf {
    mosu_desktop_core::backend::mosu_home().join("window-state.json")
}

/// Restores saved main window size/position from `~/.mosu/window-state.json` within safe bounds.
pub fn restore_main_window_geometry(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let Ok(raw) = std::fs::read_to_string(window_state_path()) else {
        return;
    };
    let Ok(saved) = serde_json::from_str::<SavedWindowGeometry>(&raw) else {
        return;
    };
    if (720..=3840).contains(&saved.width) && (520..=2160).contains(&saved.height) {
        let _ = win.set_size(PhysicalSize::new(saved.width, saved.height));
    }
    if let (Some(x), Some(y)) = (saved.x, saved.y)
        && (-200..=3840).contains(&x)
        && (-200..=2160).contains(&y)
    {
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
    if saved.maximized {
        let _ = win.maximize();
    }
}

/// Persists current main window geometry to `~/.mosu/window-state.json`.
pub fn save_main_window_geometry(win: &WebviewWindow) {
    if win.label() != "main" {
        return;
    }
    let Ok(size) = win.inner_size() else {
        return;
    };
    if size.width < 720 || size.height < 520 {
        return;
    }
    let pos = win.outer_position().ok();
    let maximized = win.is_maximized().unwrap_or(false);
    let state = SavedWindowGeometry {
        width: size.width,
        height: size.height,
        x: pos.map(|p| p.x),
        y: pos.map(|p| p.y),
        maximized,
    };
    let path = window_state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&state) {
        let _ = std::fs::write(path, json);
    }
}

/// Request payload for opening or focusing a detached desktop window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetachedWindowRequest {
    /// `"chat"`, `"agent"`, `"media"`, or `"reminder"`.
    pub kind: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub media_url: Option<String>,
    #[serde(default)]
    pub media_meta: Option<String>,
}

/// Applies the embedded high-resolution Mosu brand icon to the main window (and tray).
pub fn apply_app_icon(app: &AppHandle) {
    if let Ok(icon) = Image::from_bytes(include_bytes!("../assets/mosu-256.png"))
        && let Some(win) = app.get_webview_window("main")
    {
        let _ = win.set_icon(icon);
    }
}

/// Sets up the Mosu system tray icon and context menu.
pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show_main = MenuItem::with_id(app, "tray_show_main", "打开主工作台", true, None::<&str>)?;
    let open_reminder = MenuItem::with_id(
        app,
        "tray_open_reminder",
        "打开置顶提醒窗",
        true,
        None::<&str>,
    )?;
    let toggle_lock = MenuItem::with_id(
        app,
        "tray_toggle_lock",
        "一键隐私遮挡 (Ctrl+L)",
        true,
        None::<&str>,
    )?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "tray_quit", "彻底退出 墨溯 Mosu", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[&show_main, &open_reminder, &toggle_lock, &sep, &quit],
    )?;
    let icon = Image::from_bytes(include_bytes!("../assets/mosu-64.png"))?;

    TrayIconBuilder::with_id("mosu-tray")
        .icon(icon)
        .tooltip("墨溯 Mosu · 本地个人记忆工作台")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray_show_main" => show_main_window(app),
            "tray_open_reminder" => {
                let _ = open_or_focus_window(
                    app,
                    DetachedWindowRequest {
                        kind: "reminder".to_string(),
                        title: Some("桌面小憩 · 提醒".to_string()),
                        source: None,
                        session_id: None,
                        message_id: None,
                        conversation_id: None,
                        media_url: None,
                        media_meta: None,
                    },
                );
            }
            "tray_toggle_lock" => {
                let state = app.state::<AppRuntimeState>();
                let updated = state.toggle_privacy_lock(None);
                broadcast_ui_state(app, &updated);
            }
            "tray_quit" => {
                let state = app.state::<AppRuntimeState>();
                state.mark_quitting();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

/// Restores and focuses the main workbench window.
pub fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Broadcasts global UI state changes (theme, demo mode, privacy lock) to every open window
/// and adjusts window titles during privacy lock.
pub fn broadcast_ui_state(app: &AppHandle, ui: &crate::state::GlobalUiState) {
    for (label, win) in app.webview_windows() {
        if ui.privacy_locked {
            let _ = win.set_title("Mosu");
        } else if label == "main" {
            let _ = win.set_title("墨溯 Mosu");
        } else if label == "mosu-reminder" {
            let _ = win.set_title("桌面小憩 · 提醒");
        }
    }
    let _ = app.emit("mosu:state-changed", ui);
}

/// Opens a detached Tauri window (or focuses and updates an existing one of that kind).
pub fn open_or_focus_window(app: &AppHandle, req: DetachedWindowRequest) -> Result<String, String> {
    if matches!(req.kind.as_str(), "settings" | "data") {
        let window = app.get_webview_window("main").ok_or("主工作台不可用")?;
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        window
            .emit("mosu:window-navigate", &req)
            .map_err(|e| e.to_string())?;
        return Ok("main".to_string());
    }
    let (label, default_title, width, height, min_w, min_h, always_on_top) = match req.kind.as_str()
    {
        "chat" => (
            "mosu-chat".to_string(),
            "墨溯 · 独立聊天窗".to_string(),
            1040.0,
            760.0,
            640.0,
            480.0,
            false,
        ),
        "agent" => (
            "mosu-agent".to_string(),
            "墨溯 · 独立 IM 管家".to_string(),
            1080.0,
            780.0,
            680.0,
            500.0,
            false,
        ),
        "media" => (
            "mosu-media".to_string(),
            "墨溯 · 图片与媒体查看".to_string(),
            920.0,
            720.0,
            480.0,
            380.0,
            false,
        ),
        "reminder" => (
            "mosu-reminder".to_string(),
            "桌面小憩 · 提醒".to_string(),
            360.0,
            520.0,
            320.0,
            420.0,
            true,
        ),
        other => return Err(format!("不支持的独立窗口类型：{other}")),
    };

    let state = app.state::<AppRuntimeState>();
    let locked = state.global_ui_state().privacy_locked;
    let title = if locked {
        "Mosu".to_string()
    } else {
        req.title.clone().unwrap_or(default_title)
    };

    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.set_title(&title);
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        let _ = existing.emit("mosu:window-navigate", &req);
        return Ok(label);
    }

    let mut params = Vec::new();
    params.push(format!("window={}", req.kind));
    if let Some(v) = &req.source {
        params.push(format!("source={}", encode_param(v)));
    }
    if let Some(v) = &req.session_id {
        params.push(format!("sessionId={}", encode_param(v)));
    }
    if let Some(v) = &req.message_id {
        params.push(format!("messageId={}", encode_param(v)));
    }
    if let Some(v) = &req.conversation_id {
        params.push(format!("conversationId={}", encode_param(v)));
    }
    if let Some(v) = &req.media_url {
        params.push(format!("mediaUrl={}", encode_param(v)));
    }
    if let Some(v) = &req.media_meta {
        params.push(format!("mediaMeta={}", encode_param(v)));
    }

    let url_str = format!("index.html?{}", params.join("&"));
    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url_str.into()))
        .title(&title)
        .inner_size(width, height)
        .min_inner_size(min_w, min_h)
        .always_on_top(always_on_top)
        .center()
        .build()
        .map_err(|e| format!("创建独立窗口失败：{e}"))?;

    if let Ok(icon) = Image::from_bytes(include_bytes!("../assets/mosu-256.png")) {
        let _ = win.set_icon(icon);
    }

    let _ = win.show();
    let _ = win.set_focus();
    Ok(label)
}

fn encode_param(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}
