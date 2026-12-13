use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::privacy::{DEFAULT_PROCESS_BLACKLIST, DEFAULT_TITLE_BLACKLIST_REGEX};
use crate::AmbraError;

pub const KEYRING_SERVICE: &str = "app.ambra.desktop";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    #[serde(alias = "anime")]
    Light,
    Dark,
    System,
    /// A user-installed theme pack referenced by `AppConfig::custom_theme_id`.
    Custom,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum LanguageCode {
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en-US")]
    EnUs,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AiProviderKind {
    Openai,
    Anthropic,
    Ollama,
    #[default]
    Disabled,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum RelationMode {
    #[default]
    Twin,
    Companion,
    Intimate,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ScreenStorageMode {
    #[default]
    #[serde(rename = "burn-after-analysis")]
    BurnAfterAnalysis,
    #[serde(rename = "ring-buffer")]
    RingBuffer,
    #[serde(rename = "metadata-only")]
    MetadataOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AiSlotConfig {
    pub provider: AiProviderKind,
    pub base_url: String,
    pub model: String,
    pub enabled: bool,
}

impl Default for AiSlotConfig {
    fn default() -> Self {
        Self {
            provider: AiProviderKind::Disabled,
            base_url: String::new(),
            model: String::new(),
            enabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AiSlotsConfig {
    pub chat: AiSlotConfig,
    pub background: AiSlotConfig,
    pub vision: AiSlotConfig,
    pub embedding: AiSlotConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CompanionConfig {
    pub relation_mode: RelationMode,
    pub input_debounce_ms: u64,
    pub quiet_hours_start: String,
    pub quiet_hours_end: String,
    pub proactive_cooldown_minutes: u32,
    pub proactive_daily_limit: u32,
    pub proactive_notifications_enabled: bool,
    pub night_rumination_hour: u8,
}

impl Default for CompanionConfig {
    fn default() -> Self {
        Self {
            relation_mode: RelationMode::Twin,
            input_debounce_ms: 1500,
            quiet_hours_start: "23:30".to_string(),
            quiet_hours_end: "08:00".to_string(),
            proactive_cooldown_minutes: 240,
            proactive_daily_limit: 2,
            proactive_notifications_enabled: true,
            night_rumination_hour: 23,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ScreenSenseConfig {
    /// Safety invariant: MUST default to false and only be enabled via explicit consent.
    pub enabled: bool,
    pub consent_version: Option<u32>,
    pub storage_mode: ScreenStorageMode,
    pub ring_max_mb: u32,
    pub retention_hours: u32,
    pub poll_interval_sec: u8,
    pub afk_threshold_sec: u32,
    pub batch_interval_min: u16,
    pub daily_vlm_budget: u32,
    pub process_blacklist: Vec<String>,
    pub title_blacklist_regex: Vec<String>,
}

impl Default for ScreenSenseConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            consent_version: None,
            storage_mode: ScreenStorageMode::BurnAfterAnalysis,
            ring_max_mb: 300,
            retention_hours: 48,
            poll_interval_sec: 4,
            afk_threshold_sec: 120,
            batch_interval_min: 15,
            daily_vlm_budget: 40,
            process_blacklist: DEFAULT_PROCESS_BLACKLIST
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            title_blacklist_regex: DEFAULT_TITLE_BLACKLIST_REGEX
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BudgetConfig {
    pub daily_proactive_limit: u32,
    pub daily_rumination_limit: u32,
    pub daily_embedding_limit: u32,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        Self {
            daily_proactive_limit: 6,
            daily_rumination_limit: 4,
            daily_embedding_limit: 5000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BrowserBridgeConfig {
    pub enabled: bool,
    pub port: u16,
}

impl Default for BrowserBridgeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            port: 27183,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryConfig {
    pub self_overview_export_enabled: bool,
    pub self_overview_path: String,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            self_overview_export_enabled: false,
            self_overview_path: "Ambra/Self-Overview.md".to_string(),
        }
    }
}

/// Default-ON client-side privacy redaction for non-local cloud LLM APIs
/// (inspired by Magpie's bidirectional HMAC masking + local OCR pixel blackout).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PrivacyRedactionConfig {
    /// Master toggle for cloud LLM API redaction (ON by default).
    pub enabled: bool,
    /// Mask API keys, tokens, passwords, connection strings, and private keys.
    pub redact_secrets: bool,
    /// Mask personal PII (phones, GB11643 ID cards, Luhn bank cards, emails, Chinese names, public IPs, OS usernames).
    pub redact_personal: bool,
    /// Locally OCR & black out sensitive text inside images sent to cloud VLMs (ON by default).
    pub image_ocr_blackout: bool,
    /// Use shape-preserving stand-ins for OS username paths and public IPs (ON by default).
    pub shape_preserving: bool,
    /// Hard-block the outgoing cloud request when private keys are detected (ON by default).
    pub block_private_keys: bool,
    /// User-defined sensitive terms (real names, companies, addresses, project codenames).
    pub custom_words: Vec<String>,
    /// Values that should never be masked ("永不脱敏" allowlist).
    pub allowlist: Vec<String>,
}

impl Default for PrivacyRedactionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            redact_secrets: true,
            redact_personal: true,
            image_ocr_blackout: true,
            shape_preserving: true,
            block_private_keys: true,
            custom_words: Vec::new(),
            allowlist: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub vault_path: Option<String>,
    pub recent_vaults: Vec<String>,
    pub theme: ThemeMode,
    /// Installed custom theme pack id (used when `theme == Custom`).
    pub custom_theme_id: Option<String>,
    /// Installed desktop-pet character pack id (`None` = built-in character).
    pub pet_character_id: Option<String>,
    pub language: LanguageCode,
    pub onboarding_completed: bool,
    /// Whether the user has completed the initial deep life interview.
    pub life_interview_completed: bool,
    pub launch_on_startup: bool,
    pub minimize_to_tray_on_close: bool,
    pub global_capture_shortcut: String,
    pub ai_slots: AiSlotsConfig,
    pub companion: CompanionConfig,
    pub screen_sense: ScreenSenseConfig,
    pub budgets: BudgetConfig,
    pub browser_bridge: BrowserBridgeConfig,
    pub memory: MemoryConfig,
    pub privacy: PrivacyRedactionConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            vault_path: None,
            recent_vaults: Vec::new(),
            theme: ThemeMode::Light,
            custom_theme_id: None,
            pet_character_id: None,
            language: LanguageCode::ZhCn,
            onboarding_completed: false,
            life_interview_completed: false,
            launch_on_startup: false,
            minimize_to_tray_on_close: true,
            global_capture_shortcut: "Ctrl+Shift+Space".to_string(),
            ai_slots: AiSlotsConfig::default(),
            companion: CompanionConfig::default(),
            screen_sense: ScreenSenseConfig::default(),
            budgets: BudgetConfig::default(),
            browser_bridge: BrowserBridgeConfig::default(),
            memory: MemoryConfig::default(),
            privacy: PrivacyRedactionConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn validate(&self) -> Result<(), AmbraError> {
        if !(100..=2048).contains(&self.screen_sense.ring_max_mb) {
            return Err(AmbraError::Validation(format!(
                "screenSense.ringMaxMb must be within 100..=2048, got {}",
                self.screen_sense.ring_max_mb
            )));
        }
        if self.screen_sense.poll_interval_sec == 0 {
            return Err(AmbraError::Validation(
                "screenSense.pollIntervalSec must be >= 1".to_string(),
            ));
        }
        if self.browser_bridge.port < 1024 {
            return Err(AmbraError::Validation(format!(
                "browserBridge.port must be within 1024..=65535, got {}",
                self.browser_bridge.port
            )));
        }
        if self.companion.night_rumination_hour > 23 {
            return Err(AmbraError::Validation(format!(
                "companion.nightRuminationHour must be within 0..=23, got {}",
                self.companion.night_rumination_hour
            )));
        }
        if self.screen_sense.enabled && self.screen_sense.consent_version.unwrap_or(0) < 1 {
            return Err(AmbraError::ScreenSenseConsentRequired);
        }
        for (label, id) in [
            ("customThemeId", &self.custom_theme_id),
            ("petCharacterId", &self.pet_character_id),
        ] {
            if let Some(id) = id {
                if !crate::customization::is_valid_pack_id(id) {
                    return Err(AmbraError::Validation(format!(
                        "{label} '{id}' is not a valid pack id"
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn enable_screen_sense_with_consent(
        &mut self,
        consent_version: u32,
    ) -> Result<(), AmbraError> {
        if consent_version < 1 {
            return Err(AmbraError::ScreenSenseConsentRequired);
        }
        self.screen_sense.consent_version = Some(consent_version);
        self.screen_sense.enabled = true;
        Ok(())
    }

    pub fn disable_screen_sense(&mut self) {
        self.screen_sense.enabled = false;
    }

    pub fn apply_settings_patch(&mut self, patch: serde_json::Value) -> Result<(), AmbraError> {
        let serde_json::Value::Object(ref patch_map) = patch else {
            return Err(AmbraError::Validation(
                "Settings patch must be a JSON object".to_string(),
            ));
        };

        // Consent Guard: screenSense.enabled cannot be turned ON via settings_update.
        if let Some(serde_json::Value::Object(ss_patch)) = patch_map.get("screenSense") {
            if let Some(serde_json::Value::Bool(true)) = ss_patch.get("enabled") {
                if !self.screen_sense.enabled || self.screen_sense.consent_version.unwrap_or(0) < 1
                {
                    return Err(AmbraError::ScreenSenseConsentRequired);
                }
            }
        }

        let mut merged = serde_json::to_value(&*self).map_err(|e| {
            AmbraError::Validation(format!("Failed to serialize current config: {e}"))
        })?;
        merge_json(&mut merged, &patch);

        let candidate: AppConfig = serde_json::from_value(merged)
            .map_err(|e| AmbraError::Validation(format!("Invalid settings patch: {e}")))?;

        if candidate.screen_sense.enabled
            && (!self.screen_sense.enabled
                || candidate.screen_sense.consent_version.unwrap_or(0) < 1)
        {
            return Err(AmbraError::ScreenSenseConsentRequired);
        }

        candidate.validate()?;
        *self = candidate;
        Ok(())
    }
}

fn merge_json(base: &mut serde_json::Value, patch: &serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(base_map), serde_json::Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                match base_map.get_mut(k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        merge_json(existing, v);
                    }
                    _ => {
                        base_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (base_slot, patch_val) => {
            *base_slot = patch_val.clone();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub is_portable: bool,
    pub data_dir: PathBuf,
    pub config_path: PathBuf,
    pub vaults_dir: PathBuf,
    pub screen_cache_root: PathBuf,
}

impl AppPaths {
    pub fn resolve(exe_dir: &Path, app_data_dir: &Path, local_app_data_dir: &Path) -> Self {
        let portable_flag = exe_dir.join("portable.flag");
        let is_portable = portable_flag.is_file();

        let (data_dir, screen_cache_root) = if is_portable {
            let portable_data = exe_dir.join("data");
            let cache_root = portable_data.join("screen-cache");
            (portable_data, cache_root)
        } else {
            let data = app_data_dir.join("Ambra");
            let cache_root = local_app_data_dir.join("Ambra").join("screen-cache");
            (data, cache_root)
        };

        let config_path = data_dir.join("config.json");
        let vaults_dir = data_dir.join("vaults");

        Self {
            is_portable,
            data_dir,
            config_path,
            vaults_dir,
            screen_cache_root,
        }
    }

    pub fn vault_db_path(&self, vault_id: &str) -> PathBuf {
        self.vaults_dir.join(vault_id).join("memory.db")
    }

    pub fn screen_cache_dir(&self, vault_id: &str) -> PathBuf {
        self.screen_cache_root.join(vault_id)
    }

    /// Root folder of installed custom theme packs.
    pub fn themes_dir(&self) -> PathBuf {
        self.data_dir.join("themes")
    }

    /// Root folder of installed desktop-pet character packs.
    pub fn pets_dir(&self) -> PathBuf {
        self.data_dir.join("pets")
    }

    /// Folder where editable example packs are written.
    pub fn customization_templates_dir(&self) -> PathBuf {
        self.data_dir.join("templates")
    }
}

pub fn compute_vault_id(vault_root: &Path) -> String {
    let canonical_or_raw =
        std::fs::canonicalize(vault_root).unwrap_or_else(|_| vault_root.to_path_buf());
    let mut normalized = canonical_or_raw.to_string_lossy().replace('\\', "/");
    #[cfg(target_os = "windows")]
    {
        normalized = normalized.to_lowercase();
    }
    let digest = Sha256::digest(normalized.as_bytes());
    hex::encode(digest)[..16].to_string()
}

pub fn validate_cache_isolation(vault_root: &Path, cache_dir: &Path) -> Result<(), AmbraError> {
    let norm_vault = normalize_for_containment(vault_root)?;
    let norm_cache = normalize_for_containment(cache_dir)?;

    if norm_cache == norm_vault
        || norm_cache.starts_with(&norm_vault)
        || norm_vault.starts_with(&norm_cache)
    {
        return Err(AmbraError::PathSecurityViolation(format!(
            "Screen cache directory '{}' must not overlap with vault root '{}'",
            cache_dir.display(),
            vault_root.display()
        )));
    }

    Ok(())
}

fn normalize_for_containment(path: &Path) -> Result<PathBuf, AmbraError> {
    if path.exists() {
        return std::fs::canonicalize(path).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to canonicalize path '{}': {e}",
                path.display()
            ))
        });
    }

    let mut stack: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = path.to_path_buf();

    while !cursor.exists() {
        let Some(name) = cursor.file_name() else {
            break;
        };
        stack.push(name.to_os_string());
        if !cursor.pop() {
            break;
        }
    }

    let mut base = if cursor.exists() {
        std::fs::canonicalize(&cursor).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to canonicalize ancestor '{}': {e}",
                cursor.display()
            ))
        })?
    } else {
        cursor
    };

    for part in stack.into_iter().rev() {
        let part_path = Path::new(&part);
        for comp in part_path.components() {
            match comp {
                Component::Normal(s) => base.push(s),
                Component::CurDir => {}
                Component::ParentDir => {
                    base.pop();
                }
                Component::RootDir | Component::Prefix(_) => {}
            }
        }
    }

    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn default_config_keeps_screen_sense_disabled() {
        let cfg = AppConfig::default();
        assert!(!cfg.screen_sense.enabled);
        assert_eq!(cfg.screen_sense.consent_version, None);
        assert_eq!(
            cfg.screen_sense.storage_mode,
            ScreenStorageMode::BurnAfterAnalysis
        );
        assert_eq!(cfg.companion.relation_mode, RelationMode::Twin);
        assert_eq!(cfg.browser_bridge.port, 27183);
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn settings_patch_blocks_unconsented_screen_sense_enable() {
        let mut cfg = AppConfig::default();
        let err = cfg
            .apply_settings_patch(serde_json::json!({
                "screenSense": { "enabled": true }
            }))
            .unwrap_err();
        assert_eq!(err, AmbraError::ScreenSenseConsentRequired);
        assert!(!cfg.screen_sense.enabled);
    }

    #[test]
    fn consent_enables_screen_sense_and_allows_subsequent_patches() {
        let mut cfg = AppConfig::default();
        assert_eq!(
            cfg.enable_screen_sense_with_consent(0).unwrap_err(),
            AmbraError::ScreenSenseConsentRequired
        );
        cfg.enable_screen_sense_with_consent(1).unwrap();
        assert!(cfg.screen_sense.enabled);
        assert_eq!(cfg.screen_sense.consent_version, Some(1));

        cfg.apply_settings_patch(serde_json::json!({
            "screenSense": { "ringMaxMb": 512 }
        }))
        .unwrap();
        assert_eq!(cfg.screen_sense.ring_max_mb, 512);
        assert!(cfg.screen_sense.enabled);
    }

    #[test]
    fn legacy_anime_theme_maps_to_light_and_custom_ids_are_validated() {
        let cfg: AppConfig =
            serde_json::from_value(serde_json::json!({ "theme": "anime" })).unwrap();
        assert_eq!(cfg.theme, ThemeMode::Light);
        assert_eq!(cfg.custom_theme_id, None);
        assert_eq!(cfg.pet_character_id, None);

        let mut cfg = AppConfig::default();
        cfg.apply_settings_patch(serde_json::json!({
            "theme": "custom",
            "customThemeId": "deep-sea",
            "petCharacterId": "my-pet"
        }))
        .unwrap();
        assert_eq!(cfg.theme, ThemeMode::Custom);
        assert_eq!(cfg.custom_theme_id.as_deref(), Some("deep-sea"));
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["theme"], "custom");
        assert_eq!(json["petCharacterId"], "my-pet");

        assert!(cfg
            .apply_settings_patch(serde_json::json!({ "customThemeId": "../x" }))
            .is_err());
        let paths = AppPaths::resolve(Path::new("/x"), Path::new("/d"), Path::new("/l"));
        assert!(paths.themes_dir().ends_with("themes"));
        assert!(paths.pets_dir().ends_with("pets"));
        assert!(paths.customization_templates_dir().ends_with("templates"));
    }

    #[test]
    fn resolves_standard_and_portable_paths() {
        let tmp = tempdir().unwrap();
        let exe_dir = tmp.path().join("bin");
        let app_data = tmp.path().join("AppData");
        let local_app_data = tmp.path().join("LocalAppData");
        std::fs::create_dir_all(&exe_dir).unwrap();

        let std_paths = AppPaths::resolve(&exe_dir, &app_data, &local_app_data);
        assert!(!std_paths.is_portable);
        assert_eq!(
            std_paths.config_path,
            app_data.join("Ambra").join("config.json")
        );
        assert_eq!(
            std_paths.screen_cache_dir("abc123"),
            local_app_data
                .join("Ambra")
                .join("screen-cache")
                .join("abc123")
        );

        std::fs::write(exe_dir.join("portable.flag"), b"").unwrap();
        let port_paths = AppPaths::resolve(&exe_dir, &app_data, &local_app_data);
        assert!(port_paths.is_portable);
        assert_eq!(
            port_paths.config_path,
            exe_dir.join("data").join("config.json")
        );
        assert_eq!(
            port_paths.vault_db_path("abc123"),
            exe_dir
                .join("data")
                .join("vaults")
                .join("abc123")
                .join("memory.db")
        );
        assert_eq!(
            port_paths.screen_cache_dir("abc123"),
            exe_dir.join("data").join("screen-cache").join("abc123")
        );
    }

    #[test]
    fn rejects_cache_inside_or_wrapping_vault() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("MyVault");
        let cache_ok = tmp.path().join("LocalCache").join("screen-cache");
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::create_dir_all(&cache_ok).unwrap();

        assert!(validate_cache_isolation(&vault, &cache_ok).is_ok());
        assert!(matches!(
            validate_cache_isolation(&vault, &vault),
            Err(AmbraError::PathSecurityViolation(_))
        ));
        assert!(matches!(
            validate_cache_isolation(&vault, &vault.join("screen-cache")),
            Err(AmbraError::PathSecurityViolation(_))
        ));
        assert!(matches!(
            validate_cache_isolation(&vault, tmp.path()),
            Err(AmbraError::PathSecurityViolation(_))
        ));
    }
}
