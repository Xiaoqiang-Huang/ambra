//! Thin Tauri commands for user-installable theme packs and desktop-pet character packs.
//! All validation and filesystem logic lives in `ambra_core::customization`.

use std::path::{Path, PathBuf};

use ambra_core::customization::{self, PetCreateRequest, PetPackDto, ThemeManifest, ThemePackDto};
use ambra_core::{AmbraError, AppConfig, ThemeMode};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::AppState;

pub const THEME_CHANGED_EVENT: &str = "theme:changed";
pub const PET_CHARACTER_CHANGED_EVENT: &str = "pet:character-changed";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeChangedPayload {
    pub theme: ThemeMode,
    pub custom_theme_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PetCharacterChangedPayload {
    pub character_id: Option<String>,
}

/// Grants the asset protocol read access to the pack roots (covers portable installs whose
/// data folder lives next to the executable instead of `%APPDATA%`).
pub fn allow_pack_asset_scope(app: &AppHandle, state: &AppState) {
    for dir in [state.paths.themes_dir(), state.paths.pets_dir()] {
        let _ = std::fs::create_dir_all(&dir);
        if let Err(err) = app.asset_protocol_scope().allow_directory(&dir, true) {
            eprintln!("[Ambra] asset scope warning for {}: {err}", dir.display());
        }
    }
}

fn emit_theme_changed(app: &AppHandle, cfg: &AppConfig) {
    let _ = app.emit(
        THEME_CHANGED_EVENT,
        ThemeChangedPayload {
            theme: cfg.theme,
            custom_theme_id: cfg.custom_theme_id.clone(),
        },
    );
}

fn emit_pet_changed(app: &AppHandle, cfg: &AppConfig) {
    let _ = app.emit(
        PET_CHARACTER_CHANGED_EVENT,
        PetCharacterChangedPayload {
            character_id: cfg.pet_character_id.clone(),
        },
    );
}

fn customization_dir(state: &AppState, kind: &str) -> Result<PathBuf, AmbraError> {
    match kind.trim() {
        "themes" => Ok(state.paths.themes_dir()),
        "pets" => Ok(state.paths.pets_dir()),
        "templates" => Ok(state.paths.customization_templates_dir()),
        other => Err(AmbraError::Validation(format!(
            "Unknown customization folder '{other}'; expected themes, pets or templates"
        ))),
    }
}

fn reveal_in_file_manager(dir: &Path) -> Result<(), AmbraError> {
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program)
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| AmbraError::PackIo(format!("Cannot open folder '{}': {e}", dir.display())))
}

impl AppState {
    /// Switches the theme mode (optionally to an installed custom theme) and persists it.
    pub async fn apply_theme(
        &self,
        theme: ThemeMode,
        custom_theme_id: Option<String>,
    ) -> Result<AppConfig, AmbraError> {
        let custom_theme_id = match theme {
            ThemeMode::Custom => {
                let id = custom_theme_id.ok_or_else(|| {
                    AmbraError::Validation("customThemeId is required for custom themes".into())
                })?;
                let installed = customization::list_themes(&self.paths.themes_dir())?;
                if !installed.iter().any(|t| t.manifest.id == id) {
                    return Err(AmbraError::Validation(format!(
                        "Theme '{id}' is not installed"
                    )));
                }
                Some(id)
            }
            _ => None,
        };
        self.update_config_with_patch(serde_json::json!({
            "theme": theme,
            "customThemeId": custom_theme_id,
        }))
        .await
    }

    /// Selects an installed pet character (`None` = built-in) and persists it.
    pub async fn apply_pet_character(
        &self,
        character_id: Option<String>,
    ) -> Result<AppConfig, AmbraError> {
        if let Some(id) = &character_id {
            let installed = customization::list_pets(&self.paths.pets_dir())?;
            if !installed.iter().any(|p| &p.manifest.id == id) {
                return Err(AmbraError::Validation(format!(
                    "Character '{id}' is not installed"
                )));
            }
        }
        self.update_config_with_patch(serde_json::json!({ "petCharacterId": character_id }))
            .await
    }

    /// Deletes a theme; falls back to the light theme if it was active.
    pub async fn remove_theme(&self, id: &str) -> Result<AppConfig, AmbraError> {
        customization::delete_theme(&self.paths.themes_dir(), id)?;
        let cfg = self.get_config().await;
        if cfg.custom_theme_id.as_deref() == Some(id) {
            return self.apply_theme(ThemeMode::Light, None).await;
        }
        Ok(cfg)
    }

    /// Deletes a character; falls back to the built-in character if it was active.
    pub async fn remove_pet(&self, id: &str) -> Result<AppConfig, AmbraError> {
        customization::delete_pet(&self.paths.pets_dir(), id)?;
        let cfg = self.get_config().await;
        if cfg.pet_character_id.as_deref() == Some(id) {
            return self.apply_pet_character(None).await;
        }
        Ok(cfg)
    }
}

#[tauri::command]
pub async fn theme_list(state: State<'_, AppState>) -> Result<Vec<ThemePackDto>, AmbraError> {
    customization::list_themes(&state.paths.themes_dir())
}

#[tauri::command]
pub async fn theme_install_from_dir(
    state: State<'_, AppState>,
    src_path: String,
) -> Result<ThemePackDto, AmbraError> {
    customization::install_theme_from_dir(&state.paths.themes_dir(), Path::new(&src_path))
}

#[tauri::command]
pub async fn theme_save(
    state: State<'_, AppState>,
    manifest: ThemeManifest,
    css: Option<String>,
    background_src_path: Option<String>,
) -> Result<ThemePackDto, AmbraError> {
    customization::save_theme(
        &state.paths.themes_dir(),
        manifest,
        css.as_deref(),
        background_src_path.as_deref().map(Path::new),
    )
}

#[tauri::command]
pub async fn theme_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<AppConfig, AmbraError> {
    let cfg = state.remove_theme(&id).await?;
    emit_theme_changed(&app, &cfg);
    Ok(cfg)
}

#[tauri::command]
pub async fn theme_read_css(state: State<'_, AppState>, id: String) -> Result<String, AmbraError> {
    customization::read_theme_css(&state.paths.themes_dir(), &id)
}

#[tauri::command]
pub async fn theme_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    theme: ThemeMode,
    custom_theme_id: Option<String>,
) -> Result<AppConfig, AmbraError> {
    let cfg = state.apply_theme(theme, custom_theme_id).await?;
    emit_theme_changed(&app, &cfg);
    Ok(cfg)
}

#[tauri::command]
pub async fn theme_write_template(state: State<'_, AppState>) -> Result<String, AmbraError> {
    let dir = customization::write_theme_template(&state.paths.customization_templates_dir())?;
    Ok(dir.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn pet_list(state: State<'_, AppState>) -> Result<Vec<PetPackDto>, AmbraError> {
    customization::list_pets(&state.paths.pets_dir())
}

#[tauri::command]
pub async fn pet_install_from_dir(
    state: State<'_, AppState>,
    src_path: String,
) -> Result<PetPackDto, AmbraError> {
    customization::install_pet_from_dir(&state.paths.pets_dir(), Path::new(&src_path))
}

#[tauri::command]
pub async fn pet_create_from_images(
    state: State<'_, AppState>,
    request: PetCreateRequest,
) -> Result<PetPackDto, AmbraError> {
    customization::create_pet_from_images(&state.paths.pets_dir(), &request)
}

#[tauri::command]
pub async fn pet_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<AppConfig, AmbraError> {
    let cfg = state.remove_pet(&id).await?;
    emit_pet_changed(&app, &cfg);
    Ok(cfg)
}

#[tauri::command]
pub async fn pet_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    character_id: Option<String>,
) -> Result<AppConfig, AmbraError> {
    let cfg = state.apply_pet_character(character_id).await?;
    emit_pet_changed(&app, &cfg);
    Ok(cfg)
}

#[tauri::command]
pub async fn pet_write_template(state: State<'_, AppState>) -> Result<String, AmbraError> {
    let dir = customization::write_pet_template(&state.paths.customization_templates_dir())?;
    Ok(dir.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn customization_open_dir(
    state: State<'_, AppState>,
    kind: String,
) -> Result<String, AmbraError> {
    let dir = customization_dir(&state, &kind)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| AmbraError::PackIo(format!("Cannot create '{}': {e}", dir.display())))?;
    reveal_in_file_manager(&dir)?;
    Ok(dir.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use ambra_ai::MockAiClient;
    use ambra_core::AppPaths;

    use crate::secrets::MemoryKeyringStore;

    fn test_state(base: &Path) -> AppState {
        let exe_dir = base.join("bin");
        std::fs::create_dir_all(&exe_dir).unwrap();
        let paths = AppPaths::resolve(&exe_dir, &base.join("AppData"), &base.join("Local"));
        let ai = Arc::new(MockAiClient::with_embedding_dim(8));
        let keyring = Arc::new(MemoryKeyringStore::new());
        AppState::load_or_init_with(paths, ai, keyring).unwrap()
    }

    #[tokio::test]
    async fn apply_and_remove_custom_theme_and_pet() {
        let tmp = tempfile::tempdir().unwrap();
        let state = test_state(tmp.path());

        assert!(state.apply_theme(ThemeMode::Custom, None).await.is_err());
        assert!(state
            .apply_theme(ThemeMode::Custom, Some("deep-sea-crystal".into()))
            .await
            .is_err());

        let tpl = customization::write_theme_template(&state.paths.customization_templates_dir())
            .unwrap();
        let theme = customization::install_theme_from_dir(&state.paths.themes_dir(), &tpl).unwrap();
        let cfg = state
            .apply_theme(ThemeMode::Custom, Some(theme.manifest.id.clone()))
            .await
            .unwrap();
        assert_eq!(cfg.theme, ThemeMode::Custom);
        let cfg = state.remove_theme(&theme.manifest.id).await.unwrap();
        assert_eq!(cfg.theme, ThemeMode::Light);
        assert_eq!(cfg.custom_theme_id, None);

        assert!(state
            .apply_pet_character(Some("ghost".into()))
            .await
            .is_err());
        let img = tmp.path().join("idle.png");
        std::fs::write(&img, [1u8; 4]).unwrap();
        let mut req = PetCreateRequest {
            name: "Buddy".into(),
            ..Default::default()
        };
        req.states
            .insert("idle".into(), img.to_string_lossy().to_string());
        let pet = customization::create_pet_from_images(&state.paths.pets_dir(), &req).unwrap();
        let cfg = state
            .apply_pet_character(Some(pet.manifest.id.clone()))
            .await
            .unwrap();
        assert_eq!(cfg.pet_character_id.as_deref(), Some("buddy"));
        let cfg = state.remove_pet("buddy").await.unwrap();
        assert_eq!(cfg.pet_character_id, None);

        assert!(customization_dir(&state, "themes")
            .unwrap()
            .ends_with("themes"));
        assert!(customization_dir(&state, "nope").is_err());
    }
}
