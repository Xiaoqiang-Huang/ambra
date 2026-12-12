use ambra_core::dto::CompanionStateDto;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const BASELINE_VALENCE: f64 = 0.15;
pub const BASELINE_AROUSAL: f64 = 0.25;
pub const MOOD_DAMPING_FACTOR: f64 = 0.35;
pub const MOOD_DECAY_RATE_PER_HOUR: f64 = 0.15;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoodSnapshot {
    pub valence: f64,
    pub arousal: f64,
    pub label: String,
    pub reason: String,
}

impl Default for MoodSnapshot {
    fn default() -> Self {
        Self {
            valence: BASELINE_VALENCE,
            arousal: BASELINE_AROUSAL,
            label: "calm".to_string(),
            reason: String::new(),
        }
    }
}

impl From<&CompanionStateDto> for MoodSnapshot {
    fn from(state: &CompanionStateDto) -> Self {
        Self {
            valence: sanitize_valence(state.mood_valence),
            arousal: sanitize_arousal(state.mood_arousal),
            label: if state.mood_label.trim().is_empty() {
                "calm".to_string()
            } else {
                state.mood_label.clone()
            },
            reason: state.mood_reason.clone(),
        }
    }
}

pub fn sanitize_valence(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        BASELINE_VALENCE
    }
}

pub fn sanitize_arousal(a: f64) -> f64 {
    if a.is_finite() {
        a.clamp(0.0, 1.0)
    } else {
        BASELINE_AROUSAL
    }
}

fn sanitize_delta(delta: f64) -> f64 {
    if delta.is_finite() {
        delta
    } else {
        0.0
    }
}

/// Applies a damped mood shift with the default damping factor (`0.35`):
/// `v_new = clamp(v_old + 0.35 * delta_v, -1.0, 1.0)`
/// `a_new = clamp(a_old + 0.35 * delta_a,  0.0, 1.0)`
pub fn apply_mood_delta(
    current: &MoodSnapshot,
    delta_v: f64,
    delta_a: f64,
    label: impl Into<String>,
    reason: impl Into<String>,
) -> MoodSnapshot {
    apply_mood_delta_with_damping(
        current,
        delta_v,
        delta_a,
        MOOD_DAMPING_FACTOR,
        label,
        reason,
    )
}

/// Applies a damped mood shift using a mode-specific damping factor (e.g. Twin 0.20,
/// Companion 0.35, Intimate 0.50).
pub fn apply_mood_delta_with_damping(
    current: &MoodSnapshot,
    delta_v: f64,
    delta_a: f64,
    damping: f64,
    label: impl Into<String>,
    reason: impl Into<String>,
) -> MoodSnapshot {
    let cur_v = sanitize_valence(current.valence);
    let cur_a = sanitize_arousal(current.arousal);
    let dv = sanitize_delta(delta_v);
    let da = sanitize_delta(delta_a);
    let k = if damping.is_finite() {
        damping.clamp(0.05, 1.0)
    } else {
        MOOD_DAMPING_FACTOR
    };

    let next_v = (cur_v + k * dv).clamp(-1.0, 1.0);
    let next_a = (cur_a + k * da).clamp(0.0, 1.0);

    let raw_label = label.into();
    let next_label = if raw_label.trim().is_empty() {
        current.label.clone()
    } else {
        raw_label.trim().to_string()
    };

    let raw_reason = reason.into();
    let next_reason = if raw_reason.trim().is_empty() {
        current.reason.clone()
    } else {
        raw_reason.trim().to_string()
    };

    MoodSnapshot {
        valence: next_v,
        arousal: next_a,
        label: next_label,
        reason: next_reason,
    }
}

/// Decays mood exponentially toward baseline `(0.15, 0.25)` with rate `0.15 / hour`:
/// `v(t) = 0.15 + (v_0 - 0.15) * exp(-0.15 * elapsed_hours)`
/// `a(t) = 0.25 + (a_0 - 0.25) * exp(-0.15 * elapsed_hours)`
/// Once decayed near baseline after sufficient time, normalizes stale `label` and `reason`
/// back to `"calm"` so displayed emotion stays coherent with numeric values (B4).
pub fn decay_mood_toward_baseline(current: &MoodSnapshot, elapsed_hours: f64) -> MoodSnapshot {
    let cur_v = sanitize_valence(current.valence);
    let cur_a = sanitize_arousal(current.arousal);
    let dt = if elapsed_hours.is_finite() {
        elapsed_hours.max(0.0)
    } else {
        0.0
    };

    let factor = (-MOOD_DECAY_RATE_PER_HOUR * dt).exp();
    let next_v = (BASELINE_VALENCE + (cur_v - BASELINE_VALENCE) * factor).clamp(-1.0, 1.0);
    let next_a = (BASELINE_AROUSAL + (cur_a - BASELINE_AROUSAL) * factor).clamp(0.0, 1.0);

    let dist_from_baseline = (next_v - BASELINE_VALENCE).hypot(next_a - BASELINE_AROUSAL);
    let settled_to_baseline = dt > 0.5 && dist_from_baseline < 0.08;

    MoodSnapshot {
        valence: next_v,
        arousal: next_a,
        label: if settled_to_baseline {
            "calm".to_string()
        } else {
            current.label.clone()
        },
        reason: if settled_to_baseline {
            String::new()
        } else {
            current.reason.clone()
        },
    }
}

pub fn elapsed_hours_since(timestamp_rfc3339: Option<&str>, now: DateTime<Utc>) -> f64 {
    let Some(raw) = timestamp_rfc3339.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0.0;
    };
    let Ok(parsed) = DateTime::parse_from_rfc3339(raw) else {
        return 0.0;
    };
    let secs = (now - parsed.with_timezone(&Utc)).num_milliseconds() as f64 / 1000.0;
    if secs.is_finite() && secs > 0.0 {
        secs / 3600.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_mood_delta_uses_035_damping_and_clamps_bounds() {
        let base = MoodSnapshot::default();
        let shifted = apply_mood_delta(&base, 0.4, 0.2, "warm", "shared insight");
        assert!((shifted.valence - (0.15 + 0.35 * 0.4)).abs() < 1e-9);
        assert!((shifted.arousal - (0.25 + 0.35 * 0.2)).abs() < 1e-9);
        assert_eq!(shifted.label, "warm");
        assert_eq!(shifted.reason, "shared insight");

        // Extreme negative / positive deltas clamp cleanly
        let high = apply_mood_delta(&shifted, 10.0, 10.0, "excited", "");
        assert_eq!(high.valence, 1.0);
        assert_eq!(high.arousal, 1.0);
        assert_eq!(high.reason, "shared insight");

        let low = apply_mood_delta(&MoodSnapshot::default(), -10.0, -10.0, "", "quiet");
        assert_eq!(low.valence, -1.0);
        assert_eq!(low.arousal, 0.0);
        assert_eq!(low.label, "calm");
    }

    #[test]
    fn decay_mood_toward_baseline_follows_exponential_curve() {
        let excited = MoodSnapshot {
            valence: 0.85,
            arousal: 0.90,
            label: "energized".to_string(),
            reason: "breakthrough".to_string(),
        };

        let zero_dt = decay_mood_toward_baseline(&excited, 0.0);
        assert!((zero_dt.valence - 0.85).abs() < 1e-9);
        assert!((zero_dt.arousal - 0.90).abs() < 1e-9);

        let after_5h = decay_mood_toward_baseline(&excited, 5.0);
        let expected_v = 0.15 + (0.85 - 0.15) * (-0.15_f64 * 5.0).exp();
        let expected_a = 0.25 + (0.90 - 0.25) * (-0.15_f64 * 5.0).exp();
        assert!((after_5h.valence - expected_v).abs() < 1e-9);
        assert!((after_5h.arousal - expected_a).abs() < 1e-9);

        let long_decay = decay_mood_toward_baseline(&excited, 200.0);
        assert!((long_decay.valence - BASELINE_VALENCE).abs() < 1e-6);
        assert!((long_decay.arousal - BASELINE_AROUSAL).abs() < 1e-6);
        assert_eq!(long_decay.label, "calm");
        assert!(long_decay.reason.is_empty());
    }

    #[test]
    fn elapsed_hours_handles_invalid_and_future_timestamps() {
        let now = Utc::now();
        assert_eq!(elapsed_hours_since(None, now), 0.0);
        assert_eq!(elapsed_hours_since(Some("not-a-timestamp"), now), 0.0);

        let two_hours_ago = (now - chrono::Duration::hours(2)).to_rfc3339();
        let hrs = elapsed_hours_since(Some(&two_hours_ago), now);
        assert!((hrs - 2.0).abs() < 1e-3);

        let future = (now + chrono::Duration::hours(1)).to_rfc3339();
        assert_eq!(elapsed_hours_since(Some(&future), now), 0.0);
    }
}
