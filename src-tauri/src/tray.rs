use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::state::AppState;

pub const TRAY_ID: &str = "ambra-tray";
pub const MENU_OPEN_ID: &str = "open";
pub const MENU_QUICK_CAPTURE_ID: &str = "quick_capture";
pub const MENU_DESKTOP_PET_ID: &str = "desktop_pet";
pub const MENU_PAUSE_30M_ID: &str = "pause_30m";
pub const MENU_RESUME_SCREEN_ID: &str = "resume_screen";
pub const MENU_QUIT_ID: &str = "quit";

pub fn build_tray_menu<R: Runtime>(app: &AppHandle<R>, is_paused: bool) -> tauri::Result<Menu<R>> {
    let open = MenuItem::with_id(app, MENU_OPEN_ID, "打开 Ambra", true, None::<&str>)?;
    let quick_capture =
        MenuItem::with_id(app, MENU_QUICK_CAPTURE_ID, "闪念胶囊", true, None::<&str>)?;
    let desktop_pet = MenuItem::with_id(
        app,
        MENU_DESKTOP_PET_ID,
        "召唤/收起桌面琥珀酱",
        true,
        None::<&str>,
    )?;
    let screen_toggle = if is_paused {
        MenuItem::with_id(
            app,
            MENU_RESUME_SCREEN_ID,
            "恢复屏幕感知",
            true,
            None::<&str>,
        )?
    } else {
        MenuItem::with_id(
            app,
            MENU_PAUSE_30M_ID,
            "暂停屏幕感知 30 分钟",
            true,
            None::<&str>,
        )?
    };
    let quit = MenuItem::with_id(app, MENU_QUIT_ID, "退出 Ambra", true, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;

    Menu::with_items(
        app,
        &[
            &open,
            &quick_capture,
            &desktop_pet,
            &sep1,
            &screen_toggle,
            &sep2,
            &quit,
        ],
    )
}

pub fn refresh_tray_pause_state<R: Runtime>(app: &AppHandle<R>, is_paused: bool) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(next_menu) = build_tray_menu(app, is_paused) {
            let _ = tray.set_menu(Some(next_menu));
        }
    }
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn toggle_quick_capture_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("quick-capture") {
        let is_visible = window.is_visible().unwrap_or(false);
        let is_focused = window.is_focused().unwrap_or(false);
        if is_visible && is_focused {
            let _ = window.hide();
        } else {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            let _ = app.emit("quick-capture:open", serde_json::json!({}));
        }
    }
}

pub fn show_quick_capture_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("quick-capture") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        let _ = app.emit("quick-capture:open", serde_json::json!({}));
    }
}

pub fn set_desktop_pet_window_open<R: Runtime>(app: &AppHandle<R>, open: bool) -> bool {
    if let Some(window) = app.get_webview_window("desktop-pet") {
        if open {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_always_on_top(true);
            return true;
        } else {
            let _ = window.hide();
            return false;
        }
    }
    false
}

pub fn toggle_desktop_pet_window<R: Runtime>(app: &AppHandle<R>) -> bool {
    if let Some(window) = app.get_webview_window("desktop-pet") {
        let visible = window.is_visible().unwrap_or(false);
        return set_desktop_pet_window_open(app, !visible);
    }
    false
}

pub fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let menu = build_tray_menu(app.handle(), false)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("Ambra（琥珀）")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN_ID => {
                show_main_window(app);
            }
            MENU_QUICK_CAPTURE_ID => {
                toggle_quick_capture_window(app);
            }
            MENU_DESKTOP_PET_ID => {
                let _ = toggle_desktop_pet_window(app);
            }
            MENU_PAUSE_30M_ID => {
                let state = app.state::<AppState>();
                let _ = tauri::async_runtime::block_on(async {
                    state.pause_screen_sense(Some(30), Some(app)).await
                });
                refresh_tray_pause_state(app, true);
            }
            MENU_RESUME_SCREEN_ID => {
                let state = app.state::<AppState>();
                let _ = tauri::async_runtime::block_on(async {
                    state.resume_screen_sense(Some(app)).await
                });
                refresh_tray_pause_state(app, false);
            }
            MENU_QUIT_ID => {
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
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

pub fn register_global_capture_shortcut_handle<R: Runtime>(
    app: &AppHandle<R>,
    shortcut_str: &str,
) -> Result<(), String> {
    let trimmed = shortcut_str.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    app.global_shortcut()
        .on_shortcut(trimmed, move |app_handle, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                show_quick_capture_window(app_handle);
            }
        })
        .map_err(|err| err.to_string())
}

pub fn register_global_capture_shortcut(app: &tauri::App, shortcut_str: &str) {
    let trimmed = shortcut_str.trim();
    if trimmed.is_empty() {
        return;
    }

    if let Err(err) = register_global_capture_shortcut_handle(app.handle(), trimmed) {
        eprintln!(
            "[Ambra] Warning: failed to register global shortcut '{trimmed}' (possible OS hotkey conflict): {err}"
        );
    }
}

pub fn rebind_global_capture_shortcut<R: Runtime>(
    app: &AppHandle<R>,
    old_shortcut: &str,
    new_shortcut: &str,
) -> Result<(), String> {
    let old_trimmed = old_shortcut.trim();
    let new_trimmed = new_shortcut.trim();
    if old_trimmed == new_trimmed {
        return Ok(());
    }

    if !old_trimmed.is_empty() {
        let _ = app.global_shortcut().unregister(old_trimmed);
    }

    if new_trimmed.is_empty() {
        return Ok(());
    }

    if let Err(err) = register_global_capture_shortcut_handle(app, new_trimmed) {
        if !old_trimmed.is_empty() {
            let _ = register_global_capture_shortcut_handle(app, old_trimmed);
        }
        return Err(format!(
            "Failed to register global shortcut '{new_trimmed}': {err}"
        ));
    }

    Ok(())
}

pub fn handle_window_event(window: &tauri::Window, event: &WindowEvent) {
    match (window.label(), event) {
        ("main", WindowEvent::CloseRequested { api, .. }) => {
            let minimize_to_tray = window
                .app_handle()
                .try_state::<AppState>()
                .map(|state| {
                    state
                        .config
                        .try_read()
                        .map(|cfg| cfg.minimize_to_tray_on_close)
                        .unwrap_or(true)
                })
                .unwrap_or(true);

            if minimize_to_tray {
                api.prevent_close();
                let _ = window.hide();
            }
        }
        ("quick-capture", WindowEvent::CloseRequested { api, .. })
        | ("desktop-pet", WindowEvent::CloseRequested { api, .. }) => {
            api.prevent_close();
            let _ = window.hide();
        }
        _ => {}
    }
}
