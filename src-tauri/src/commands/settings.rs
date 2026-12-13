use ambra_core::dto::{
    AiTestConnectionReceipt, BridgeConnectionInfo, BridgeTokenReceipt, OllamaDetectReceipt,
};
use ambra_core::{AiSlotConfig, AmbraError, AppConfig, MaskTextResult, RedactionAuditEntry};
use tauri::State;

use crate::secrets::slot_secret_account;
use crate::state::AppState;

const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";

fn select_slot_config(config: &AppConfig, slot: &str) -> Result<AiSlotConfig, AmbraError> {
    match slot.trim() {
        "chat" => Ok(config.ai_slots.chat.clone()),
        "background" => Ok(config.ai_slots.background.clone()),
        "vision" => Ok(config.ai_slots.vision.clone()),
        "embedding" => Ok(config.ai_slots.embedding.clone()),
        other => Err(AmbraError::Validation(format!(
            "Unknown AI slot '{other}'; expected one of: chat, background, vision, embedding"
        ))),
    }
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Result<AppConfig, AmbraError> {
    Ok(state.get_config().await)
}

#[tauri::command]
pub async fn settings_update(
    state: State<'_, AppState>,
    patch: serde_json::Value,
) -> Result<AppConfig, AmbraError> {
    state.update_config_with_patch(patch).await
}

#[tauri::command]
pub async fn ai_set_secret(
    state: State<'_, AppState>,
    slot: String,
    api_key: String,
) -> Result<(), AmbraError> {
    state.set_slot_secret(&slot, &api_key)
}

#[tauri::command]
pub async fn ai_has_secret(state: State<'_, AppState>, slot: String) -> Result<bool, AmbraError> {
    state.has_slot_secret(&slot)
}

#[tauri::command]
pub async fn ai_test_connection(
    state: State<'_, AppState>,
    slot: String,
) -> Result<AiTestConnectionReceipt, AmbraError> {
    state.test_ai_slot_connection(&slot).await
}

#[tauri::command]
pub async fn ai_detect_local_ollama(
    state: State<'_, AppState>,
    base_url: Option<String>,
) -> Result<OllamaDetectReceipt, AmbraError> {
    Ok(state.detect_local_ollama(base_url).await)
}

#[tauri::command]
pub async fn bridge_get_connection_info(
    state: State<'_, AppState>,
) -> Result<BridgeConnectionInfo, AmbraError> {
    state.bridge_connection_info().await
}

#[tauri::command]
pub async fn bridge_regenerate_token(
    state: State<'_, AppState>,
) -> Result<BridgeTokenReceipt, AmbraError> {
    state.bridge_regenerate_token().await
}

#[tauri::command]
pub async fn privacy_test_redaction(
    state: State<'_, AppState>,
    text: String,
) -> Result<MaskTextResult, AmbraError> {
    let cfg = state.get_config().await;
    Ok(state.privacy_shield.mask_text(&text, &cfg.privacy))
}

#[tauri::command]
pub async fn privacy_get_audit_log(
    state: State<'_, AppState>,
) -> Result<Vec<RedactionAuditEntry>, AmbraError> {
    Ok(state.privacy_shield.list_audit())
}

#[tauri::command]
pub async fn privacy_clear_audit_log(state: State<'_, AppState>) -> Result<(), AmbraError> {
    state.privacy_shield.clear_audit();
    Ok(())
}

impl AppState {
    pub fn set_slot_secret(&self, slot: &str, api_key: &str) -> Result<(), AmbraError> {
        let account = slot_secret_account(slot)?;
        self.secret_store.set_secret(&account, api_key)
    }

    pub fn has_slot_secret(&self, slot: &str) -> Result<bool, AmbraError> {
        let account = slot_secret_account(slot)?;
        Ok(self.secret_store.has_secret(&account))
    }

    pub async fn test_ai_slot_connection(
        &self,
        slot: &str,
    ) -> Result<AiTestConnectionReceipt, AmbraError> {
        let account = slot_secret_account(slot)?;
        let config = self.get_config().await;
        let slot_cfg = select_slot_config(&config, slot)?;
        let api_key = self.secret_store.get_secret(&account)?;
        let result = self
            .ai_client
            .test_connection(&slot_cfg, api_key.as_deref())
            .await;
        Ok(result.into())
    }

    pub async fn detect_local_ollama(&self, base_url: Option<String>) -> OllamaDetectReceipt {
        let target = base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_OLLAMA_URL);

        match self.ai_client.detect_local_ollama(target).await {
            Ok(models) => OllamaDetectReceipt {
                running: true,
                models: models.into_iter().map(Into::into).collect(),
            },
            Err(_) => OllamaDetectReceipt {
                running: false,
                models: Vec::new(),
            },
        }
    }
}
