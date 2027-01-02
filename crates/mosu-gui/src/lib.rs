//! Mosu Tauri 2 native desktop host:
//! - Single source of truth state synchronized across detached windows via Tauri events
//! - Custom `mosu-media://` protocol for decrypted media & SILK->WAV audio streaming
//! - System tray residency + always-on-top reminder window + multi-window privacy lock

mod agent_session;
pub mod commands;
mod diary;
pub mod media_protocol;
mod mindloop;
mod model_routes;
mod pi;
pub mod state;
pub mod sync_watcher;
pub mod windows;

use tauri::{Emitter, Manager, WindowEvent};

use crate::state::AppRuntimeState;
use crate::sync_watcher::LiveSyncController;

/// Launches the Tauri 2 desktop workbench.
pub fn run() {
    if let Err(err) = agent_session::recover_at_startup(&state::ai_db_path()) {
        eprintln!("管家会话启动恢复失败：{err}");
    }
    let runtime_state = AppRuntimeState::initialize();
    let live_sync = LiveSyncController::new();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(pi::workspaces::WorkspaceState(
            pi::workspaces::WorkspaceStore::open(
                mosu_desktop_core::backend::mosu_home().join("pi-workspaces.json"),
            ),
        ))
        .manage(pi::mcp::Store::open(
            mosu_desktop_core::backend::mosu_home().join("pi-mcp.json"),
        ))
        .manage(pi::schedule::Scheduler::open(
            mosu_desktop_core::backend::mosu_home().join("pi-schedules.json"),
        ))
        .manage(pi::approval::ApprovalBroker::new())
        .manage(runtime_state)
        .manage(live_sync)
        .register_asynchronous_uri_scheme_protocol("mosu-media", media_protocol::handle_request)
        .setup(|app| {
            windows::apply_app_icon(app.handle());
            windows::restore_main_window_geometry(app.handle());
            windows::setup_tray(app.handle())?;
            sync_watcher::spawn_live_sync_watcher(app.handle().clone());
            diary::start_timer(app.handle().clone());
            pi::schedule::start(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
                        if let Some(wv) = window.app_handle().get_webview_window("main") {
                            windows::save_main_window_geometry(&wv);
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        if let Some(wv) = window.app_handle().get_webview_window("main") {
                            windows::save_main_window_geometry(&wv);
                        }
                        let app = window.app_handle();
                        let cfg = mosu_desktop_core::backend::GuiConfig::load_from(
                            mosu_desktop_core::backend::default_config_path(),
                        )
                        .unwrap_or_default();
                        let state = app.state::<AppRuntimeState>();
                        let force_quit = state.is_quitting();
                        if !force_quit && cfg.close_to_tray {
                            api.prevent_close();
                            let _ = window.hide();
                            let first_time = !cfg.tray_hint_shown;
                            if first_time {
                                let mut updated = cfg.clone();
                                updated.tray_hint_shown = true;
                                let _ = updated.save_checked_to(
                                    &mosu_desktop_core::backend::default_config_path(),
                                    &cfg,
                                );
                            }
                            let _ = app.emit(
                                "mosu:tray-minimized",
                                serde_json::json!({ "first_time": first_time }),
                            );
                        } else {
                            state.mark_quitting();
                            for (_, win) in app.webview_windows() {
                                if win.label() != "main" {
                                    let _ = win.close();
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap_app,
            commands::reload_snapshot,
            commands::get_global_ui_state,
            commands::set_theme_mode,
            commands::set_demo_mode,
            commands::toggle_privacy_lock,
            commands::open_detached_window,
            commands::quit_app,
            commands::load_session_messages,
            commands::load_message_context,
            commands::load_session_date,
            commands::search_messages,
            commands::suggest_replies,
            commands::open_media_external,
            commands::open_external_url,
            commands::inspect_dropped_path,
            commands::execute_readonly_sql,
            commands::list_agent_conversations,
            commands::create_agent_conversation,
            commands::get_agent_conversation_detail,
            commands::update_agent_draft,
            commands::update_agent_scope,
            commands::rename_agent_conversation,
            commands::set_agent_conversation_archived,
            commands::set_agent_conversation_pinned,
            commands::delete_agent_conversation,
            commands::send_agent_turn,
            commands::retry_agent_turn,
            commands::stop_agent_turn,
            pi::approval::resolve_pi_approval,
            commands::load_agent_run_record,
            commands::list_agent_legacy_runs,
            commands::export_agent_run_markdown,
            commands::execute_agent_action,
            commands::query_attachments,
            commands::preview_attachment_copy,
            commands::execute_attachment_copy,
            commands::compute_analytics,
            commands::summarize_analytics,
            commands::export_annual_report,
            commands::load_moments_page,
            commands::query_moments,
            commands::get_moments_vault_stats,
            commands::open_moments_vault,
            commands::archive_moments_media,
            commands::export_moments_html_album,
            commands::export_moments_markdown,
            commands::get_live_sync_status,
            commands::trigger_live_sync_now,
            commands::get_notebook,
            diary::diary_day,
            diary::diary_dates,
            diary::diary_period,
            diary::generate_review,
            diary::diary_memories,
            diary::approve_memory,
            diary::forget_memory,
            diary::diary_timer,
            diary::configure_diary_timer,
            diary::diary_drafts,
            diary::discard_draft,
            diary::generate_diary,
            commands::save_diary_note,
            commands::append_diary_note,
            commands::delete_diary_note,
            commands::export_diary_svg,
            commands::export_diary_markdown,
            commands::add_clip,
            commands::remove_clip,
            commands::save_skill_template,
            commands::delete_skill_template,
            commands::add_reminder,
            commands::complete_reminder,
            commands::delete_reminder,
            commands::build_clone_profile,
            commands::chat_bot_sandbox,
            commands::get_agent_wechat_status,
            commands::set_agent_wechat_paused,
            commands::get_source_freshness,
            commands::scan_local_sources,
            commands::inspect_qqnt_db,
            commands::sync_wechat_source,
            commands::sync_qqnt_source,
            commands::rebuild_index,
            commands::run_chat_export,
            pi::schedule::list_pi_jobs,
            pi::schedule::create_pi_job,
            pi::schedule::modify_pi_job,
            pi::mcp::list_pi_mcp,
            pi::mcp::add_pi_mcp,
            pi::mcp::remove_pi_mcp,
            pi::workspaces::list_pi_workspaces,
            pi::workspaces::add_pi_workspace,
            pi::workspaces::update_pi_workspace,
            pi::workspaces::remove_pi_workspace,
            pi::workspaces::default_pi_workspace,
            commands::get_config,
            commands::save_config,
            commands::detect_llm_models,
            model_routes::preview_model_routes,
            commands::get_mcp_info,
            commands::get_cache_storage_stats,
            commands::cleanup_stale_caches,
            commands::run_system_diagnostics,
            commands::wechat_sticker_cached,
            commands::load_session_media_gallery,
            commands::compute_duo_report,
            commands::export_duo_report_html,
            mindloop::mindloop_probe,
            mindloop::mindloop_request,
            mindloop::mindloop_deliverable_data_url,
            mindloop::mindloop_open_deliverable,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Mosu Tauri desktop application");
}
