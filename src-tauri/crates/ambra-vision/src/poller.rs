use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use ambra_core::config::{ScreenSenseConfig, ScreenStorageMode};
use ambra_core::dto::ScreenSenseRunState;
use ambra_core::AmbraError;
use chrono::{DateTime, Utc};

use crate::privacy::{PrivacyDecision, ScreenPrivacyFilter};

pub const L1_FOCUS_DWELL_SECS: i64 = 15;
pub const L1_SAME_WINDOW_INTERVAL_SECS: i64 = 90;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActiveWindowSnapshot {
    pub app_name: String,
    pub window_title: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub idle_sec: u32,
    pub is_fullscreen: bool,
}

pub trait WindowSource: Send + Sync {
    fn poll_active_window(&self) -> Result<ActiveWindowSnapshot, AmbraError>;
}

#[derive(Debug, Default, Clone)]
pub struct OsWindowSource;

impl OsWindowSource {
    pub fn new() -> Self {
        Self
    }
}

impl WindowSource for OsWindowSource {
    fn poll_active_window(&self) -> Result<ActiveWindowSnapshot, AmbraError> {
        let win = active_win_pos_rs::get_active_window().map_err(|_| {
            AmbraError::ScreenCaptureUnavailable("Active foreground window unavailable".to_string())
        })?;

        let app_name = if !win.app_name.trim().is_empty() {
            win.app_name.trim().to_string()
        } else {
            win.process_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string()
        };

        let x = win.position.x.round() as i32;
        let y = win.position.y.round() as i32;
        let width = win.position.width.round().max(0.0) as i32;
        let height = win.position.height.round().max(0.0) as i32;
        let idle_sec = os_idle_seconds();
        let is_fullscreen = detect_fullscreen(x, y, width, height);

        Ok(ActiveWindowSnapshot {
            app_name,
            window_title: win.title,
            x,
            y,
            width,
            height,
            idle_sec,
            is_fullscreen,
        })
    }
}

#[cfg(target_os = "windows")]
pub fn os_idle_seconds() -> u32 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let ok = unsafe { GetLastInputInfo(&mut info) };
    if ok == 0 {
        return 0;
    }
    let now_ticks = unsafe { GetTickCount() };
    now_ticks.wrapping_sub(info.dwTime) / 1000
}

#[cfg(not(target_os = "windows"))]
pub fn os_idle_seconds() -> u32 {
    0
}

fn detect_fullscreen(x: i32, y: i32, width: i32, height: i32) -> bool {
    if width <= 0 || height <= 0 {
        return false;
    }
    let Ok(monitors) = xcap::Monitor::all() else {
        return false;
    };
    let cx = x.saturating_add(width / 2);
    let cy = y.saturating_add(height / 2);

    monitors.into_iter().any(|m| {
        let mw = m.width() as i32;
        let mh = m.height() as i32;
        if mw <= 0 || mh <= 0 {
            return false;
        }
        let mx = m.x();
        let my = m.y();
        let contains_center =
            cx >= mx && cx < mx.saturating_add(mw) && cy >= my && cy < my.saturating_add(mh);
        contains_center
            && (x - mx).abs() <= 2
            && (y - my).abs() <= 2
            && width >= mw - 2
            && height >= mh - 2
    })
}

#[derive(Debug, Default)]
struct MockWindowState {
    default_snapshot: ActiveWindowSnapshot,
    queued: VecDeque<Result<ActiveWindowSnapshot, AmbraError>>,
    poll_calls: usize,
}

#[derive(Debug, Clone, Default)]
pub struct MockWindowSource {
    state: Arc<Mutex<MockWindowState>>,
}

impl MockWindowSource {
    pub fn new(default_snapshot: ActiveWindowSnapshot) -> Self {
        Self {
            state: Arc::new(Mutex::new(MockWindowState {
                default_snapshot,
                ..Default::default()
            })),
        }
    }

    pub fn set_snapshot(&self, snapshot: ActiveWindowSnapshot) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.default_snapshot = snapshot;
    }

    pub fn enqueue(&self, item: Result<ActiveWindowSnapshot, AmbraError>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.queued.push_back(item);
    }

    pub fn poll_calls(&self) -> usize {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.poll_calls
    }
}

impl WindowSource for MockWindowSource {
    fn poll_active_window(&self) -> Result<ActiveWindowSnapshot, AmbraError> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.poll_calls += 1;
        if let Some(next) = guard.queued.pop_front() {
            return next;
        }
        Ok(guard.default_snapshot.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct L0TickOutcome {
    pub state: ScreenSenseRunState,
    pub privacy_decision: PrivacyDecision,
    pub should_capture_l1: bool,
    pub is_afk_or_fullscreen: bool,
    pub focus_score: u8,
    pub stuck_signal: bool,
}

#[derive(Debug, Clone, Default)]
pub struct L0BatchAccumulator {
    pub active_duration_sec: u32,
    pub app_dwell_sec: HashMap<String, u32>,
    pub observed_titles: Vec<String>,
    pub window_switches: u32,
}

impl L0BatchAccumulator {
    pub fn sorted_apps(&self) -> Vec<(String, u32)> {
        let mut pairs: Vec<(String, u32)> = self
            .app_dwell_sec
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        pairs
    }
}

#[derive(Debug, Clone, Default)]
pub struct L0Poller {
    current_focus_key: Option<(String, String)>,
    prev_focus_key: Option<(String, String)>,
    focused_since: Option<DateTime<Utc>>,
    last_capture_at: Option<DateTime<Utc>>,
    last_tick_at: Option<DateTime<Utc>>,
    rapid_ping_pong_count: u32,
    batch: L0BatchAccumulator,
}

impl L0Poller {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tick(
        &mut self,
        now: DateTime<Utc>,
        snapshot: &ActiveWindowSnapshot,
        active_ambra_doc_excluded: bool,
        privacy: &ScreenPrivacyFilter,
        config: &ScreenSenseConfig,
    ) -> L0TickOutcome {
        let delta_sec = self
            .last_tick_at
            .map(|prev| {
                (now - prev)
                    .num_seconds()
                    .clamp(1, i64::from(config.poll_interval_sec.max(1)) * 3) as u32
            })
            .unwrap_or_else(|| u32::from(config.poll_interval_sec.max(1)));
        self.last_tick_at = Some(now);

        // 1. 3-tier pre-capture privacy check ALWAYS runs first.
        let privacy_decision = privacy.evaluate(
            &snapshot.app_name,
            &snapshot.window_title,
            active_ambra_doc_excluded,
        );
        if privacy_decision.is_blocked() {
            self.reset_focus_streak();
            return L0TickOutcome {
                state: ScreenSenseRunState::PrivacyBlocked,
                privacy_decision,
                should_capture_l1: false,
                is_afk_or_fullscreen: false,
                focus_score: self.compute_focus_score(),
                stuck_signal: self.is_stuck(),
            };
        }

        // 2. AFK & fullscreen rule: skip L1 capture.
        let is_afk = snapshot.idle_sec >= config.afk_threshold_sec;
        if is_afk || snapshot.is_fullscreen {
            self.reset_focus_streak();
            return L0TickOutcome {
                state: if is_afk {
                    ScreenSenseRunState::Afk
                } else {
                    ScreenSenseRunState::Active
                },
                privacy_decision,
                should_capture_l1: false,
                is_afk_or_fullscreen: true,
                focus_score: self.compute_focus_score(),
                stuck_signal: self.is_stuck(),
            };
        }

        // 3. Accumulate non-blocked active dwell & non-sensitive titles.
        self.batch.active_duration_sec = self.batch.active_duration_sec.saturating_add(delta_sec);
        if !snapshot.app_name.trim().is_empty() {
            *self
                .batch
                .app_dwell_sec
                .entry(snapshot.app_name.trim().to_string())
                .or_insert(0) += delta_sec;
        }
        let title_trimmed = snapshot.window_title.trim();
        if !title_trimmed.is_empty()
            && self.batch.observed_titles.last().map(String::as_str) != Some(title_trimmed)
            && self.batch.observed_titles.len() < 30
        {
            self.batch.observed_titles.push(title_trimmed.to_string());
        }

        // 4. Focus streak & L1 trigger check (15s after switch or 90s on same window).
        let key = (
            snapshot.app_name.trim().to_string(),
            title_trimmed.to_string(),
        );
        if self.current_focus_key.as_ref() != Some(&key) {
            if self.current_focus_key.is_some() {
                self.batch.window_switches = self.batch.window_switches.saturating_add(1);
            }
            if self.prev_focus_key.as_ref() == Some(&key) {
                self.rapid_ping_pong_count = self.rapid_ping_pong_count.saturating_add(1);
            } else {
                self.rapid_ping_pong_count = self.rapid_ping_pong_count.saturating_sub(1);
            }
            self.prev_focus_key = self.current_focus_key.take();
            self.current_focus_key = Some(key);
            self.focused_since = Some(now);
            self.last_capture_at = None;
        }

        let focused_secs = self
            .focused_since
            .map(|t| (now - t).num_seconds())
            .unwrap_or(0);
        let since_last_capture = self
            .last_capture_at
            .map(|t| (now - t).num_seconds())
            .unwrap_or(i64::MAX);

        let should_capture_l1 = config.storage_mode != ScreenStorageMode::MetadataOnly
            && ((self.last_capture_at.is_none() && focused_secs >= L1_FOCUS_DWELL_SECS)
                || (self.last_capture_at.is_some()
                    && since_last_capture >= L1_SAME_WINDOW_INTERVAL_SECS));

        L0TickOutcome {
            state: ScreenSenseRunState::Active,
            privacy_decision,
            should_capture_l1,
            is_afk_or_fullscreen: false,
            focus_score: self.compute_focus_score(),
            stuck_signal: self.is_stuck(),
        }
    }

    pub fn mark_l1_captured(&mut self, now: DateTime<Utc>) {
        self.last_capture_at = Some(now);
    }

    pub fn batch(&self) -> &L0BatchAccumulator {
        &self.batch
    }

    pub fn take_batch(&mut self) -> L0BatchAccumulator {
        self.rapid_ping_pong_count = 0;
        std::mem::take(&mut self.batch)
    }

    pub fn compute_focus_score(&self) -> u8 {
        if self.batch.active_duration_sec == 0 {
            return 0;
        }
        let dominant_dwell = self
            .batch
            .app_dwell_sec
            .values()
            .copied()
            .max()
            .unwrap_or(0);
        let dominance_ratio =
            (f64::from(dominant_dwell) / f64::from(self.batch.active_duration_sec.max(1))) * 80.0;
        let switch_penalty = f64::from(self.batch.window_switches.min(15)) * 2.0;
        let base = 25.0 + dominance_ratio - switch_penalty;
        base.round().clamp(0.0, 100.0) as u8
    }

    pub fn is_stuck(&self) -> bool {
        self.rapid_ping_pong_count >= 6
    }

    fn reset_focus_streak(&mut self) {
        self.current_focus_key = None;
        self.focused_since = None;
        self.last_capture_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn afk_and_fullscreen_skip_l1_and_do_not_accumulate_active_time() {
        let mut poller = L0Poller::new();
        let privacy = ScreenPrivacyFilter::default();
        let cfg = ScreenSenseConfig::default();
        let t0 = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();

        let afk_snap = ActiveWindowSnapshot {
            app_name: "Code.exe".to_string(),
            window_title: "lib.rs".to_string(),
            idle_sec: 120,
            is_fullscreen: false,
            ..Default::default()
        };
        let out_afk = poller.tick(t0, &afk_snap, false, &privacy, &cfg);
        assert_eq!(out_afk.state, ScreenSenseRunState::Afk);
        assert!(out_afk.is_afk_or_fullscreen);
        assert!(!out_afk.should_capture_l1);
        assert_eq!(poller.batch().active_duration_sec, 0);

        let fs_snap = ActiveWindowSnapshot {
            app_name: "vlc.exe".to_string(),
            window_title: "Movie".to_string(),
            idle_sec: 5,
            is_fullscreen: true,
            ..Default::default()
        };
        let out_fs = poller.tick(
            t0 + chrono::Duration::seconds(4),
            &fs_snap,
            false,
            &privacy,
            &cfg,
        );
        assert!(out_fs.is_afk_or_fullscreen);
        assert!(!out_fs.should_capture_l1);
        assert_eq!(poller.batch().active_duration_sec, 0);
    }

    #[test]
    fn triggers_l1_after_15s_focus_and_every_90s_thereafter() {
        let mut poller = L0Poller::new();
        let privacy = ScreenPrivacyFilter::default();
        let cfg = ScreenSenseConfig::default();
        let t0 = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        let snap = ActiveWindowSnapshot {
            app_name: "Code.exe".to_string(),
            window_title: "ambra-vision".to_string(),
            width: 1200,
            height: 800,
            ..Default::default()
        };

        assert!(
            !poller
                .tick(t0, &snap, false, &privacy, &cfg)
                .should_capture_l1
        );
        assert!(
            !poller
                .tick(
                    t0 + chrono::Duration::seconds(12),
                    &snap,
                    false,
                    &privacy,
                    &cfg
                )
                .should_capture_l1
        );
        let at_16 = poller.tick(
            t0 + chrono::Duration::seconds(16),
            &snap,
            false,
            &privacy,
            &cfg,
        );
        assert!(at_16.should_capture_l1);
        poller.mark_l1_captured(t0 + chrono::Duration::seconds(16));

        assert!(
            !poller
                .tick(
                    t0 + chrono::Duration::seconds(60),
                    &snap,
                    false,
                    &privacy,
                    &cfg
                )
                .should_capture_l1
        );
        assert!(
            poller
                .tick(
                    t0 + chrono::Duration::seconds(106),
                    &snap,
                    false,
                    &privacy,
                    &cfg
                )
                .should_capture_l1
        );
    }
}
