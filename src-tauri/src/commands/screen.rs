use std::sync::Arc;

use ambra_ai::AiSlotKind;
use ambra_core::dto::{
    DailyDraftReceipt, ScreenActivityBlockDto, ScreenCacheStatsDto, ScreenSenseStatusDto,
};
use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError, AppConfig, FocusSnapshot};
use ambra_vision::{generate_evening_diary_draft, ScreenSenseEngine};
use chrono::{Local, NaiveDate};
use tauri::{AppHandle, Emitter, State};

use crate::secrets::slot_secret_account;
use crate::state::{
    purge_cache_dir_if_exists, read_cache_stats_readonly, save_config_to_disk, AppState,
    SharedAiClient,
};

#[tauri::command]
pub async fn screen_get_status(
    state: State<'_, AppState>,
) -> Result<ScreenSenseStatusDto, AmbraError> {
    Ok(state.screen_get_status().await)
}

#[tauri::command]
pub async fn screen_enable_with_consent(
    state: State<'_, AppState>,
    app: AppHandle,
    consent_version: u32,
) -> Result<ScreenSenseStatusDto, AmbraError> {
    state
        .screen_enable_with_consent(consent_version, Some(&app))
        .await
}

#[tauri::command]
pub async fn screen_disable(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ScreenSenseStatusDto, AmbraError> {
    state.screen_disable(Some(&app)).await
}

#[tauri::command]
pub async fn screen_pause(
    state: State<'_, AppState>,
    app: AppHandle,
    minutes: Option<u32>,
) -> Result<ScreenSenseStatusDto, AmbraError> {
    state.pause_screen_sense(minutes, Some(&app)).await
}

#[tauri::command]
pub async fn screen_resume(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ScreenSenseStatusDto, AmbraError> {
    state.resume_screen_sense(Some(&app)).await
}

#[tauri::command]
pub async fn screen_get_timeline(
    state: State<'_, AppState>,
    date: String,
) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
    state.screen_get_timeline(date).await
}

#[tauri::command]
pub async fn screen_delete_block(
    state: State<'_, AppState>,
    id: String,
) -> Result<ScreenCacheStatsDto, AmbraError> {
    state.screen_delete_block(id).await
}

#[tauri::command]
pub async fn screen_purge_today(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ScreenCacheStatsDto, AmbraError> {
    state.screen_purge_today(Some(&app)).await
}

#[tauri::command]
pub async fn screen_generate_daily_draft(
    state: State<'_, AppState>,
    date: String,
) -> Result<DailyDraftReceipt, AmbraError> {
    state.screen_generate_daily_draft(date).await
}

#[tauri::command]
pub async fn screen_add_blacklist_app(
    state: State<'_, AppState>,
    app_name: String,
) -> Result<AppConfig, AmbraError> {
    state.screen_add_blacklist_app(app_name).await
}

fn validate_date_str(raw: &str) -> Result<String, AmbraError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AmbraError::Validation("Date cannot be empty".to_string()));
    }
    NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").map_err(|_| {
        AmbraError::Validation(format!(
            "Invalid date '{trimmed}'; expected YYYY-MM-DD format"
        ))
    })?;
    Ok(trimmed.to_string())
}

fn slot_is_usable(slot: &AiSlotConfig) -> bool {
    slot.enabled && slot.provider != AiProviderKind::Disabled && !slot.model.trim().is_empty()
}

impl AppState {
    pub async fn screen_get_status(&self) -> ScreenSenseStatusDto {
        self.build_screen_sense_status().await
    }

    pub async fn screen_enable_with_consent(
        &self,
        consent_version: u32,
        app_handle: Option<&AppHandle>,
    ) -> Result<ScreenSenseStatusDto, AmbraError> {
        let next_cfg = {
            let mut cfg = self.config.write().await;
            let mut candidate = cfg.clone();
            candidate.enable_screen_sense_with_consent(consent_version)?;
            save_config_to_disk(&self.paths.config_path, &candidate)?;
            *cfg = candidate.clone();
            candidate
        };

        {
            let mut paused_guard = self.screen_paused_until.write().await;
            *paused_guard = None;
        }

        {
            let mut vault_guard = self.active_vault.write().await;
            if let Some(ref mut runtime) = *vault_guard {
                let engine = if let Some(ref existing) = runtime.screen_engine {
                    existing.clone()
                } else {
                    let created = Arc::new(ScreenSenseEngine::with_os_sources(
                        runtime.db.clone(),
                        runtime.root_path.clone(),
                        &runtime.screen_cache_dir,
                        SharedAiClient(self.ai_client.clone()),
                        (*self.screen_reader).clone(),
                    )?);
                    runtime.screen_engine = Some(created.clone());
                    created
                };

                engine.set_paused_until(None).await;
                if let Err(err) = engine.sweep_cache(&next_cfg.screen_sense) {
                    eprintln!("[Ambra] Screen cache sweep warning on enable: {err}");
                }
                if let Some(old_task) = runtime.screen_task.take() {
                    old_task.abort();
                }
                runtime.screen_task = Some(crate::scheduler::spawn_screen_sense_loop(
                    engine,
                    runtime.db.clone(),
                    self.ai_client.clone(),
                    self.config.clone(),
                    self.active_doc_ai_excluded.clone(),
                    self.secret_store.clone(),
                    app_handle.cloned(),
                ));
            }
        }

        let status = self.build_screen_sense_status().await;
        if let Some(handle) = app_handle {
            crate::tray::refresh_tray_pause_state(handle, false);
            let _ = handle.emit("screen:status-changed", status.clone());
        }
        Ok(status)
    }

    pub async fn screen_disable(
        &self,
        app_handle: Option<&AppHandle>,
    ) -> Result<ScreenSenseStatusDto, AmbraError> {
        {
            let mut cfg = self.config.write().await;
            let mut candidate = cfg.clone();
            candidate.disable_screen_sense();
            save_config_to_disk(&self.paths.config_path, &candidate)?;
            *cfg = candidate;
        }

        {
            let mut paused_guard = self.screen_paused_until.write().await;
            *paused_guard = None;
        }
        self.screen_reader.update_snapshot(FocusSnapshot::default());

        {
            let mut vault_guard = self.active_vault.write().await;
            if let Some(ref mut runtime) = *vault_guard {
                if let Some(abort) = runtime.screen_task.take() {
                    abort.abort();
                }
                if let Some(ref engine) = runtime.screen_engine {
                    engine.set_paused_until(None).await;
                }
            }
        }

        let status = self.build_screen_sense_status().await;
        if let Some(handle) = app_handle {
            crate::tray::refresh_tray_pause_state(handle, false);
            let _ = handle.emit("screen:status-changed", status.clone());
        }
        Ok(status)
    }

    pub async fn screen_get_timeline(
        &self,
        date: String,
    ) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
        let valid_date = validate_date_str(&date)?;
        let runtime = self.require_active_vault().await?;
        runtime.db.screen().list_by_date(valid_date).await
    }

    pub async fn screen_delete_block(&self, id: String) -> Result<ScreenCacheStatsDto, AmbraError> {
        let trimmed = id.trim().to_string();
        if trimmed.is_empty() {
            return Err(AmbraError::Validation(
                "Screen block id cannot be empty".to_string(),
            ));
        }
        let runtime = self.require_active_vault().await?;
        runtime.db.screen().delete_block(trimmed).await?;

        let cfg = self.get_config().await;
        if let Some(ref engine) = runtime.screen_engine {
            engine
                .cache()
                .get_cache_stats(cfg.screen_sense.storage_mode, cfg.screen_sense.ring_max_mb)
        } else {
            Ok(read_cache_stats_readonly(
                &runtime.screen_cache_dir,
                cfg.screen_sense.storage_mode,
                cfg.screen_sense.ring_max_mb,
            ))
        }
    }

    pub async fn screen_purge_today(
        &self,
        app_handle: Option<&AppHandle>,
    ) -> Result<ScreenCacheStatsDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let cfg = self.get_config().await;
        let today = Local::now().format("%Y-%m-%d").to_string();

        let stats = if let Some(ref engine) = runtime.screen_engine {
            engine.purge_today(&today, &cfg.screen_sense).await?
        } else {
            runtime.db.screen().purge_date(today).await?;
            purge_cache_dir_if_exists(&runtime.screen_cache_dir)?;
            read_cache_stats_readonly(
                &runtime.screen_cache_dir,
                cfg.screen_sense.storage_mode,
                cfg.screen_sense.ring_max_mb,
            )
        };

        if let Some(handle) = app_handle {
            let status = self.build_screen_sense_status().await;
            let _ = handle.emit("screen:status-changed", status);
        }

        Ok(stats)
    }

    pub async fn screen_generate_daily_draft(
        &self,
        date: String,
    ) -> Result<DailyDraftReceipt, AmbraError> {
        let valid_date = validate_date_str(&date)?;
        let runtime = self.require_active_vault().await?;
        let cfg = self.get_config().await;

        let selected = if slot_is_usable(&cfg.ai_slots.background) {
            Some((
                "background",
                AiSlotKind::Background,
                cfg.ai_slots.background.clone(),
            ))
        } else if slot_is_usable(&cfg.ai_slots.chat) {
            Some(("chat", AiSlotKind::Chat, cfg.ai_slots.chat.clone()))
        } else {
            None
        };

        let api_key = selected.as_ref().and_then(|(slot_name, _, _)| {
            slot_secret_account(slot_name)
                .ok()
                .and_then(|acc| self.secret_store.get_secret(&acc).ok().flatten())
        });

        let slot_ctx = selected
            .as_ref()
            .map(|(_, kind, slot_cfg)| (slot_cfg, *kind, api_key.as_deref()));

        if let Some(ref engine) = runtime.screen_engine {
            engine
                .generate_daily_draft(&valid_date, slot_ctx, cfg.language)
                .await
        } else {
            generate_evening_diary_draft(
                &valid_date,
                &runtime.db.screen(),
                &runtime.db.vault(),
                &runtime.root_path,
                self.ai_client.as_ref(),
                slot_ctx,
                cfg.language,
            )
            .await
        }
    }

    pub async fn screen_add_blacklist_app(
        &self,
        app_name: String,
    ) -> Result<AppConfig, AmbraError> {
        let trimmed = app_name.trim();
        if trimmed.is_empty() {
            return Err(AmbraError::Validation(
                "Blacklist app name cannot be empty".to_string(),
            ));
        }

        let mut cfg = self.config.write().await;
        let mut candidate = cfg.clone();
        let already_present = candidate
            .screen_sense
            .process_blacklist
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(trimmed));
        if !already_present {
            candidate
                .screen_sense
                .process_blacklist
                .push(trimmed.to_string());
            save_config_to_disk(&self.paths.config_path, &candidate)?;
            *cfg = candidate.clone();
        }
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use ambra_ai::MockAiClient;
    use ambra_core::dto::{ScreenAnalysisMode, ScreenSenseRunState};
    use ambra_core::{AiProviderKind, AppPaths};
    use ambra_db::repos::screen_repo::NewScreenActivityBlock;
    use tempfile::tempdir;

    use super::*;
    use crate::secrets::MemoryKeyringStore;

    fn test_paths(base: &Path) -> AppPaths {
        let exe_dir = base.join("bin");
        let app_data = base.join("AppData");
        let local_app_data = base.join("LocalAppData");
        std::fs::create_dir_all(&exe_dir).unwrap();
        AppPaths::resolve(&exe_dir, &app_data, &local_app_data)
    }

    fn setup_state(base: &Path) -> (AppState, Arc<MockAiClient>) {
        let mock_ai = Arc::new(MockAiClient::with_embedding_dim(32));
        let keyring = Arc::new(MemoryKeyringStore::new());
        let state =
            AppState::load_or_init_with(test_paths(base), mock_ai.clone(), keyring).unwrap();
        (state, mock_ai)
    }

    #[tokio::test]
    async fn screen_defaults_off_without_creating_cache_and_enforces_consent() {
        let tmp = tempdir().unwrap();
        let (state, _) = setup_state(tmp.path());

        // 1. Works cleanly even before any vault is opened
        let initial_status = state.screen_get_status().await;
        assert!(!initial_status.enabled);
        assert_eq!(initial_status.state, ScreenSenseRunState::Off);
        assert_eq!(initial_status.cache_stats.bytes_used, 0);
        assert_eq!(initial_status.cache_stats.file_count, 0);

        // 2. Opening a vault with screen_sense disabled MUST NOT create screen_cache_dir
        let vault_dir = tmp.path().join("Vault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();
        let rt_before = state.require_active_vault().await.unwrap();
        assert!(!rt_before.screen_cache_dir.exists());
        assert!(rt_before.screen_engine.is_none());
        assert!(rt_before.screen_task.is_none());

        let vault_status = state.screen_get_status().await;
        assert!(!vault_status.enabled);
        assert_eq!(vault_status.state, ScreenSenseRunState::Off);
        assert!(!rt_before.screen_cache_dir.exists());

        // 3. settings_update cannot bypass consent
        let bypass_err = state
            .update_config_with_patch(serde_json::json!({
                "screenSense": { "enabled": true }
            }))
            .await
            .unwrap_err();
        assert_eq!(bypass_err, AmbraError::ScreenSenseConsentRequired);

        // 4. consent_version == 0 is rejected
        let zero_err = state.screen_enable_with_consent(0, None).await.unwrap_err();
        assert_eq!(zero_err, AmbraError::ScreenSenseConsentRequired);

        // 5. consent_version >= 1 succeeds, persists config, initializes engine & task
        let enabled_status = state.screen_enable_with_consent(1, None).await.unwrap();
        assert!(enabled_status.enabled);
        assert_eq!(enabled_status.state, ScreenSenseRunState::Active);
        assert!(rt_before.screen_cache_dir.exists());
        let cfg_after_enable = state.get_config().await;
        assert!(cfg_after_enable.screen_sense.enabled);
        assert_eq!(cfg_after_enable.screen_sense.consent_version, Some(1));

        let rt_after_enable = state.require_active_vault().await.unwrap();
        assert!(rt_after_enable.screen_engine.is_some());
        assert!(rt_after_enable.screen_task.is_some());

        // 6. Pause 30m, Pause Today (None), and Resume
        let paused_30 = state.pause_screen_sense(Some(30), None).await.unwrap();
        assert_eq!(paused_30.state, ScreenSenseRunState::Paused);
        assert!(paused_30.paused_until.is_some());

        let paused_today = state.pause_screen_sense(None, None).await.unwrap();
        assert_eq!(paused_today.state, ScreenSenseRunState::Paused);
        assert!(paused_today.paused_until.is_some());

        let resumed = state.resume_screen_sense(None).await.unwrap();
        assert_eq!(resumed.state, ScreenSenseRunState::Active);
        assert_eq!(resumed.paused_until, None);

        // 7. Disable stops poller and clears pause
        let disabled = state.screen_disable(None).await.unwrap();
        assert!(!disabled.enabled);
        assert_eq!(disabled.state, ScreenSenseRunState::Off);
        assert_eq!(disabled.paused_until, None);
        let rt_after_disable = state.require_active_vault().await.unwrap();
        assert!(rt_after_disable.screen_task.is_none());

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }

    #[tokio::test]
    async fn screen_timeline_delete_purge_blacklist_and_daily_draft_work_end_to_end() {
        let tmp = tempdir().unwrap();
        let (state, mock_ai) = setup_state(tmp.path());
        let vault_dir = tmp.path().join("TimelineVault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        // Add blacklist app (trims + deduplicates case-insensitively)
        let cfg1 = state
            .screen_add_blacklist_app("  MySecretWallet.exe  ".to_string())
            .await
            .unwrap();
        assert!(cfg1
            .screen_sense
            .process_blacklist
            .iter()
            .any(|p| p == "MySecretWallet.exe"));
        let len_after_first = cfg1.screen_sense.process_blacklist.len();

        let cfg2 = state
            .screen_add_blacklist_app("mysecretwallet.exe".to_string())
            .await
            .unwrap();
        assert_eq!(cfg2.screen_sense.process_blacklist.len(), len_after_first);
        assert!(state
            .screen_add_blacklist_app("   ".to_string())
            .await
            .is_err());

        // Enable screen sense with consent
        state.screen_enable_with_consent(1, None).await.unwrap();
        let rt = state.require_active_vault().await.unwrap();
        let engine = rt.screen_engine.as_ref().unwrap();

        // Seed a staging file in cache + two blocks for today
        let today = Local::now().format("%Y-%m-%d").to_string();
        engine
            .cache()
            .write_staging_file("orphan_test.jpg", &[42u8; 512])
            .unwrap();

        let b1 = rt
            .db
            .screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: today.clone(),
                start_at: format!("{today}T09:00:00Z"),
                end_at: format!("{today}T09:15:00Z"),
                duration_sec: 900,
                category: "coding".to_string(),
                topic: "Screen Sense IPC".to_string(),
                summary: "Implemented screen commands".to_string(),
                matched_doc_path: None,
                focus_score: 90,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Code.exe".to_string()],
                keywords: vec!["rust".to_string()],
                analysis_mode: ScreenAnalysisMode::L0TextFallback,
            })
            .await
            .unwrap();

        let b2 = rt
            .db
            .screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: today.clone(),
                start_at: format!("{today}T10:00:00Z"),
                end_at: format!("{today}T10:15:00Z"),
                duration_sec: 900,
                category: "research".to_string(),
                topic: "Tauri Events".to_string(),
                summary: "Verified event payloads".to_string(),
                matched_doc_path: None,
                focus_score: 82,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Firefox.exe".to_string()],
                keywords: vec!["tauri".to_string()],
                analysis_mode: ScreenAnalysisMode::VlmGrid,
            })
            .await
            .unwrap();

        let timeline = state.screen_get_timeline(today.clone()).await.unwrap();
        assert_eq!(timeline.len(), 2);

        // Delete one block -> returns fresh cache stats
        let stats_after_del = state.screen_delete_block(b1.id.clone()).await.unwrap();
        assert_eq!(stats_after_del.file_count, 1);
        assert_eq!(stats_after_del.bytes_used, 512);
        let timeline_after_del = state.screen_get_timeline(today.clone()).await.unwrap();
        assert_eq!(timeline_after_del.len(), 1);
        assert_eq!(timeline_after_del[0].id, b2.id);

        // Deterministic offline daily draft (no AI slot enabled yet)
        let offline_draft = state
            .screen_generate_daily_draft(today.clone())
            .await
            .unwrap();
        assert!(offline_draft.markdown.contains("Tauri Events"));
        assert!(offline_draft
            .suggested_path
            .ends_with(&format!("{today}.md")));

        // AI-backed daily draft via background slot
        state
            .update_config_with_patch(serde_json::json!({
                "aiSlots": {
                    "background": {
                        "provider": AiProviderKind::Ollama,
                        "baseUrl": "http://127.0.0.1:11434",
                        "model": "qwen2.5:7b",
                        "enabled": true
                    }
                }
            }))
            .await
            .unwrap();
        mock_ai.enqueue_reply("# AI 晚间总结\n\n今天高效完成了 Tauri Events 调研。");
        let ai_draft = state
            .screen_generate_daily_draft(today.clone())
            .await
            .unwrap();
        assert!(ai_draft.markdown.contains("AI 晚间总结"));

        // Purge today clears remaining DB blocks and cache files
        let stats_after_purge = state.screen_purge_today(None).await.unwrap();
        assert_eq!(stats_after_purge.file_count, 0);
        assert_eq!(stats_after_purge.bytes_used, 0);
        assert!(state.screen_get_timeline(today).await.unwrap().is_empty());

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }
}
