use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ambra_core::AmbraError;
use image::RgbaImage;

use crate::poller::ActiveWindowSnapshot;

pub const VIRTUAL_MONITOR_KEYWORDS: &[&str] = &[
    "gameviewer",
    "orayidddriver",
    "virtual display",
    "virtualdisplay",
    "mirage driver",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorDescriptor {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
}

impl MonitorDescriptor {
    pub fn contains_point(&self, px: i32, py: i32) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        let max_x = i64::from(self.x) + i64::from(self.width);
        let max_y = i64::from(self.y) + i64::from(self.height);
        let x64 = i64::from(px);
        let y64 = i64::from(py);
        x64 >= i64::from(self.x) && x64 < max_x && y64 >= i64::from(self.y) && y64 < max_y
    }
}

pub fn is_virtual_or_invalid_monitor(monitor: &MonitorDescriptor) -> bool {
    if monitor.width == 0 || monitor.height == 0 {
        return true;
    }
    let name_lower = monitor.name.trim().to_lowercase();
    VIRTUAL_MONITOR_KEYWORDS
        .iter()
        .any(|kw| name_lower.contains(kw))
}

pub fn filter_physical_monitors(monitors: &[MonitorDescriptor]) -> Vec<&MonitorDescriptor> {
    monitors
        .iter()
        .filter(|m| !is_virtual_or_invalid_monitor(m))
        .collect()
}

/// Selects the physical monitor containing the active window center, falling back
/// to the primary physical monitor (or first physical monitor) when out-of-bounds.
pub fn select_target_monitor<'a>(
    monitors: &'a [MonitorDescriptor],
    active_window: &ActiveWindowSnapshot,
) -> Result<&'a MonitorDescriptor, AmbraError> {
    let physical = filter_physical_monitors(monitors);
    if physical.is_empty() {
        return Err(AmbraError::ScreenCaptureUnavailable(
            "No physical monitors available after virtual display filtering".to_string(),
        ));
    }

    if active_window.width > 0 && active_window.height > 0 {
        let cx = active_window.x.saturating_add(active_window.width / 2);
        let cy = active_window.y.saturating_add(active_window.height / 2);
        if let Some(&matched) = physical.iter().find(|m| m.contains_point(cx, cy)) {
            return Ok(matched);
        }
    }

    if let Some(&primary) = physical.iter().find(|m| m.is_primary) {
        return Ok(primary);
    }

    Ok(physical[0])
}

pub trait ScreenSource: Send + Sync {
    fn list_monitors(&self) -> Result<Vec<MonitorDescriptor>, AmbraError>;
    fn capture_monitor(&self, monitor_id: &str) -> Result<RgbaImage, AmbraError>;
}

#[derive(Debug, Default, Clone)]
pub struct OsScreenSource;

impl OsScreenSource {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenSource for OsScreenSource {
    fn list_monitors(&self) -> Result<Vec<MonitorDescriptor>, AmbraError> {
        let monitors = xcap::Monitor::all().map_err(|e| {
            AmbraError::ScreenCaptureUnavailable(format!("Failed to enumerate monitors: {e}"))
        })?;
        Ok(monitors
            .into_iter()
            .map(|m| MonitorDescriptor {
                id: m.id().to_string(),
                name: m.name().to_string(),
                x: m.x(),
                y: m.y(),
                width: m.width(),
                height: m.height(),
                is_primary: m.is_primary(),
            })
            .collect())
    }

    fn capture_monitor(&self, monitor_id: &str) -> Result<RgbaImage, AmbraError> {
        let monitors = xcap::Monitor::all().map_err(|e| {
            AmbraError::ScreenCaptureUnavailable(format!("Failed to enumerate monitors: {e}"))
        })?;
        let target = monitors
            .into_iter()
            .find(|m| m.id().to_string() == monitor_id)
            .ok_or_else(|| {
                AmbraError::ScreenCaptureUnavailable(format!("Monitor '{monitor_id}' not found"))
            })?;
        target.capture_image().map_err(|e| {
            AmbraError::ScreenCaptureUnavailable(format!(
                "Failed to capture monitor '{monitor_id}': {e}"
            ))
        })
    }
}

#[derive(Debug, Default)]
struct MockScreenState {
    monitors: Vec<MonitorDescriptor>,
    frames: HashMap<String, RgbaImage>,
    default_frame: Option<RgbaImage>,
    list_error: Option<AmbraError>,
    capture_error: Option<AmbraError>,
}

#[derive(Debug, Clone, Default)]
pub struct MockScreenSource {
    state: Arc<Mutex<MockScreenState>>,
    capture_count: Arc<AtomicUsize>,
}

impl MockScreenSource {
    pub fn new(monitors: Vec<MonitorDescriptor>, default_frame: RgbaImage) -> Self {
        Self {
            state: Arc::new(Mutex::new(MockScreenState {
                monitors,
                default_frame: Some(default_frame),
                ..Default::default()
            })),
            capture_count: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn set_monitors(&self, monitors: Vec<MonitorDescriptor>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.monitors = monitors;
    }

    pub fn set_monitor_frame(&self, monitor_id: impl Into<String>, frame: RgbaImage) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.frames.insert(monitor_id.into(), frame);
    }

    pub fn set_default_frame(&self, frame: RgbaImage) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.default_frame = Some(frame);
    }

    pub fn set_capture_error(&self, err: Option<AmbraError>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.capture_error = err;
    }

    pub fn capture_calls(&self) -> usize {
        self.capture_count.load(Ordering::SeqCst)
    }
}

impl ScreenSource for MockScreenSource {
    fn list_monitors(&self) -> Result<Vec<MonitorDescriptor>, AmbraError> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(err) = &guard.list_error {
            return Err(err.clone());
        }
        Ok(guard.monitors.clone())
    }

    fn capture_monitor(&self, monitor_id: &str) -> Result<RgbaImage, AmbraError> {
        self.capture_count.fetch_add(1, Ordering::SeqCst);
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(err) = &guard.capture_error {
            return Err(err.clone());
        }
        if let Some(frame) = guard.frames.get(monitor_id) {
            return Ok(frame.clone());
        }
        guard.default_frame.clone().ok_or_else(|| {
            AmbraError::ScreenCaptureUnavailable(format!(
                "No mock frame configured for monitor '{monitor_id}'"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_monitors() -> Vec<MonitorDescriptor> {
        vec![
            MonitorDescriptor {
                id: "v0".to_string(),
                name: "GameViewer Virtual Display Adapter".to_string(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: false,
            },
            MonitorDescriptor {
                id: "v1".to_string(),
                name: "OrayIddDriver Device".to_string(),
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: false,
            },
            MonitorDescriptor {
                id: "v2".to_string(),
                name: "ZeroSize".to_string(),
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                is_primary: false,
            },
            MonitorDescriptor {
                id: "p1".to_string(),
                name: "\\\\.\\DISPLAY1".to_string(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: true,
            },
            MonitorDescriptor {
                id: "p2".to_string(),
                name: "\\\\.\\DISPLAY2".to_string(),
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: false,
            },
        ]
    }

    #[test]
    fn filters_virtual_and_zero_monitors_and_selects_active_window_monitor() {
        let monitors = sample_monitors();
        let physical = filter_physical_monitors(&monitors);
        assert_eq!(physical.len(), 2);
        assert_eq!(physical[0].id, "p1");
        assert_eq!(physical[1].id, "p2");

        // Window on second physical monitor
        let win_on_p2 = ActiveWindowSnapshot {
            x: 2700,
            y: 100,
            width: 1000,
            height: 700,
            ..Default::default()
        };
        let picked_p2 = select_target_monitor(&monitors, &win_on_p2).unwrap();
        assert_eq!(picked_p2.id, "p2");

        // Window out-of-bounds (DPI/minimized) falls back to primary physical monitor
        let win_oob = ActiveWindowSnapshot {
            x: -32000,
            y: -32000,
            width: 160,
            height: 30,
            ..Default::default()
        };
        let fallback = select_target_monitor(&monitors, &win_oob).unwrap();
        assert_eq!(fallback.id, "p1");
    }

    #[test]
    fn returns_unavailable_when_only_virtual_monitors_exist() {
        let only_virtual = vec![
            MonitorDescriptor {
                id: "v0".to_string(),
                name: "Virtual Display".to_string(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
            },
            MonitorDescriptor {
                id: "v1".to_string(),
                name: "Empty".to_string(),
                x: 0,
                y: 0,
                width: 0,
                height: 1080,
                is_primary: false,
            },
        ];
        let win = ActiveWindowSnapshot {
            x: 100,
            y: 100,
            width: 800,
            height: 600,
            ..Default::default()
        };
        let err = select_target_monitor(&only_virtual, &win).unwrap_err();
        assert!(matches!(err, AmbraError::ScreenCaptureUnavailable(_)));
    }

    #[test]
    fn filters_mixed_case_gameviewer_and_oray_virtual_displays() {
        let monitors = vec![
            MonitorDescriptor {
                id: "gv".to_string(),
                name: "gameviewer display".to_string(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
            },
            MonitorDescriptor {
                id: "oray".to_string(),
                name: "ORAYIDDDRIVER".to_string(),
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
                is_primary: false,
            },
            MonitorDescriptor {
                id: "phys".to_string(),
                name: "DELL U2723QE".to_string(),
                x: 0,
                y: 0,
                width: 3840,
                height: 2160,
                is_primary: false,
            },
        ];
        let physical = filter_physical_monitors(&monitors);
        assert_eq!(physical.len(), 1);
        assert_eq!(physical[0].id, "phys");
    }
}
