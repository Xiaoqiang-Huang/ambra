pub mod analyzer;
pub mod cache;
pub mod capture;
pub mod diff;
pub mod draft;
pub mod grid;
pub mod poller;
pub mod privacy;

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use ambra_ai::{AiClient, AiSlotKind, BudgetGuard};
use ambra_core::config::{AiSlotConfig, LanguageCode, ScreenSenseConfig, ScreenStorageMode};
use ambra_core::dto::{
    BudgetBucket, DailyDraftReceipt, ScreenActivityBlockDto, ScreenCacheStatsDto,
    ScreenSenseRunState, ScreenSenseStatusDto,
};
use ambra_core::{AmbraError, FocusSnapshot, ScreenStateReader};
use ambra_db::DbHandle;
use ambra_vault::VaultHandle;
use async_trait::async_trait;
use chrono::{DateTime, Local, Utc};

pub use analyzer::{BatchAnalysisInput, BatchAnalyzer};
pub use cache::{ScreenCacheManager, SweepReport};
pub use capture::{
    filter_physical_monitors, is_virtual_or_invalid_monitor, select_target_monitor,
    MockScreenSource, MonitorDescriptor, OsScreenSource, ScreenSource,
};
pub use diff::{FrameFingerprint, ImagePerceptionUtils, MAX_CAPTURE_LONG_EDGE};
pub use draft::generate_evening_diary_draft;
pub use grid::{CapturedFrame, ComposedGrid, GridComposer};
pub use poller::{
    os_idle_seconds, ActiveWindowSnapshot, L0BatchAccumulator, L0Poller, L0TickOutcome,
    MockWindowSource, OsWindowSource, WindowSource,
};
pub use privacy::{PrivacyDecision, ScreenPrivacyFilter};

#[derive(Debug, Default, Clone)]
pub struct VisionStateService {
    snapshot: Arc<RwLock<FocusSnapshot>>,
}

impl VisionStateService {
    pub fn with_snapshot(snapshot: FocusSnapshot) -> Self {
        Self {
            snapshot: Arc::new(RwLock::new(snapshot)),
        }
    }

    pub fn update_snapshot(&self, snapshot: FocusSnapshot) {
        let mut guard = self
            .snapshot
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = snapshot;
    }

    pub fn snapshot(&self) -> FocusSnapshot {
        self.snapshot
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[async_trait]
impl ScreenStateReader for VisionStateService {
    async fn current_focus_snapshot(&self) -> Result<FocusSnapshot, AmbraError> {
        Ok(self.snapshot())
    }
}

pub struct VisionPipelineContext<C: AiClient> {
    pub db: DbHandle,
    pub vault: VaultHandle,
    pub ai: C,
}

#[derive(Debug, Clone)]
pub struct L0TickResult {
    pub state: ScreenSenseRunState,
    pub frame_captured: bool,
    pub frame_kept: bool,
    pub active_app: Option<String>,
    pub privacy_decision: PrivacyDecision,
}

#[derive(Debug)]
struct EngineRuntimeState {
    poller: L0Poller,
    prev_fingerprint: Option<FrameFingerprint>,
    batch_frames: Vec<CapturedFrame>,
    staging_files: Vec<PathBuf>,
    batch_started_at: Option<DateTime<Utc>>,
    paused_until: Option<DateTime<Utc>>,
    last_state: ScreenSenseRunState,
    last_active_app: Option<String>,
    last_block_summary: Option<String>,
    batch_primary_category: Option<&'static str>,
    switched_category_since: Option<DateTime<Utc>>,
}

impl Default for EngineRuntimeState {
    fn default() -> Self {
        Self {
            poller: L0Poller::default(),
            prev_fingerprint: None,
            batch_frames: Vec::new(),
            staging_files: Vec::new(),
            batch_started_at: None,
            paused_until: None,
            last_state: ScreenSenseRunState::Off,
            last_active_app: None,
            last_block_summary: None,
            batch_primary_category: None,
            switched_category_since: None,
        }
    }
}

pub struct ScreenSenseEngine<W: WindowSource, S: ScreenSource, C: AiClient> {
    db: DbHandle,
    vault_root: PathBuf,
    cache: ScreenCacheManager,
    window_source: W,
    screen_source: S,
    ai_client: C,
    budget_guard: BudgetGuard,
    vision_state: VisionStateService,
    runtime: tokio::sync::Mutex<EngineRuntimeState>,
}

impl<C: AiClient> ScreenSenseEngine<OsWindowSource, OsScreenSource, C> {
    pub fn with_os_sources(
        db: DbHandle,
        vault_root: PathBuf,
        cache_dir: &Path,
        ai_client: C,
        vision_state: VisionStateService,
    ) -> Result<Self, AmbraError> {
        Self::new(
            db,
            vault_root,
            cache_dir,
            OsWindowSource::new(),
            OsScreenSource::new(),
            ai_client,
            vision_state,
        )
    }
}

impl<W: WindowSource, S: ScreenSource, C: AiClient> ScreenSenseEngine<W, S, C> {
    pub fn new(
        db: DbHandle,
        vault_root: PathBuf,
        cache_dir: &Path,
        window_source: W,
        screen_source: S,
        ai_client: C,
        vision_state: VisionStateService,
    ) -> Result<Self, AmbraError> {
        let cache = ScreenCacheManager::new(&vault_root, cache_dir)?;
        Ok(Self {
            db,
            vault_root,
            cache,
            window_source,
            screen_source,
            ai_client,
            budget_guard: BudgetGuard::new(),
            vision_state,
            runtime: tokio::sync::Mutex::new(EngineRuntimeState::default()),
        })
    }

    pub fn cache(&self) -> &ScreenCacheManager {
        &self.cache
    }

    pub fn window_source(&self) -> &W {
        &self.window_source
    }

    pub fn screen_source(&self) -> &S {
        &self.screen_source
    }

    pub async fn set_paused_until(&self, paused_until: Option<DateTime<Utc>>) {
        let mut rt = self.runtime.lock().await;
        rt.paused_until = paused_until;
        if paused_until.is_some() {
            rt.last_state = ScreenSenseRunState::Paused;
            self.vision_state.update_snapshot(FocusSnapshot::default());
        }
    }

    pub async fn process_l0_tick(
        &self,
        config: &ScreenSenseConfig,
        active_ambra_doc_excluded: bool,
    ) -> Result<L0TickResult, AmbraError> {
        self.process_l0_tick_at(Utc::now(), Local::now(), config, active_ambra_doc_excluded)
            .await
    }

    pub async fn process_l0_tick_at(
        &self,
        now_utc: DateTime<Utc>,
        now_local: DateTime<Local>,
        config: &ScreenSenseConfig,
        active_ambra_doc_excluded: bool,
    ) -> Result<L0TickResult, AmbraError> {
        let mut rt = self.runtime.lock().await;
        if !config.enabled {
            rt.last_state = ScreenSenseRunState::Off;
            self.vision_state.update_snapshot(FocusSnapshot::default());
            return Ok(L0TickResult {
                state: ScreenSenseRunState::Off,
                frame_captured: false,
                frame_kept: false,
                active_app: None,
                privacy_decision: PrivacyDecision::Allowed,
            });
        }

        if let Some(until) = rt.paused_until {
            if now_utc < until {
                rt.last_state = ScreenSenseRunState::Paused;
                self.vision_state.update_snapshot(FocusSnapshot::default());
                return Ok(L0TickResult {
                    state: ScreenSenseRunState::Paused,
                    frame_captured: false,
                    frame_kept: false,
                    active_app: rt.last_active_app.clone(),
                    privacy_decision: PrivacyDecision::Allowed,
                });
            }
            rt.paused_until = None;
        }

        if rt.batch_started_at.is_none() {
            rt.batch_started_at = Some(now_utc);
        }

        let snapshot = self.window_source.poll_active_window()?;
        let privacy = ScreenPrivacyFilter::from_config(config);
        let outcome = rt.poller.tick(
            now_utc,
            &snapshot,
            active_ambra_doc_excluded,
            &privacy,
            config,
        );

        // Track sustained coarse category switch (>= 3 min) for early batch flush (ARCHITECTURE §5.3).
        if !outcome.privacy_decision.is_blocked() && !snapshot.app_name.trim().is_empty() {
            let current_cat = coarse_app_category(&snapshot.app_name);
            match rt.batch_primary_category {
                None => {
                    rt.batch_primary_category = Some(current_cat);
                    rt.switched_category_since = None;
                }
                Some(primary) if primary == current_cat => {
                    rt.switched_category_since = None;
                }
                Some(_) => {
                    if rt.switched_category_since.is_none() {
                        rt.switched_category_since = Some(now_utc);
                    }
                }
            }
        }

        // Update live FocusSnapshot for ProactivePulseEngine.
        let (snap_app, snap_title) = if outcome.privacy_decision.is_blocked() {
            (String::new(), String::new())
        } else {
            (snapshot.app_name.clone(), snapshot.window_title.clone())
        };
        self.vision_state.update_snapshot(FocusSnapshot {
            app_name: snap_app,
            window_title: snap_title,
            idle_sec: snapshot.idle_sec,
            is_fullscreen: snapshot.is_fullscreen,
            focus_score: outcome.focus_score,
            stuck_signal: outcome.stuck_signal,
            active_ambra_doc_excluded,
            captured_at: now_utc,
        });

        rt.last_state = outcome.state;
        rt.last_active_app = if outcome.privacy_decision.is_blocked() {
            None
        } else {
            Some(snapshot.app_name.clone())
        };

        if !outcome.should_capture_l1 {
            return Ok(L0TickResult {
                state: outcome.state,
                frame_captured: false,
                frame_kept: false,
                active_app: rt.last_active_app.clone(),
                privacy_decision: outcome.privacy_decision,
            });
        }

        // L1 Capture: virtual display filter + target monitor selection + capture
        let monitors = self.screen_source.list_monitors()?;
        let target = select_target_monitor(&monitors, &snapshot)?;
        let rgba = self.screen_source.capture_monitor(&target.id)?;
        rt.poller.mark_l1_captured(now_utc);

        let downscaled = ImagePerceptionUtils::downscale_rgba(rgba, MAX_CAPTURE_LONG_EDGE);
        let fp = ImagePerceptionUtils::fingerprint(&downscaled);
        let keep = ImagePerceptionUtils::should_keep_frame(rt.prev_fingerprint.as_ref(), &fp);
        if !keep {
            return Ok(L0TickResult {
                state: outcome.state,
                frame_captured: true,
                frame_kept: false,
                active_app: rt.last_active_app.clone(),
                privacy_decision: outcome.privacy_decision,
            });
        }

        let change_score = ImagePerceptionUtils::change_score(rt.prev_fingerprint.as_ref(), &fp);
        rt.prev_fingerprint = Some(fp);

        let jpeg_bytes =
            ImagePerceptionUtils::encode_jpeg(&downscaled, diff::STAGING_JPEG_QUALITY)?;
        let filename = format!("frame_{}.jpg", now_utc.timestamp_millis());
        let saved_path = self.cache.write_staging_file(&filename, &jpeg_bytes)?;
        rt.staging_files.push(saved_path);
        rt.batch_frames.push(CapturedFrame {
            timestamp: now_local,
            image: downscaled,
            change_score,
        });

        Ok(L0TickResult {
            state: outcome.state,
            frame_captured: true,
            frame_kept: true,
            active_app: rt.last_active_app.clone(),
            privacy_decision: outcome.privacy_decision,
        })
    }

    pub async fn should_flush_batch(
        &self,
        now_utc: DateTime<Utc>,
        config: &ScreenSenseConfig,
    ) -> bool {
        let rt = self.runtime.lock().await;
        let Some(started) = rt.batch_started_at else {
            return false;
        };
        let interval_secs = i64::from(config.batch_interval_min.max(1)) * 60;
        if (now_utc - started).num_seconds() >= interval_secs {
            return true;
        }
        // Early flush when user sustains a different coarse app category for >= 3 minutes (180s).
        if let Some(switched_at) = rt.switched_category_since {
            if (now_utc - switched_at).num_seconds() >= 180
                && (now_utc - started).num_seconds() >= 60
            {
                return true;
            }
        }
        false
    }

    pub async fn flush_batch(
        &self,
        config: &ScreenSenseConfig,
        vision_slot: &AiSlotConfig,
        vision_api_key: Option<&str>,
    ) -> Result<Option<ScreenActivityBlockDto>, AmbraError> {
        let now_utc = Utc::now();
        let today = Local::now().format("%Y-%m-%d").to_string();
        self.flush_batch_at(now_utc, &today, config, vision_slot, vision_api_key)
            .await
    }

    pub async fn flush_batch_at(
        &self,
        now_utc: DateTime<Utc>,
        today_local: &str,
        config: &ScreenSenseConfig,
        vision_slot: &AiSlotConfig,
        vision_api_key: Option<&str>,
    ) -> Result<Option<ScreenActivityBlockDto>, AmbraError> {
        let (input, prev_summary) = {
            let mut rt = self.runtime.lock().await;
            let start_at = rt.batch_started_at.unwrap_or(now_utc).to_rfc3339();
            rt.batch_started_at = Some(now_utc);
            let focus_score = rt.poller.compute_focus_score();
            let stuck_signal = rt.poller.is_stuck();
            let l0_batch = rt.poller.take_batch();
            let l0_apps = l0_batch.sorted_apps();
            let frames = std::mem::take(&mut rt.batch_frames);
            let staging_files = std::mem::take(&mut rt.staging_files);
            rt.prev_fingerprint = None;
            rt.batch_primary_category = None;
            rt.switched_category_since = None;
            let prev = rt.last_block_summary.clone();

            (
                BatchAnalysisInput {
                    date: today_local.to_string(),
                    start_at,
                    end_at: now_utc.to_rfc3339(),
                    active_duration_sec: l0_batch.active_duration_sec,
                    l0_apps,
                    l0_titles: l0_batch.observed_titles,
                    focus_score,
                    stuck_signal,
                    frames,
                    staging_files,
                    prev_block_summary: prev.clone(),
                    recent_vault_docs: Vec::new(),
                },
                prev,
            )
        };

        let recent_vault_docs = self.db.vault().list_documents().await.unwrap_or_default();
        let mut enriched_input = input;
        enriched_input.recent_vault_docs = recent_vault_docs;
        enriched_input.prev_block_summary = prev_summary;

        let res = BatchAnalyzer::analyze_and_commit(
            &self.db,
            &self.cache,
            &self.ai_client,
            &self.budget_guard,
            config,
            vision_slot,
            vision_api_key,
            enriched_input,
        )
        .await?;

        if let Some(ref block) = res {
            let mut rt = self.runtime.lock().await;
            rt.last_block_summary = Some(block.summary.clone());
        }

        Ok(res)
    }

    pub async fn purge_today(
        &self,
        today_local: &str,
        config: &ScreenSenseConfig,
    ) -> Result<ScreenCacheStatsDto, AmbraError> {
        {
            let mut rt = self.runtime.lock().await;
            rt.batch_frames.clear();
            rt.staging_files.clear();
            rt.prev_fingerprint = None;
            let _ = rt.poller.take_batch();
        }
        self.db.screen().purge_date(today_local.to_string()).await?;
        self.cache.purge_all()?;
        self.cache
            .get_cache_stats(config.storage_mode, config.ring_max_mb)
    }

    pub fn sweep_cache(&self, config: &ScreenSenseConfig) -> Result<SweepReport, AmbraError> {
        self.cache
            .sweep_orphans(config.retention_hours, config.ring_max_mb)
    }

    pub async fn get_status(
        &self,
        today_local: &str,
        config: &ScreenSenseConfig,
    ) -> Result<ScreenSenseStatusDto, AmbraError> {
        let (paused_until, state, active_app) = {
            let rt = self.runtime.lock().await;
            let state = if !config.enabled {
                ScreenSenseRunState::Off
            } else if matches!(rt.paused_until, Some(u) if Utc::now() < u) {
                ScreenSenseRunState::Paused
            } else if rt.last_state == ScreenSenseRunState::Off {
                ScreenSenseRunState::Active
            } else {
                rt.last_state
            };
            (
                rt.paused_until.map(|dt| dt.to_rfc3339()),
                state,
                rt.last_active_app.clone(),
            )
        };

        let cache_stats = self
            .cache
            .get_cache_stats(config.storage_mode, config.ring_max_mb)?;
        let budget = self
            .db
            .budget()
            .get_usage(
                today_local.to_string(),
                BudgetBucket::ScreenVlm,
                config.daily_vlm_budget,
            )
            .await?;

        Ok(ScreenSenseStatusDto {
            enabled: config.enabled,
            paused_until,
            state,
            active_app,
            cache_stats,
            budget,
            storage_mode: config.storage_mode,
        })
    }

    pub async fn generate_daily_draft(
        &self,
        date: &str,
        ai_slot: Option<(&AiSlotConfig, AiSlotKind, Option<&str>)>,
        language: LanguageCode,
    ) -> Result<DailyDraftReceipt, AmbraError> {
        generate_evening_diary_draft(
            date,
            &self.db.screen(),
            &self.db.vault(),
            &self.vault_root,
            &self.ai_client,
            ai_slot,
            language,
        )
        .await
    }
}

pub fn default_storage_mode_allows_images(mode: ScreenStorageMode) -> bool {
    mode != ScreenStorageMode::MetadataOnly
}

fn coarse_app_category(app_name: &str) -> &'static str {
    let lower = app_name.to_ascii_lowercase();
    if lower.contains("code")
        || lower.contains("cursor")
        || lower.contains("idea")
        || lower.contains("rust")
        || lower.contains("terminal")
        || lower.contains("powershell")
        || lower.contains("wt")
        || lower.contains("iterm")
        || lower.contains("git")
    {
        "coding"
    } else if lower.contains("obsidian")
        || lower.contains("ambra")
        || lower.contains("notion")
        || lower.contains("word")
        || lower.contains("typora")
        || lower.contains("docs")
    {
        "writing"
    } else if lower.contains("wechat")
        || lower.contains("weixin")
        || lower.contains("qq")
        || lower.contains("slack")
        || lower.contains("discord")
        || lower.contains("teams")
        || lower.contains("feishu")
        || lower.contains("lark")
        || lower.contains("dingtalk")
    {
        "communication"
    } else if lower.contains("chrome")
        || lower.contains("edge")
        || lower.contains("firefox")
        || lower.contains("brave")
        || lower.contains("arc")
        || lower.contains("safari")
    {
        "browser"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::config::AiProviderKind;
    use ambra_core::dto::ScreenAnalysisMode;
    use chrono::TimeZone;
    use image::{Rgba, RgbaImage};
    use tempfile::tempdir;

    fn solid_rgba(r: u8, g: u8, b: u8) -> RgbaImage {
        let mut img = RgbaImage::from_pixel(1920, 1080, Rgba([r, g, b, 255]));
        for y in 120..900 {
            for x in 100..1500 {
                if (x + y) % 19 == 0 {
                    img.put_pixel(x, y, Rgba([240, 240, 245, 255]));
                }
            }
        }
        img
    }

    #[tokio::test]
    async fn vision_service_implements_screen_state_reader() {
        let svc = VisionStateService::with_snapshot(FocusSnapshot {
            app_name: "Code.exe".to_string(),
            focus_score: 82,
            ..Default::default()
        });
        let snap = svc.current_focus_snapshot().await.unwrap();
        assert_eq!(snap.app_name, "Code.exe");
        assert_eq!(snap.focus_score, 82);
    }

    #[tokio::test]
    async fn privacy_filter_blocks_all_tiers_with_zero_capture_calls() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        let win_source = MockWindowSource::new(ActiveWindowSnapshot::default());
        let screen_source = MockScreenSource::new(
            vec![MonitorDescriptor {
                id: "m1".to_string(),
                name: "\\\\.\\DISPLAY1".to_string(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
            }],
            solid_rgba(30, 40, 60),
        );
        let ai = MockAiClient::new();
        let vision_state = VisionStateService::default();
        let engine = ScreenSenseEngine::new(
            db,
            vault,
            &cache,
            win_source.clone(),
            screen_source.clone(),
            ai,
            vision_state,
        )
        .unwrap();

        let cfg = ScreenSenseConfig {
            enabled: true,
            consent_version: Some(1),
            ..Default::default()
        };

        let t0 = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        let local0 = Local.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();

        // Tier 1: 1Password
        win_source.set_snapshot(ActiveWindowSnapshot {
            app_name: "1Password.exe".to_string(),
            window_title: "Main Vault".to_string(),
            width: 1000,
            height: 700,
            ..Default::default()
        });
        for sec in [0i64, 16, 32] {
            let r = engine
                .process_l0_tick_at(
                    t0 + chrono::Duration::seconds(sec),
                    local0 + chrono::Duration::seconds(sec),
                    &cfg,
                    false,
                )
                .await
                .unwrap();
            assert_eq!(r.state, ScreenSenseRunState::PrivacyBlocked);
            assert!(!r.frame_captured);
        }

        // Tier 2: Sensitive title (.env, InPrivate, 密码)
        for (idx, title) in ["New InPrivate Window", "编辑 .env - Code", "重置登录密码"]
            .iter()
            .enumerate()
        {
            win_source.set_snapshot(ActiveWindowSnapshot {
                app_name: "Code.exe".to_string(),
                window_title: (*title).to_string(),
                width: 1200,
                height: 800,
                ..Default::default()
            });
            let offset = 60 + (idx as i64) * 20;
            let r = engine
                .process_l0_tick_at(
                    t0 + chrono::Duration::seconds(offset),
                    local0 + chrono::Duration::seconds(offset),
                    &cfg,
                    false,
                )
                .await
                .unwrap();
            assert_eq!(r.state, ScreenSenseRunState::PrivacyBlocked);
        }

        // Tier 3: Active Ambra note with ai_excluded == true
        win_source.set_snapshot(ActiveWindowSnapshot {
            app_name: "ambra.exe".to_string(),
            window_title: "Ambra - Private Diary".to_string(),
            width: 1200,
            height: 800,
            ..Default::default()
        });
        let r3 = engine
            .process_l0_tick_at(
                t0 + chrono::Duration::seconds(140),
                local0 + chrono::Duration::seconds(140),
                &cfg,
                true,
            )
            .await
            .unwrap();
        assert_eq!(r3.state, ScreenSenseRunState::PrivacyBlocked);

        // Hard assertion: ScreenSource::capture_monitor() was called 0 times!
        assert_eq!(screen_source.capture_calls(), 0);
    }

    #[tokio::test]
    async fn full_pipeline_captures_dedups_analyzes_and_burns_cache() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        let win_source = MockWindowSource::new(ActiveWindowSnapshot {
            app_name: "Code.exe".to_string(),
            window_title: "ambra-vision - lib.rs".to_string(),
            x: 100,
            y: 100,
            width: 1200,
            height: 800,
            idle_sec: 1,
            is_fullscreen: false,
        });
        let screen_source = MockScreenSource::new(
            vec![MonitorDescriptor {
                id: "m1".to_string(),
                name: "\\\\.\\DISPLAY1".to_string(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
            }],
            solid_rgba(25, 35, 50),
        );
        let ai = MockAiClient::new();
        ai.enqueue_reply(
            r#"{"category":"coding","topic":"Screen Sense Engine","summary":"Testing full capture-to-VLM pipeline","focusScore":91,"stuckSignal":false,"keywords":["rust","vision"]}"#,
        );
        let vision_state = VisionStateService::default();

        let engine = ScreenSenseEngine::new(
            db.clone(),
            vault.clone(),
            &cache,
            win_source,
            screen_source.clone(),
            ai,
            vision_state.clone(),
        )
        .unwrap();

        let cfg = ScreenSenseConfig {
            enabled: true,
            consent_version: Some(1),
            ..Default::default()
        };

        let t0 = Utc.with_ymd_and_hms(2026, 12, 12, 14, 0, 0).unwrap();
        let l0 = Local.with_ymd_and_hms(2026, 12, 12, 14, 0, 0).unwrap();

        // Tick 0s: focus starts
        let r0 = engine
            .process_l0_tick_at(t0, l0, &cfg, false)
            .await
            .unwrap();
        assert!(!r0.frame_captured);

        // Tick 16s: L1 capture triggers & keeps 1st frame
        let r1 = engine
            .process_l0_tick_at(
                t0 + chrono::Duration::seconds(16),
                l0 + chrono::Duration::seconds(16),
                &cfg,
                false,
            )
            .await
            .unwrap();
        assert!(r1.frame_captured);
        assert!(r1.frame_kept);

        // Tick 110s: L1 capture triggers again, identical frame is dropped in memory
        let r2 = engine
            .process_l0_tick_at(
                t0 + chrono::Duration::seconds(110),
                l0 + chrono::Duration::seconds(110),
                &cfg,
                false,
            )
            .await
            .unwrap();
        assert!(r2.frame_captured);
        assert!(!r2.frame_kept);
        assert_eq!(screen_source.capture_calls(), 2);

        // Flush batch -> VLM analyzes, persists block, BurnAfterAnalysis deletes staging + grid
        let slot = AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5vl:7b".to_string(),
            enabled: true,
        };
        let block = engine
            .flush_batch_at(
                t0 + chrono::Duration::seconds(120),
                "2026-12-12",
                &cfg,
                &slot,
                None,
            )
            .await
            .unwrap()
            .unwrap();

        assert_eq!(block.category, "coding");
        assert_eq!(block.topic, "Screen Sense Engine");
        assert_eq!(block.analysis_mode, ScreenAnalysisMode::VlmGrid);

        let status = engine.get_status("2026-12-12", &cfg).await.unwrap();
        assert_eq!(status.cache_stats.file_count, 0);
        assert_eq!(status.cache_stats.bytes_used, 0);
        assert_eq!(status.budget.calls_used, 1);

        // Live VisionStateService updated
        let snap = vision_state.current_focus_snapshot().await.unwrap();
        assert_eq!(snap.app_name, "Code.exe");
        assert!(snap.focus_score > 0);
    }

    #[tokio::test]
    async fn pause_resets_vision_state_snapshot_to_default() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        let win_source = MockWindowSource::new(ActiveWindowSnapshot {
            app_name: "Code.exe".to_string(),
            window_title: "main.rs".to_string(),
            width: 1200,
            height: 800,
            ..Default::default()
        });
        let screen_source = MockScreenSource::new(
            vec![MonitorDescriptor {
                id: "m1".to_string(),
                name: "\\\\.\\DISPLAY1".to_string(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
            }],
            solid_rgba(25, 35, 50),
        );
        let ai = MockAiClient::new();
        let vision_state = VisionStateService::default();

        let engine = ScreenSenseEngine::new(
            db,
            vault,
            &cache,
            win_source,
            screen_source,
            ai,
            vision_state.clone(),
        )
        .unwrap();

        let cfg = ScreenSenseConfig {
            enabled: true,
            consent_version: Some(1),
            ..Default::default()
        };

        let t0 = Utc.with_ymd_and_hms(2026, 12, 12, 15, 0, 0).unwrap();
        let l0 = Local.with_ymd_and_hms(2026, 12, 12, 15, 0, 0).unwrap();
        engine
            .process_l0_tick_at(t0, l0, &cfg, false)
            .await
            .unwrap();
        let pre_pause = vision_state.current_focus_snapshot().await.unwrap();
        assert_eq!(pre_pause.app_name, "Code.exe");
        assert!(pre_pause.focus_score > 0);

        engine
            .set_paused_until(Some(t0 + chrono::Duration::minutes(30)))
            .await;
        let tick = engine
            .process_l0_tick_at(
                t0 + chrono::Duration::seconds(15),
                l0 + chrono::Duration::seconds(15),
                &cfg,
                false,
            )
            .await
            .unwrap();
        assert_eq!(tick.state, ScreenSenseRunState::Paused);
        let during_pause = vision_state.current_focus_snapshot().await.unwrap();
        assert!(during_pause.app_name.is_empty());
        assert!(during_pause.window_title.is_empty());
        assert_eq!(during_pause.idle_sec, 0);
        assert!(!during_pause.is_fullscreen);
        assert_eq!(during_pause.focus_score, 0);
        assert!(!during_pause.stuck_signal);
        assert!(!during_pause.active_ambra_doc_excluded);
    }
}
