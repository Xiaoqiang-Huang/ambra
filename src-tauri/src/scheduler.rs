use std::sync::Arc;
use std::time::Duration;

use ambra_ai::AiClient;
use ambra_companion::{
    CompanionRuntime, NightRuminationEngine, ProactivePulseEngine, PulseDecision, RuminationOutcome,
};
use ambra_core::dto::{CandidateStatus, MemoryCandidatesUpdatedPayload, ProactiveMessagePayload};
use ambra_core::{AmbraError, AppConfig};
use ambra_db::DbHandle;
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::RwLock;
use tokio::task::AbortHandle;

use crate::secrets::{slot_secret_account, SecretStore};

pub const SCHEDULER_TICK_INTERVAL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone)]
pub struct SchedulerCycleReport {
    pub pulse: PulseDecision,
    pub rumination: RuminationOutcome,
}

pub fn spawn_vault_scheduler(
    db: DbHandle,
    config_lock: Arc<RwLock<AppConfig>>,
    companion: Arc<CompanionRuntime>,
    ai_client: Arc<dyn AiClient>,
    secret_store: Arc<dyn SecretStore>,
    app_handle: Option<AppHandle>,
) -> AbortHandle {
    let join = tokio::spawn(async move {
        let mut interval = tokio::time::interval(SCHEDULER_TICK_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Consume the immediate initial tick so vault opening stays fast and non-intrusive.
        interval.tick().await;

        loop {
            interval.tick().await;
            if let Err(err) = run_scheduler_cycle(
                &db,
                &config_lock,
                &companion,
                ai_client.as_ref(),
                secret_store.as_ref(),
                app_handle.as_ref(),
            )
            .await
            {
                eprintln!("[Ambra] Scheduler cycle error: {err}");
            }
        }
    });

    join.abort_handle()
}

pub async fn run_scheduler_cycle(
    db: &DbHandle,
    config_lock: &Arc<RwLock<AppConfig>>,
    companion: &Arc<CompanionRuntime>,
    ai_client: &dyn AiClient,
    secret_store: &dyn SecretStore,
    app_handle: Option<&AppHandle>,
) -> Result<SchedulerCycleReport, AmbraError> {
    let config = config_lock.read().await.clone();
    let background_key = load_slot_key(secret_store, "background");
    let chat_key = load_slot_key(secret_store, "chat");
    let embedding_key = load_slot_key(secret_store, "embedding");

    let pulse = ProactivePulseEngine::tick(
        db,
        companion.as_ref(),
        &config,
        ai_client,
        background_key.as_deref(),
        chat_key.as_deref(),
    )
    .await?;

    if let PulseDecision::Dispatched {
        ref reason,
        ref message,
        ..
    } = pulse
    {
        if let Some(handle) = app_handle {
            let _ = handle.emit(
                "companion:proactive-message",
                ProactiveMessagePayload {
                    session_id: message.session_id.clone(),
                    message: message.clone(),
                    reason: reason.clone(),
                },
            );
            if let Ok(state_dto) = companion.load_decayed_state(&db.companion()).await {
                let _ = handle.emit("companion:state-updated", state_dto);
            }
            if config.companion.proactive_notifications_enabled {
                let body = message.bubbles.join(" ");
                if !body.trim().is_empty() {
                    let _ = handle
                        .notification()
                        .builder()
                        .title("Ambra（琥珀）")
                        .body(body)
                        .show();
                }
            }
        }
    }

    let rumination = NightRuminationEngine::run_if_due(
        db,
        &config,
        ai_client,
        background_key.as_deref(),
        chat_key.as_deref(),
        embedding_key.as_deref(),
        false,
    )
    .await?;

    if rumination.candidates_created > 0 {
        if let Some(handle) = app_handle {
            let pending_count = db
                .memory()
                .list_candidates(Some(CandidateStatus::Pending))
                .await
                .map(|v| v.len())
                .unwrap_or(rumination.candidates_created);
            let _ = handle.emit(
                "memory:candidates-updated",
                MemoryCandidatesUpdatedPayload { pending_count },
            );
        }
    }

    Ok(SchedulerCycleReport { pulse, rumination })
}

fn load_slot_key(secret_store: &dyn SecretStore, slot: &str) -> Option<String> {
    slot_secret_account(slot)
        .ok()
        .and_then(|acc| secret_store.get_secret(&acc).ok().flatten())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::FocusSnapshot;
    use ambra_db::repos::companion_repo::NewOpenLoop;
    use ambra_vision::VisionStateService;
    use chrono::Duration;

    use crate::secrets::MemoryKeyringStore;

    #[tokio::test]
    async fn scheduler_cycle_runs_pulse_and_rumination_cleanly() {
        let db = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::new();
        let secrets = MemoryKeyringStore::new();
        let companion = Arc::new(CompanionRuntime::new(Arc::new(
            VisionStateService::with_snapshot(FocusSnapshot::default()),
        )));

        let mut cfg = AppConfig::default();
        // Force quiet hours off for this test regardless of wall-clock test hour
        cfg.companion.quiet_hours_start = "00:00".to_string();
        cfg.companion.quiet_hours_end = "00:00".to_string();
        let config_lock = Arc::new(RwLock::new(cfg));

        let now = chrono::Utc::now();
        db.companion()
            .create_open_loop(NewOpenLoop {
                id: None,
                topic: "Evening check".to_string(),
                detail: "Wrap up milestone".to_string(),
                emotional_weight: 0.8,
                due_after: (now - Duration::minutes(10)).to_rfc3339(),
                expires_at: (now + Duration::hours(12)).to_rfc3339(),
                source_ref: None,
            })
            .await
            .unwrap();

        let report = run_scheduler_cycle(&db, &config_lock, &companion, &mock_ai, &secrets, None)
            .await
            .unwrap();

        assert!(matches!(report.pulse, PulseDecision::Dispatched { .. }));
    }
}
