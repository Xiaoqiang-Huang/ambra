use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ambra_companion::CompanionRuntime;
use ambra_core::config::compute_vault_id;
use ambra_core::dto::{AppHealthDto, VaultInfo};
use ambra_core::{validate_cache_isolation, AmbraError, AppConfig, AppPaths};
use ambra_vision::VisionStateService;
use tokio::sync::{mpsc, RwLock};
use tokio::task::AbortHandle;

#[derive(Debug)]
pub struct ActiveTurnHandle {
    pub session_id: String,
    pub abort_handle: Option<AbortHandle>,
    pub interjection_tx: Option<mpsc::Sender<String>>,
}

#[derive(Debug, Default)]
pub struct TurnRegistry {
    turns: Mutex<HashMap<String, ActiveTurnHandle>>,
}

impl TurnRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, turn_id: String, handle: ActiveTurnHandle) {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        guard.insert(turn_id, handle);
    }

    pub fn remove(&self, turn_id: &str) -> Option<ActiveTurnHandle> {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        guard.remove(turn_id)
    }

    pub fn interject(&self, turn_id: &str, text: String) -> Result<(), AmbraError> {
        let tx = {
            let guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
            guard
                .get(turn_id)
                .and_then(|h| h.interjection_tx.clone())
                .ok_or_else(|| {
                    AmbraError::Validation(format!(
                        "Active roundtable turn '{turn_id}' not found or does not accept interjections"
                    ))
                })?
        };
        tx.try_send(text).map_err(|e| {
            AmbraError::Validation(format!("Failed to queue interjection for '{turn_id}': {e}"))
        })
    }

    pub fn cancel(&self, turn_id: &str) -> bool {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        if let Some(handle) = guard.remove(turn_id) {
            if let Some(abort) = handle.abort_handle {
                abort.abort();
            }
            return true;
        }
        false
    }

    pub fn cancel_all(&self) -> usize {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        let count = guard.len();
        for (_, handle) in guard.drain() {
            if let Some(abort) = handle.abort_handle {
                abort.abort();
            }
        }
        count
    }

    pub fn active_count(&self) -> usize {
        let guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        guard.len()
    }
}

#[derive(Debug, Clone)]
pub struct ActiveVaultRuntime {
    pub vault_id: String,
    pub root_path: PathBuf,
    pub db_path: PathBuf,
    pub screen_cache_dir: PathBuf,
}

impl ActiveVaultRuntime {
    pub fn shutdown(&mut self) {
        // W2/W3/W6b/W7a will flush and drop DbWriteActor, notify watcher,
        // and background scheduler tasks here.
    }
}

pub struct AppState {
    pub paths: AppPaths,
    pub config: Arc<RwLock<AppConfig>>,
    pub active_vault: Arc<RwLock<Option<ActiveVaultRuntime>>>,
    pub turn_registry: Arc<TurnRegistry>,
    pub active_doc_path: Arc<RwLock<Option<String>>>,
    pub screen_reader: Arc<VisionStateService>,
    pub companion: Arc<CompanionRuntime>,
}

impl AppState {
    pub fn load_or_init(paths: AppPaths) -> Result<Self, AmbraError> {
        let config = load_config_from_disk(&paths.config_path)?;
        let screen_reader = Arc::new(VisionStateService::default());
        let companion = Arc::new(CompanionRuntime::new(screen_reader.clone()));
        Ok(Self {
            paths,
            config: Arc::new(RwLock::new(config)),
            active_vault: Arc::new(RwLock::new(None)),
            turn_registry: Arc::new(TurnRegistry::new()),
            active_doc_path: Arc::new(RwLock::new(None)),
            screen_reader,
            companion,
        })
    }

    pub async fn get_config(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    pub async fn update_config_with_patch(
        &self,
        patch: serde_json::Value,
    ) -> Result<AppConfig, AmbraError> {
        let mut cfg = self.config.write().await;
        let mut next = cfg.clone();
        next.apply_settings_patch(patch)?;
        save_config_to_disk(&self.paths.config_path, &next)?;
        *cfg = next.clone();
        Ok(next)
    }

    pub async fn open_vault_runtime(&self, vault_root: &Path) -> Result<VaultInfo, AmbraError> {
        if !vault_root.exists() || !vault_root.is_dir() {
            return Err(AmbraError::VaultIo(format!(
                "Vault directory does not exist: '{}'",
                vault_root.display()
            )));
        }

        let canonical_root = std::fs::canonicalize(vault_root).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to canonicalize vault root '{}': {e}",
                vault_root.display()
            ))
        })?;
        let vault_id = compute_vault_id(&canonical_root);
        let db_path = self.paths.vault_db_path(&vault_id);
        let screen_cache_dir = self.paths.screen_cache_dir(&vault_id);

        validate_cache_isolation(&canonical_root, &screen_cache_dir)?;

        // Atomically tear down previous vault runtime and cancel any active turns.
        self.turn_registry.cancel_all();
        {
            let mut active_doc = self.active_doc_path.write().await;
            *active_doc = None;
        }
        {
            let mut runtime_guard = self.active_vault.write().await;
            if let Some(mut prev) = runtime_guard.take() {
                prev.shutdown();
            }
            *runtime_guard = Some(ActiveVaultRuntime {
                vault_id: vault_id.clone(),
                root_path: canonical_root.clone(),
                db_path,
                screen_cache_dir,
            });
        }

        let name = canonical_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "AmbraVault".to_string());

        Ok(VaultInfo {
            vault_id,
            root_path: canonical_root.to_string_lossy().into_owned(),
            name,
            doc_count: 0,
        })
    }

    pub async fn health(&self) -> AppHealthDto {
        let guard = self.active_vault.read().await;
        AppHealthDto {
            version: env!("CARGO_PKG_VERSION").to_string(),
            is_portable: self.paths.is_portable,
            has_active_vault: guard.is_some(),
            active_vault_id: guard.as_ref().map(|v| v.vault_id.clone()),
        }
    }
}

fn load_config_from_disk(path: &Path) -> Result<AppConfig, AmbraError> {
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| {
        AmbraError::VaultIo(format!("Failed to read config '{}': {e}", path.display()))
    })?;
    let cfg: AppConfig = serde_json::from_str(&raw).map_err(|e| {
        AmbraError::Validation(format!("Failed to parse config '{}': {e}", path.display()))
    })?;
    Ok(cfg)
}

fn save_config_to_disk(path: &Path, config: &AppConfig) -> Result<(), AmbraError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create config dir '{}': {e}",
                parent.display()
            ))
        })?;
    }
    let serialized = serde_json::to_string_pretty(config)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize config: {e}")))?;
    let tmp_path = path.with_extension("json.ambra.tmp");
    std::fs::write(&tmp_path, serialized).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to write temp config '{}': {e}",
            tmp_path.display()
        ))
    })?;
    std::fs::rename(&tmp_path, path).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to replace config '{}': {e}",
            path.display()
        ))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn test_paths(base: &Path) -> AppPaths {
        let exe_dir = base.join("bin");
        let app_data = base.join("AppData");
        let local_app_data = base.join("LocalAppData");
        std::fs::create_dir_all(&exe_dir).unwrap();
        AppPaths::resolve(&exe_dir, &app_data, &local_app_data)
    }

    #[tokio::test]
    async fn boots_cleanly_without_vault_and_switches_vault_atomically() {
        let tmp = tempdir().unwrap();
        let state = AppState::load_or_init(test_paths(tmp.path())).unwrap();
        let health = state.health().await;
        assert!(!health.has_active_vault);
        assert_eq!(health.active_vault_id, None);

        let vault1 = tmp.path().join("Vault1");
        let vault2 = tmp.path().join("Vault2");
        std::fs::create_dir_all(&vault1).unwrap();
        std::fs::create_dir_all(&vault2).unwrap();

        state.turn_registry.register(
            "turn_1".to_string(),
            ActiveTurnHandle {
                session_id: "s1".to_string(),
                abort_handle: None,
                interjection_tx: None,
            },
        );
        assert_eq!(state.turn_registry.active_count(), 1);

        let info1 = state.open_vault_runtime(&vault1).await.unwrap();
        assert_eq!(info1.name, "Vault1");
        assert_eq!(state.turn_registry.active_count(), 0);
        assert!(state.health().await.has_active_vault);

        let info2 = state.open_vault_runtime(&vault2).await.unwrap();
        assert_ne!(info1.vault_id, info2.vault_id);
        assert_eq!(state.health().await.active_vault_id, Some(info2.vault_id));
    }

    #[tokio::test]
    async fn settings_update_enforces_consent_guard_and_persists() {
        let tmp = tempdir().unwrap();
        let state = AppState::load_or_init(test_paths(tmp.path())).unwrap();

        let err = state
            .update_config_with_patch(serde_json::json!({
                "screenSense": { "enabled": true }
            }))
            .await
            .unwrap_err();
        assert_eq!(err, AmbraError::ScreenSenseConsentRequired);

        let updated = state
            .update_config_with_patch(serde_json::json!({
                "theme": "dark",
                "onboardingCompleted": true
            }))
            .await
            .unwrap();
        assert_eq!(updated.theme, ambra_core::ThemeMode::Dark);
        assert!(updated.onboarding_completed);
        assert!(state.paths.config_path.exists());
    }
}
