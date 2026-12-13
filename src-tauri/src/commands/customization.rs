//! Thin Tauri commands for user-installable theme packs and desktop-pet character packs.
//! All validation and filesystem logic lives in `ambra_core::customization`.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ambra_core::customization::{
    self, PetCreateRequest, PetPackDto, RemoteSpriteSheetInstall, ThemeManifest, ThemePackDto,
    PET_MAX_BYTES,
};
use ambra_core::{AmbraError, AppConfig, ThemeMode};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::AppState;

const COMMUNITY_CATALOG_URLS: &[&str] = &[
    "https://cdn.jsdelivr.net/gh/legeling/awesome-codex-pet@main/pets.json",
    "https://raw.githubusercontent.com/legeling/awesome-codex-pet/main/pets.json",
];
const COMMUNITY_CDN_PREFIX: &str = "https://cdn.jsdelivr.net/gh/legeling/awesome-codex-pet@main";
const COMMUNITY_RAW_PREFIX: &str =
    "https://raw.githubusercontent.com/legeling/awesome-codex-pet/main";
const MAX_CATALOG_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommunityPetItemDto {
    pub slug: String,
    pub name: String,
    pub zh_name: Option<String>,
    pub author: String,
    pub category: String,
    pub license: String,
    pub description: String,
    pub preview_url: String,
    pub fallback_preview_url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityPetInstallRequest {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
}

#[derive(Debug, Deserialize)]
struct RawCatalogEntry {
    slug: String,
    name: String,
    #[serde(default)]
    localized_names: Option<RawLocalizedNames>,
    #[serde(default)]
    author: String,
    #[serde(default)]
    primary_category: String,
    #[serde(default)]
    license: String,
    #[serde(default)]
    description: String,
}

#[derive(Debug, Deserialize)]
struct RawLocalizedNames {
    zh: Option<String>,
}

fn is_valid_community_slug(slug: &str) -> bool {
    let bytes = slug.as_bytes();
    if !(2..=96).contains(&bytes.len()) {
        return false;
    }
    let first_ok = bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit();
    first_ok
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

fn sanitize_pack_id_from_slug(slug: &str) -> Option<String> {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in slug.trim().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
            prev_dash = false;
        } else if ch == '-' && !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    let truncated: String = trimmed.chars().take(48).collect();
    let final_id = truncated.trim_matches('-').to_string();
    if customization::is_valid_pack_id(&final_id) {
        Some(final_id)
    } else {
        None
    }
}

fn parse_community_catalog_json(raw: &str) -> Result<Vec<CommunityPetItemDto>, AmbraError> {
    let raw = raw.trim_start_matches('\u{feff}');
    let entries: Vec<RawCatalogEntry> = serde_json::from_str(raw)
        .map_err(|e| AmbraError::Validation(format!("Invalid community pet catalog JSON: {e}")))?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let slug = entry.slug.trim();
        if !is_valid_community_slug(slug) {
            continue;
        }
        let zh_name = entry
            .localized_names
            .and_then(|l| l.zh)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(CommunityPetItemDto {
            slug: slug.to_string(),
            name: entry.name.trim().to_string(),
            zh_name,
            author: entry.author.trim().to_string(),
            category: entry.primary_category.trim().to_string(),
            license: entry.license.trim().to_string(),
            description: entry.description.trim().to_string(),
            preview_url: format!("{COMMUNITY_CDN_PREFIX}/pets/{slug}/spritesheet.webp"),
            fallback_preview_url: format!("{COMMUNITY_RAW_PREFIX}/pets/{slug}/spritesheet.webp"),
        });
    }
    Ok(out)
}

fn is_valid_github_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg.len() <= 100
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        && seg != "."
        && seg != ".."
}

fn is_disallowed_remote_host(host: &str) -> bool {
    let lower = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
    {
        return true;
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

/// Resolves a user-provided GitHub shorthand (`owner/repo`), GitHub repo URL, or direct HTTPS
/// `.zip` URL into safe HTTPS download candidates.
fn resolve_remote_zip_candidates(raw_input: &str) -> Result<Vec<String>, AmbraError> {
    let trimmed = raw_input.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.len() > 512 {
        return Err(AmbraError::Validation(
            "请输入有效的 GitHub 仓库（如 owner/repo）或 HTTPS .zip 链接".into(),
        ));
    }

    // 1. GitHub shorthand `owner/repo`
    if !trimmed.contains("://") {
        let parts: Vec<&str> = trimmed.split('/').collect();
        if parts.len() == 2
            && is_valid_github_segment(parts[0])
            && is_valid_github_segment(parts[1])
        {
            let owner = parts[0];
            let repo = parts[1].strip_suffix(".git").unwrap_or(parts[1]);
            return Ok(vec![
                format!("https://codeload.github.com/{owner}/{repo}/zip/refs/heads/main"),
                format!("https://codeload.github.com/{owner}/{repo}/zip/refs/heads/master"),
            ]);
        }
        return Err(AmbraError::Validation(
            "仅支持 GitHub 仓库（owner/repo 或 https://github.com/owner/repo）或 HTTPS .zip 链接"
                .into(),
        ));
    }

    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| AmbraError::Validation("无效的下载链接格式".into()))?;
    if parsed.scheme() != "https" {
        return Err(AmbraError::Validation(
            "出于安全原因，仅支持 HTTPS 下载链接".into(),
        ));
    }
    let host = parsed.host_str().unwrap_or("");
    if is_disallowed_remote_host(host) {
        return Err(AmbraError::Validation(
            "不允许从本机或内网地址下载角色包".into(),
        ));
    }

    // 2. GitHub web repo URL -> archive ZIP
    if host.eq_ignore_ascii_case("github.com") {
        let segs: Vec<&str> = parsed.path().split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() >= 2 && is_valid_github_segment(segs[0]) && is_valid_github_segment(segs[1]) {
            let owner = segs[0];
            let repo = segs[1].strip_suffix(".git").unwrap_or(segs[1]);
            if segs.len() >= 4 && segs[2] == "tree" && is_valid_github_segment(segs[3]) {
                let branch = segs[3];
                return Ok(vec![format!(
                    "https://codeload.github.com/{owner}/{repo}/zip/refs/heads/{branch}"
                )]);
            }
            if segs.len() == 2 {
                return Ok(vec![
                    format!("https://codeload.github.com/{owner}/{repo}/zip/refs/heads/main"),
                    format!("https://codeload.github.com/{owner}/{repo}/zip/refs/heads/master"),
                ]);
            }
        }
    }

    // 3. Direct HTTPS `.zip` URL (including GitHub release assets / codeload archive links)
    let path_lower = parsed.path().to_ascii_lowercase();
    if path_lower.ends_with(".zip") || host.eq_ignore_ascii_case("codeload.github.com") {
        return Ok(vec![parsed.to_string()]);
    }

    Err(AmbraError::Validation(
        "请提供 GitHub 仓库链接（https://github.com/owner/repo）或直接以 .zip 结尾的 HTTPS 链接"
            .into(),
    ))
}

fn build_pet_http_client(timeout_secs: u64) -> Result<reqwest::Client, AmbraError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Ambra-Desktop/0.1.0")
        .build()
        .map_err(|e| AmbraError::PackIo(format!("Cannot initialize HTTP client: {e}")))
}

async fn download_bytes_limited(
    client: &reqwest::Client,
    urls: &[String],
    max_bytes: u64,
) -> Result<Vec<u8>, AmbraError> {
    let mut last_err = String::from("No download URLs available");
    for url in urls {
        let resp = match client.get(url).send().await {
            Ok(r) => r,
            Err(err) => {
                last_err = format!("请求失败 ({url}): {err}");
                continue;
            }
        };
        if !resp.status().is_success() {
            last_err = format!("下载返回状态码 {} ({url})", resp.status());
            continue;
        }
        if let Some(len) = resp.content_length() {
            if len > max_bytes {
                return Err(AmbraError::Validation(format!(
                    "远程文件超出大小上限（{} MB）",
                    max_bytes / (1024 * 1024)
                )));
            }
        }
        let mut out = Vec::new();
        let mut resp = resp;
        let mut exceeded = false;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| AmbraError::PackIo(format!("读取下载流失败: {e}")))?
        {
            if (out.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
                exceeded = true;
                break;
            }
            out.extend_from_slice(&chunk);
        }
        if exceeded {
            return Err(AmbraError::Validation(format!(
                "远程文件超出大小上限（{} MB）",
                max_bytes / (1024 * 1024)
            )));
        }
        if !out.is_empty() {
            return Ok(out);
        }
        last_err = format!("远程文件为空 ({url})");
    }
    Err(AmbraError::PackIo(last_err))
}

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
pub async fn pet_install_from_zip(
    state: State<'_, AppState>,
    src_path: String,
) -> Result<PetPackDto, AmbraError> {
    customization::install_pet_from_zip(&state.paths.pets_dir(), Path::new(&src_path))
}

#[tauri::command]
pub async fn pet_fetch_community_catalog() -> Result<Vec<CommunityPetItemDto>, AmbraError> {
    let client = build_pet_http_client(20)?;
    let urls: Vec<String> = COMMUNITY_CATALOG_URLS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let bytes = download_bytes_limited(&client, &urls, MAX_CATALOG_BYTES).await?;
    let raw = String::from_utf8(bytes)
        .map_err(|e| AmbraError::Validation(format!("Invalid UTF-8 in community catalog: {e}")))?;
    parse_community_catalog_json(&raw)
}

#[tauri::command]
pub async fn pet_install_community_pet(
    state: State<'_, AppState>,
    request: CommunityPetInstallRequest,
) -> Result<PetPackDto, AmbraError> {
    let slug = request.slug.trim();
    if !is_valid_community_slug(slug) {
        return Err(AmbraError::Validation(format!(
            "Invalid community pet slug '{slug}'"
        )));
    }
    let client = build_pet_http_client(30)?;
    let urls = vec![
        format!("{COMMUNITY_CDN_PREFIX}/pets/{slug}/spritesheet.webp"),
        format!("{COMMUNITY_RAW_PREFIX}/pets/{slug}/spritesheet.webp"),
    ];
    let sheet_bytes = download_bytes_limited(&client, &urls, PET_MAX_BYTES).await?;
    let install = RemoteSpriteSheetInstall {
        preferred_id: sanitize_pack_id_from_slug(slug),
        name: request.name,
        author: request.author,
        sheet_bytes,
        sound_bytes: None,
    };
    customization::install_pet_from_spritesheet_bytes(&state.paths.pets_dir(), &install)
}

#[tauri::command]
pub async fn pet_install_from_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<PetPackDto, AmbraError> {
    let candidates = resolve_remote_zip_candidates(&url)?;
    let client = build_pet_http_client(45)?;
    let zip_bytes = download_bytes_limited(&client, &candidates, PET_MAX_BYTES).await?;
    customization::install_pet_from_zip_bytes(&state.paths.pets_dir(), &zip_bytes)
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

    #[test]
    fn resolves_github_and_zip_urls_safely_and_parses_catalog() {
        let gh_short = resolve_remote_zip_candidates("chen0416ccc-cpu/cxk-codex-pet").unwrap();
        assert_eq!(
            gh_short[0],
            "https://codeload.github.com/chen0416ccc-cpu/cxk-codex-pet/zip/refs/heads/main"
        );
        assert_eq!(
            gh_short[1],
            "https://codeload.github.com/chen0416ccc-cpu/cxk-codex-pet/zip/refs/heads/master"
        );

        let gh_tree =
            resolve_remote_zip_candidates("https://github.com/user/repo/tree/dev").unwrap();
        assert_eq!(
            gh_tree,
            vec!["https://codeload.github.com/user/repo/zip/refs/heads/dev"]
        );

        let direct =
            resolve_remote_zip_candidates("https://example.com/releases/pet-pack.zip").unwrap();
        assert_eq!(direct, vec!["https://example.com/releases/pet-pack.zip"]);

        // Reject unsafe schemes, loopback/private IPs, and non-zip pages
        assert!(resolve_remote_zip_candidates("http://example.com/pet.zip").is_err());
        assert!(resolve_remote_zip_candidates("https://127.0.0.1/pet.zip").is_err());
        assert!(resolve_remote_zip_candidates("https://localhost/pet.zip").is_err());
        assert!(resolve_remote_zip_candidates("https://192.168.1.5/pet.zip").is_err());
        assert!(resolve_remote_zip_candidates("https://example.com/not-a-zip").is_err());

        // Catalog parser keeps valid entries and drops malformed slugs
        let catalog = parse_community_catalog_json(
            r#"[
              {"slug":"firefly--lingxiaotian","name":"Firefly","localized_names":{"zh":"流萤"},"author":"legeling","primary_category":"Game Characters","license":"CC BY-NC 4.0","description":"desc"},
              {"slug":"../evil","name":"Bad","author":"x"}
            ]"#,
        )
        .unwrap();
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].zh_name.as_deref(), Some("流萤"));
        assert!(catalog[0]
            .preview_url
            .ends_with("/pets/firefly--lingxiaotian/spritesheet.webp"));
        assert_eq!(
            sanitize_pack_id_from_slug("firefly--lingxiaotian").as_deref(),
            Some("firefly-lingxiaotian")
        );
    }
}
