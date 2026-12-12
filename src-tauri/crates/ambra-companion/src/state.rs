use std::sync::Arc;

use ambra_core::config::RelationMode;
use ambra_core::dto::{CompanionStateDto, PersonaDimension};
use ambra_core::{AmbraError, FocusSnapshot, ScreenStateReader};
use ambra_db::repos::companion_repo::CompanionStateUpdate;
use ambra_db::repos::CompanionRepo;
use ambra_memory::MemoryEngine;
use chrono::Utc;

use crate::mood::{
    apply_mood_delta_with_damping, decay_mood_toward_baseline, elapsed_hours_since, MoodSnapshot,
    MOOD_DAMPING_FACTOR,
};

/// Runtime coordinator for companion flow-protection (`ScreenStateReader`)
/// and mood/state transitions shared by W6a & W6b (`ProactivePulseEngine`).
pub struct CompanionRuntime {
    screen_reader: Arc<dyn ScreenStateReader>,
}

impl CompanionRuntime {
    pub fn new(screen_reader: Arc<dyn ScreenStateReader>) -> Self {
        Self { screen_reader }
    }

    pub fn active_memory_dimensions() -> [PersonaDimension; 5] {
        MemoryEngine::<ambra_ai::MockAiClient>::supported_dimensions()
    }

    pub async fn current_focus_snapshot(&self) -> Result<FocusSnapshot, AmbraError> {
        self.screen_reader.current_focus_snapshot().await
    }

    pub async fn is_flow_protected(&self) -> Result<bool, AmbraError> {
        let snap = self.screen_reader.current_focus_snapshot().await?;
        Ok(snap.focus_score >= 75 && !snap.stuck_signal)
    }

    /// Reads the persisted companion state and decays its mood toward `(0.15, 0.25)`
    /// according to elapsed hours since `updated_at` without mutating DB unless changed significantly.
    pub async fn load_decayed_state(
        &self,
        repo: &CompanionRepo,
    ) -> Result<CompanionStateDto, AmbraError> {
        let mut state = repo.get_state().await?;
        let elapsed = elapsed_hours_since(Some(&state.updated_at), Utc::now());
        if elapsed > 0.01 {
            let decayed = decay_mood_toward_baseline(&MoodSnapshot::from(&state), elapsed);
            state.mood_valence = decayed.valence;
            state.mood_arousal = decayed.arousal;
            state.mood_label = decayed.label;
            state.mood_reason = decayed.reason;
        }
        Ok(state)
    }

    /// Applies a pre-damped `MoodSnapshot` update and updates `last_user_interaction_at` in SQLite.
    pub async fn commit_turn_mood_update(
        &self,
        repo: &CompanionRepo,
        current_mood: &MoodSnapshot,
        delta_v: f64,
        delta_a: f64,
        label: impl Into<String>,
        reason: impl Into<String>,
    ) -> Result<CompanionStateDto, AmbraError> {
        self.commit_turn_state_update(
            repo,
            current_mood,
            delta_v,
            delta_a,
            MOOD_DAMPING_FACTOR,
            label,
            reason,
            0.0,
            0.0,
        )
        .await
    }

    /// Applies mode-damped mood update plus gradual relationship growth (`familiarity`, `trust`).
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_turn_state_update(
        &self,
        repo: &CompanionRepo,
        current_mood: &MoodSnapshot,
        delta_v: f64,
        delta_a: f64,
        damping: f64,
        label: impl Into<String>,
        reason: impl Into<String>,
        delta_familiarity: f64,
        delta_trust: f64,
    ) -> Result<CompanionStateDto, AmbraError> {
        let existing = repo.get_state().await?;
        let next =
            apply_mood_delta_with_damping(current_mood, delta_v, delta_a, damping, label, reason);
        let now = Utc::now().to_rfc3339();
        let next_fam = (existing.familiarity_score + delta_familiarity).clamp(0.0, 100.0);
        let next_trust = (existing.trust_score + delta_trust).clamp(0.0, 100.0);
        repo.update_state(CompanionStateUpdate {
            relation_mode: None,
            mood_valence: Some(next.valence),
            mood_arousal: Some(next.arousal),
            mood_label: Some(next.label),
            mood_reason: Some(next.reason),
            last_user_interaction_at: Some(now),
            familiarity_score: Some(next_fam),
            trust_score: Some(next_trust),
            ..Default::default()
        })
        .await
    }

    pub async fn set_relation_mode(
        &self,
        repo: &CompanionRepo,
        relation_mode: RelationMode,
    ) -> Result<CompanionStateDto, AmbraError> {
        repo.update_state(CompanionStateUpdate {
            relation_mode: Some(relation_mode),
            ..Default::default()
        })
        .await
    }
}
