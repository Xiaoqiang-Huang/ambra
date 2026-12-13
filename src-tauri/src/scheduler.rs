use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ambra_ai::AiClient;
use ambra_companion::{
    CompanionRuntime, IdleConsolidationEngine, IdleConsolidationOutcome, NightRuminationEngine,
    ProactivePulseEngine, PulseDecision, RuminationOutcome,
};
use ambra_core::dto::{
    CandidateStatus, MemoryCandidatesUpdatedPayload, ProactiveMessagePayload,
    ScreenActivityBlockDto, ScreenSenseRunState,
};
use ambra_core::{AmbraError, AppConfig};
use ambra_db::DbHandle;
use ambra_vault::VaultEngine;
use ambra_vision::{OsScreenSource, OsWindowSource, ScreenSenseEngine, ScreenSource, WindowSource};
use chrono::{DateTime, Local, Timelike, Utc};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::RwLock;
use tokio::task::AbortHandle;

use crate::secrets::{slot_secret_account, SecretStore};
use crate::state::SharedAiClient;

pub const SCHEDULER_TICK_INTERVAL: Duration = Duration::from_secs(15 * 60);
pub const SCREEN_CACHE_SWEEP_INTERVAL: Duration = Duration::from_secs(30 * 60);
pub const SCREEN_STATUS_PERIODIC_EMIT_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct SchedulerCycleReport {
    pub pulse: PulseDecision,
    pub idle_consolidation: IdleConsolidationOutcome,
    pub rumination: RuminationOutcome,
    pub overview_exported: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_vault_scheduler(
    db: DbHandle,
    vault: VaultEngine,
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
                Some(&vault),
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
    vault: Option<&VaultEngine>,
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

    let pulse = match ProactivePulseEngine::tick(
        db,
        companion.as_ref(),
        &config,
        ai_client,
        background_key.as_deref(),
        chat_key.as_deref(),
    )
    .await
    {
        Ok(decision) => decision,
        Err(err) => {
            eprintln!("[Ambra] Proactive pulse error (continuing scheduler cycle): {err}");
            PulseDecision::BelowThreshold { score: 0.0 }
        }
    };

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

    let idle_consolidation = match IdleConsolidationEngine::run_if_due(
        db,
        &config,
        ai_client,
        background_key.as_deref(),
        chat_key.as_deref(),
        embedding_key.as_deref(),
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            eprintln!("[Ambra] Idle consolidation error (continuing scheduler cycle): {err}");
            IdleConsolidationOutcome {
                ran: false,
                candidates_created: 0,
                reason: format!("error: {err}"),
            }
        }
    };

    let rumination = match NightRuminationEngine::run_if_due(
        db,
        &config,
        ai_client,
        background_key.as_deref(),
        chat_key.as_deref(),
        embedding_key.as_deref(),
        false,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            eprintln!("[Ambra] Night rumination error (continuing scheduler cycle): {err}");
            RuminationOutcome {
                ran: false,
                candidates_created: 0,
                digest_updated: false,
                reason: format!("error: {err}"),
            }
        }
    };

    if idle_consolidation.candidates_created + rumination.candidates_created > 0 {
        if let Some(handle) = app_handle {
            let pending_count = db
                .memory()
                .list_candidates(Some(CandidateStatus::Pending))
                .await
                .map(|v| v.len())
                .unwrap_or(idle_consolidation.candidates_created + rumination.candidates_created);
            let _ = handle.emit(
                "memory:candidates-updated",
                MemoryCandidatesUpdatedPayload { pending_count },
            );
        }
    }

    let mut overview_exported = false;
    if rumination.ran && config.memory.self_overview_export_enabled {
        if let Some(v) = vault {
            if ambra_memory::export_self_overview_md(
                v,
                &db.memory(),
                &config.memory.self_overview_path,
            )
            .await
            .is_ok()
            {
                overview_exported = true;
            }
        }
    }

    // Automatic evening screen-diary draft generation (after 21:30 when Screen Sense is enabled
    // and today has activity blocks, writing once into Inbox/ScreenDraft-{date}.md if missing).
    if config.screen_sense.enabled {
        let now_local = Local::now();
        let after_evening_cutoff =
            now_local.hour() > 21 || (now_local.hour() == 21 && now_local.minute() >= 30);
        if after_evening_cutoff {
            if let Some(v) = vault {
                let today_str = now_local.format("%Y-%m-%d").to_string();
                let last_draft_date = db
                    .get_meta("last_auto_diary_draft_date")
                    .await
                    .ok()
                    .flatten();
                if last_draft_date.as_deref() != Some(today_str.as_str()) {
                    if let Ok(blocks) = db.screen().list_by_date(today_str.clone()).await {
                        if !blocks.is_empty() {
                            let target_rel = format!("Inbox/ScreenDraft-{today_str}.md");
                            if v.read_raw(&target_rel).is_err() {
                                let slot_ctx = if config.ai_slots.background.enabled {
                                    Some((
                                        &config.ai_slots.background,
                                        ambra_ai::AiSlotKind::Background,
                                        background_key.as_deref(),
                                    ))
                                } else if config.ai_slots.chat.enabled {
                                    Some((
                                        &config.ai_slots.chat,
                                        ambra_ai::AiSlotKind::Chat,
                                        chat_key.as_deref(),
                                    ))
                                } else {
                                    None
                                };
                                if let Ok(draft) = ambra_vision::generate_evening_diary_draft(
                                    &today_str,
                                    &db.screen(),
                                    &db.vault(),
                                    v.root(),
                                    ai_client,
                                    slot_ctx,
                                    config.language,
                                )
                                .await
                                {
                                    if v.write_atomic(&target_rel, &draft.markdown).is_ok() {
                                        let _ = db
                                            .set_meta("last_auto_diary_draft_date", &today_str)
                                            .await;
                                    }
                                }
                            } else {
                                let _ = db.set_meta("last_auto_diary_draft_date", &today_str).await;
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(SchedulerCycleReport {
        pulse,
        idle_consolidation,
        rumination,
        overview_exported,
    })
}

fn load_slot_key(secret_store: &dyn SecretStore, slot: &str) -> Option<String> {
    slot_secret_account(slot)
        .ok()
        .and_then(|acc| secret_store.get_secret(&acc).ok().flatten())
}

#[derive(Debug)]
pub struct ScreenSenseLoopState {
    pub last_state: Option<ScreenSenseRunState>,
    pub last_active_app: Option<Option<String>>,
    pub last_status_emit: Instant,
    pub last_sweep: Instant,
}

impl Default for ScreenSenseLoopState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            last_state: None,
            last_active_app: None,
            last_status_emit: now,
            last_sweep: now,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScreenSenseStepReport {
    pub state: Option<ScreenSenseRunState>,
    pub active_app: Option<String>,
    pub status_emitted: bool,
    pub block_recorded: Option<ScreenActivityBlockDto>,
    pub cache_swept: bool,
}

pub fn spawn_screen_sense_loop(
    engine: Arc<ScreenSenseEngine<OsWindowSource, OsScreenSource, SharedAiClient>>,
    db: DbHandle,
    ai_client: Arc<dyn AiClient>,
    config_lock: Arc<RwLock<AppConfig>>,
    active_doc_ai_excluded: Arc<AtomicBool>,
    secret_store: Arc<dyn SecretStore>,
    app_handle: Option<AppHandle>,
) -> AbortHandle {
    let join = tokio::spawn(async move {
        let mut loop_state = ScreenSenseLoopState::default();
        loop {
            let cfg = config_lock.read().await.clone();
            if !cfg.screen_sense.enabled {
                break;
            }

            let excluded = active_doc_ai_excluded.load(Ordering::Relaxed);
            match run_screen_sense_step(
                engine.as_ref(),
                &cfg,
                excluded,
                secret_store.as_ref(),
                app_handle.as_ref(),
                &mut loop_state,
            )
            .await
            {
                Ok(report) => {
                    if report.block_recorded.is_some() {
                        crate::state::spawn_background_embedding_task(
                            config_lock.clone(),
                            ai_client.clone(),
                            secret_store.clone(),
                            db.clone(),
                            app_handle.clone(),
                        );
                    }
                }
                Err(err) => {
                    eprintln!("[Ambra] Screen sense loop error: {err}");
                }
            }

            let sleep_secs = u64::from(cfg.screen_sense.poll_interval_sec.max(3));
            tokio::time::sleep(Duration::from_secs(sleep_secs)).await;
        }
    });

    join.abort_handle()
}

pub async fn run_screen_sense_step<W: WindowSource, S: ScreenSource, C: AiClient>(
    engine: &ScreenSenseEngine<W, S, C>,
    config: &AppConfig,
    active_doc_ai_excluded: bool,
    secret_store: &dyn SecretStore,
    app_handle: Option<&AppHandle>,
    loop_state: &mut ScreenSenseLoopState,
) -> Result<ScreenSenseStepReport, AmbraError> {
    if !config.screen_sense.enabled {
        return Ok(ScreenSenseStepReport::default());
    }

    let mut report = ScreenSenseStepReport::default();
    let mut status_dirty = false;

    match engine
        .process_l0_tick(&config.screen_sense, active_doc_ai_excluded)
        .await
    {
        Ok(tick) => {
            report.state = Some(tick.state);
            report.active_app = tick.active_app.clone();
            let state_changed = loop_state.last_state != Some(tick.state);
            let app_changed = loop_state.last_active_app.as_ref() != Some(&tick.active_app);
            let periodic_due =
                loop_state.last_status_emit.elapsed() >= SCREEN_STATUS_PERIODIC_EMIT_INTERVAL;
            if state_changed || app_changed || periodic_due {
                loop_state.last_state = Some(tick.state);
                loop_state.last_active_app = Some(tick.active_app);
                status_dirty = true;
            }
        }
        Err(err) => {
            eprintln!("[Ambra] screen_sense L0 tick skipped: {err}");
        }
    }

    if engine
        .should_flush_batch(Utc::now(), &config.screen_sense)
        .await
    {
        let vision_key = load_slot_key(secret_store, "vision");
        match engine
            .flush_batch(
                &config.screen_sense,
                &config.ai_slots.vision,
                vision_key.as_deref(),
            )
            .await
        {
            Ok(Some(block)) => {
                if let Some(handle) = app_handle {
                    let _ = handle.emit("screen:block-recorded", block.clone());
                }
                report.block_recorded = Some(block);
                status_dirty = true;
            }
            Ok(None) => {
                status_dirty = true;
            }
            Err(err) => {
                eprintln!("[Ambra] screen_sense flush_batch error: {err}");
            }
        }
    }

    if loop_state.last_sweep.elapsed() >= SCREEN_CACHE_SWEEP_INTERVAL {
        match engine.sweep_cache(&config.screen_sense) {
            Ok(_) => {
                loop_state.last_sweep = Instant::now();
                report.cache_swept = true;
            }
            Err(err) => {
                eprintln!("[Ambra] screen_sense cache sweep error: {err}");
            }
        }
    }

    if status_dirty {
        let today = Local::now().format("%Y-%m-%d").to_string();
        if let Ok(status) = engine.get_status(&today, &config.screen_sense).await {
            if let Some(handle) = app_handle {
                let _ = handle.emit("screen:status-changed", status);
            }
            loop_state.last_status_emit = Instant::now();
            report.status_emitted = true;
        }
    }

    Ok(report)
}

#[allow(clippy::too_many_arguments)]
pub async fn run_screen_sense_step_at<W: WindowSource, S: ScreenSource, C: AiClient>(
    engine: &ScreenSenseEngine<W, S, C>,
    config: &AppConfig,
    active_doc_ai_excluded: bool,
    secret_store: &dyn SecretStore,
    app_handle: Option<&AppHandle>,
    loop_state: &mut ScreenSenseLoopState,
    now_utc: DateTime<Utc>,
    now_local: DateTime<Local>,
) -> Result<ScreenSenseStepReport, AmbraError> {
    if !config.screen_sense.enabled {
        return Ok(ScreenSenseStepReport::default());
    }

    let mut report = ScreenSenseStepReport::default();
    let mut status_dirty = false;
    let today = now_local.format("%Y-%m-%d").to_string();

    match engine
        .process_l0_tick_at(
            now_utc,
            now_local,
            &config.screen_sense,
            active_doc_ai_excluded,
        )
        .await
    {
        Ok(tick) => {
            report.state = Some(tick.state);
            report.active_app = tick.active_app.clone();
            let state_changed = loop_state.last_state != Some(tick.state);
            let app_changed = loop_state.last_active_app.as_ref() != Some(&tick.active_app);
            let periodic_due =
                loop_state.last_status_emit.elapsed() >= SCREEN_STATUS_PERIODIC_EMIT_INTERVAL;
            if state_changed || app_changed || periodic_due {
                loop_state.last_state = Some(tick.state);
                loop_state.last_active_app = Some(tick.active_app);
                status_dirty = true;
            }
        }
        Err(err) => {
            eprintln!("[Ambra] screen_sense L0 tick skipped: {err}");
        }
    }

    if engine
        .should_flush_batch(now_utc, &config.screen_sense)
        .await
    {
        let vision_key = load_slot_key(secret_store, "vision");
        match engine
            .flush_batch_at(
                now_utc,
                &today,
                &config.screen_sense,
                &config.ai_slots.vision,
                vision_key.as_deref(),
            )
            .await
        {
            Ok(Some(block)) => {
                if let Some(handle) = app_handle {
                    let _ = handle.emit("screen:block-recorded", block.clone());
                }
                report.block_recorded = Some(block);
                status_dirty = true;
            }
            Ok(None) => {
                status_dirty = true;
            }
            Err(err) => {
                eprintln!("[Ambra] screen_sense flush_batch error: {err}");
            }
        }
    }

    if loop_state.last_sweep.elapsed() >= SCREEN_CACHE_SWEEP_INTERVAL {
        match engine.sweep_cache(&config.screen_sense) {
            Ok(_) => {
                loop_state.last_sweep = Instant::now();
                report.cache_swept = true;
            }
            Err(err) => {
                eprintln!("[Ambra] screen_sense cache sweep error: {err}");
            }
        }
    }

    if status_dirty {
        if let Ok(status) = engine.get_status(&today, &config.screen_sense).await {
            if let Some(handle) = app_handle {
                let _ = handle.emit("screen:status-changed", status);
            }
            loop_state.last_status_emit = Instant::now();
            report.status_emitted = true;
        }
    }

    Ok(report)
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

        let report = run_scheduler_cycle(
            &db,
            None,
            &config_lock,
            &companion,
            &mock_ai,
            &secrets,
            None,
        )
        .await
        .unwrap();

        assert!(matches!(report.pulse, PulseDecision::Dispatched { .. }));
    }

    #[tokio::test]
    async fn screen_sense_step_tracks_status_flushes_batch_and_sweeps_cache() {
        use ambra_core::config::ScreenStorageMode;
        use ambra_core::dto::ScreenAnalysisMode;
        use ambra_vision::{
            ActiveWindowSnapshot, MockScreenSource, MockWindowSource, VisionStateService,
        };
        use chrono::TimeZone;
        use tempfile::tempdir;

        let tmp = tempdir().unwrap();
        let vault_dir = tmp.path().join("Vault");
        let cache_dir = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault_dir).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        let win_source = MockWindowSource::new(ActiveWindowSnapshot {
            app_name: "Code.exe".to_string(),
            window_title: "scheduler.rs - ambra".to_string(),
            x: 100,
            y: 100,
            width: 1200,
            height: 800,
            idle_sec: 1,
            is_fullscreen: false,
        });
        let screen_source = MockScreenSource::default();
        let ai = MockAiClient::new();
        let vision_state = VisionStateService::default();

        let engine = ScreenSenseEngine::new(
            db.clone(),
            vault_dir,
            &cache_dir,
            win_source.clone(),
            screen_source,
            ai,
            vision_state.clone(),
        )
        .unwrap();

        let mut cfg = AppConfig::default();
        cfg.enable_screen_sense_with_consent(1).unwrap();
        cfg.screen_sense.batch_interval_min = 1;
        cfg.screen_sense.storage_mode = ScreenStorageMode::MetadataOnly;

        let secrets = MemoryKeyringStore::new();
        let mut loop_state = ScreenSenseLoopState::default();

        let t0 = Utc.with_ymd_and_hms(2026, 12, 12, 14, 0, 0).unwrap();
        let l0 = Local.with_ymd_and_hms(2026, 12, 12, 14, 0, 0).unwrap();

        // First tick detects active app & emits status change, no batch flush yet
        let r0 = run_screen_sense_step_at(
            &engine,
            &cfg,
            false,
            &secrets,
            None,
            &mut loop_state,
            t0,
            l0,
        )
        .await
        .unwrap();
        assert_eq!(r0.state, Some(ScreenSenseRunState::Active));
        assert_eq!(r0.active_app.as_deref(), Some("Code.exe"));
        assert!(r0.status_emitted);
        assert!(r0.block_recorded.is_none());

        // Subsequent ticks within poll window keep accumulating active dwell without re-emitting status
        for offset in [10i64, 20, 30] {
            let r_mid = run_screen_sense_step_at(
                &engine,
                &cfg,
                false,
                &secrets,
                None,
                &mut loop_state,
                t0 + Duration::seconds(offset),
                l0 + Duration::seconds(offset),
            )
            .await
            .unwrap();
            assert!(!r_mid.status_emitted);
            assert!(r_mid.block_recorded.is_none());
        }

        // Switching app emits status change
        win_source.set_snapshot(ActiveWindowSnapshot {
            app_name: "Firefox.exe".to_string(),
            window_title: "Rust Docs".to_string(),
            x: 100,
            y: 100,
            width: 1200,
            height: 800,
            idle_sec: 1,
            is_fullscreen: false,
        });
        let r2 = run_screen_sense_step_at(
            &engine,
            &cfg,
            false,
            &secrets,
            None,
            &mut loop_state,
            t0 + Duration::seconds(40),
            l0 + Duration::seconds(40),
        )
        .await
        .unwrap();
        assert!(r2.status_emitted);
        assert_eq!(r2.active_app.as_deref(), Some("Firefox.exe"));

        // Accumulate >= 60s total active dwell before batch flush
        let r2b = run_screen_sense_step_at(
            &engine,
            &cfg,
            false,
            &secrets,
            None,
            &mut loop_state,
            t0 + Duration::seconds(52),
            l0 + Duration::seconds(52),
        )
        .await
        .unwrap();
        assert!(r2b.block_recorded.is_none());

        // Advancing past batch_interval_min (65s) triggers flush_batch & block_recorded
        let r3 = run_screen_sense_step_at(
            &engine,
            &cfg,
            false,
            &secrets,
            None,
            &mut loop_state,
            t0 + Duration::seconds(65),
            l0 + Duration::seconds(65),
        )
        .await
        .unwrap();
        let block = r3.block_recorded.expect("expected batch flush block");
        assert_eq!(block.analysis_mode, ScreenAnalysisMode::L0TextFallback);
        assert!(r3.status_emitted);

        // Sweeps cache when 30-min interval has elapsed
        loop_state.last_sweep = Instant::now() - std::time::Duration::from_secs(31 * 60);
        let r4 = run_screen_sense_step_at(
            &engine,
            &cfg,
            false,
            &secrets,
            None,
            &mut loop_state,
            t0 + Duration::seconds(70),
            l0 + Duration::seconds(70),
        )
        .await
        .unwrap();
        assert!(r4.cache_swept);
    }
}
