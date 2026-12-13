pub mod autostart;
pub mod bridge;
pub mod commands;
pub mod scheduler;
pub mod secrets;
pub mod state;
pub mod tray;

use std::path::PathBuf;

use ambra_core::dto::AppHealthDto;
use ambra_core::{AmbraError, AppPaths};
use tauri::{Manager, State};

use crate::state::AppState;

#[tauri::command]
async fn app_health(state: State<'_, AppState>) -> Result<AppHealthDto, AmbraError> {
    Ok(state.health().await)
}

#[tauri::command]
fn pet_set_desktop_window(app: tauri::AppHandle, open: bool) -> Result<bool, AmbraError> {
    Ok(tray::set_desktop_pet_window_open(&app, open))
}

#[tauri::command]
fn pet_is_desktop_window_open(app: tauri::AppHandle) -> Result<bool, AmbraError> {
    let visible = app
        .get_webview_window("desktop-pet")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    Ok(visible)
}

fn resolve_runtime_paths(app: &tauri::App) -> AppPaths {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));

    let app_data_dir = app
        .path()
        .data_dir()
        .unwrap_or_else(|_| std::env::temp_dir());
    let local_app_data_dir = app
        .path()
        .local_data_dir()
        .unwrap_or_else(|_| app_data_dir.clone());

    AppPaths::resolve(&exe_dir, &app_data_dir, &local_app_data_dir)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
            let paths = resolve_runtime_paths(app);
            let app_state = AppState::load_or_init(paths)?;
            app_state.set_app_handle(app.handle());

            let (configured_vault, global_shortcut, launch_on_startup) =
                tauri::async_runtime::block_on(async {
                    let cfg = app_state.get_config().await;
                    (
                        cfg.vault_path,
                        cfg.global_capture_shortcut,
                        cfg.launch_on_startup,
                    )
                });
            if launch_on_startup {
                if let Err(err) = autostart::sync_current_exe_autostart(true) {
                    eprintln!("[Ambra] Windows autostart sync warning: {err}");
                }
            }
            if let Some(vault_path_str) = configured_vault {
                let vault_path = PathBuf::from(&vault_path_str);
                if vault_path.is_dir() {
                    let app_handle = app.handle().clone();
                    let _ = tauri::async_runtime::block_on(async {
                        app_state
                            .open_vault_runtime(&vault_path, false, Some(&app_handle))
                            .await
                    });
                }
            }

            let app_handle_for_bridge = app.handle().clone();
            if let Err(err) = tauri::async_runtime::block_on(async {
                app_state
                    .start_or_restart_bridge(Some(app_handle_for_bridge))
                    .await
            }) {
                eprintln!("[Ambra] Local HTTP bridge startup warning: {err}");
            }

            app.manage(app_state);
            if let Some(state) = app.try_state::<AppState>() {
                commands::customization::allow_pack_asset_scope(app.handle(), &state);
            }
            tray::setup_tray(app)?;
            tray::register_global_capture_shortcut(app, &global_shortcut);
            Ok(())
        })
        .on_window_event(tray::handle_window_event)
        .invoke_handler(tauri::generate_handler![
            app_health,
            pet_set_desktop_window,
            pet_is_desktop_window_open,
            commands::settings::settings_get,
            commands::settings::settings_update,
            commands::settings::ai_set_secret,
            commands::settings::ai_has_secret,
            commands::settings::ai_test_connection,
            commands::settings::ai_detect_local_ollama,
            commands::settings::bridge_get_connection_info,
            commands::settings::bridge_regenerate_token,
            commands::settings::privacy_test_redaction,
            commands::settings::privacy_get_audit_log,
            commands::settings::privacy_clear_audit_log,
            commands::vault::vault_open_or_create,
            commands::vault::vault_get_tree,
            commands::vault::vault_read_doc,
            commands::vault::vault_write_doc,
            commands::vault::vault_create_doc,
            commands::vault::vault_delete_doc,
            commands::vault::vault_rename_doc,
            commands::vault::vault_create_folder,
            commands::vault::vault_rename_folder,
            commands::vault::vault_save_attachment,
            commands::vault::vault_search_hybrid,
            commands::vault::vault_get_graph,
            commands::vault::editor_set_active_doc,
            commands::vault::vault_import_legacy,
            commands::memory::memory_list,
            commands::memory::memory_list_candidates,
            commands::memory::memory_promote_candidate,
            commands::memory::memory_reject_candidate,
            commands::memory::memory_forget,
            commands::memory::memory_get_evolution_chain,
            commands::memory::memory_get_mental_model,
            commands::memory::memory_export_overview_md,
            commands::memory::onboarding_save_life_interview,
            commands::companion::chat_list_sessions,
            commands::companion::chat_create_session,
            commands::companion::chat_get_messages,
            commands::companion::chat_send_message,
            commands::companion::chat_interject_roundtable,
            commands::companion::chat_steer_turn,
            commands::companion::chat_followup_turn,
            commands::companion::chat_cancel_turn,
            commands::companion::companion_get_state,
            commands::companion::companion_set_mode,
            commands::companion::companion_list_open_loops,
            commands::companion::companion_resolve_loop,
            commands::companion::companion_record_pet_interaction,
            commands::companion::companion_get_relationship_profile,
            commands::companion::companion_save_relationship_profile,
            commands::companion::quick_capture_save,
            commands::screen::screen_get_status,
            commands::screen::screen_enable_with_consent,
            commands::screen::screen_disable,
            commands::screen::screen_pause,
            commands::screen::screen_resume,
            commands::screen::screen_get_timeline,
            commands::screen::screen_delete_block,
            commands::screen::screen_purge_today,
            commands::screen::screen_generate_daily_draft,
            commands::screen::screen_add_blacklist_app,
            commands::customization::theme_list,
            commands::customization::theme_install_from_dir,
            commands::customization::theme_save,
            commands::customization::theme_delete,
            commands::customization::theme_read_css,
            commands::customization::theme_apply,
            commands::customization::theme_write_template,
            commands::customization::pet_list,
            commands::customization::pet_install_from_dir,
            commands::customization::pet_install_from_zip,
            commands::customization::pet_fetch_community_catalog,
            commands::customization::pet_install_community_pet,
            commands::customization::pet_install_from_url,
            commands::customization::pet_create_from_images,
            commands::customization::pet_delete,
            commands::customization::pet_apply,
            commands::customization::pet_write_template,
            commands::customization::customization_open_dir,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Ambra application");
}
