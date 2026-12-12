pub mod blackboard;
pub mod cadence;
pub mod council;
pub mod loops;
pub mod mood;
pub mod pi_tools;
pub mod policy;
pub mod proactive;
pub mod prompts;
pub mod rumination;
pub mod safety;
pub mod state;

pub use blackboard::{
    BlackboardContribution, BlackboardEvidenceItem, EvidenceSourceKind, InnerMindBlackboard,
    UserInterjection,
};
pub use cadence::{
    parse_structured_turn_output, recommended_bubble_delay_ms, recommended_bubble_delay_ms_for,
    split_into_bubbles, strip_markdown_code_fences, MoodShiftDraft, OpenLoopDraft,
    StructuredTurnOutput,
};
pub use council::{
    CompanionOrchestrator, CompanionTurnInput, CompanionTurnOutcome, FastPathDecision,
    FastPathRouter, FAST_PATH_MAX_TOKENS,
};
pub use loops::{
    create_loops_from_drafts, list_and_expire_loops, parse_open_loop_status_filter,
    resolve_open_loop,
};
pub use mood::{
    apply_mood_delta, apply_mood_delta_with_damping, decay_mood_toward_baseline,
    elapsed_hours_since, MoodSnapshot, BASELINE_AROUSAL, BASELINE_VALENCE, MOOD_DAMPING_FACTOR,
    MOOD_DECAY_RATE_PER_HOUR,
};
pub use pi_tools::{
    build_ambra_pi_tools, AmbraPiPrivacyHooks, AmbraPiToolSideEffects, PetExpressPayload,
};
pub use policy::{
    compute_turn_growth, detect_user_affect, format_temporal_context, period_of_day_zh, ModePolicy,
    UserAffect, UserAffectSignal,
};
pub use proactive::{
    is_in_quiet_hours, parse_hh_mm, ProactivePulseEngine, ProactivePulseOptions, PulseDecision,
    PulseSuppressionReason, FLOW_PROTECTION_FOCUS_THRESHOLD, PROACTIVE_TRIGGER_THRESHOLD,
};
pub use prompts::{
    build_companion_system_prompt, build_fast_path_system_prompt, build_roundtable_role_prompt,
    inner_mind_role_label, relation_mode_label, sanitize_citations, sanitize_inline_citations,
    sanitize_turn_output, strip_sycophancy_prefix,
};
pub use rumination::{
    IdleConsolidationEngine, IdleConsolidationOutcome, NightRuminationEngine, RuminationOutcome,
};
pub use safety::{evaluate_safety_guardrails, SafetyIntervention};
pub use state::CompanionRuntime;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use ambra_core::{AmbraError, FocusSnapshot, ScreenStateReader};
    use async_trait::async_trait;

    struct StubReader(FocusSnapshot);

    #[async_trait]
    impl ScreenStateReader for StubReader {
        async fn current_focus_snapshot(&self) -> Result<FocusSnapshot, AmbraError> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    async fn companion_respects_flow_protection_via_screen_state_reader() {
        assert_eq!(CompanionRuntime::active_memory_dimensions().len(), 5);
        let flow = CompanionRuntime::new(Arc::new(StubReader(FocusSnapshot {
            focus_score: 80,
            stuck_signal: false,
            ..Default::default()
        })));
        assert!(flow.is_flow_protected().await.unwrap());

        let stuck = CompanionRuntime::new(Arc::new(StubReader(FocusSnapshot {
            focus_score: 80,
            stuck_signal: true,
            ..Default::default()
        })));
        assert!(!stuck.is_flow_protected().await.unwrap());
    }
}
