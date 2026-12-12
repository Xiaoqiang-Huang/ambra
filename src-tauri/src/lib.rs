pub mod state;

use std::path::PathBuf;

use ambra_core::dto::AppHealthDto;
use ambra_core::{AmbraError, AppConfig, AppPaths};
use tauri::{Manager, State};

use crate::state::AppState;

#[tauri::command]
async fn app_health(state: State<'_, AppState>) -> Result<AppHealthDto, AmbraError> {
    Ok(state.health().await)
}

#[tauri::command]
async fn settings_get(state: State<'_, AppState>) -> Result<AppConfig, AmbraError> {
    Ok(state.get_config().await)
}

#[tauri::command]
async fn settings_update(
    state: State<'_, AppState>,
    patch: serde_json::Value,
) -> Result<AppConfig, AmbraError> {
    state.update_config_with_patch(patch).await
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
            app.manage(app_state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_health,
            settings_get,
            settings_update
        ])
        .run(tauri::generate_context!())
        .expect("error while running Ambra application");
}
