use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use ambra_core::dto::BudgetBucket;
use ambra_core::{redact_secrets, AmbraError};
use chrono::{DateTime, Utc};

use crate::client::AiSlotKind;

pub const DEFAULT_FAILURE_THRESHOLD: u32 = 3;
pub const DEFAULT_BASE_BACKOFF_SECS: u64 = 60;
pub const DEFAULT_MAX_BACKOFF_SECS: u64 = 30 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircuitBreakerSnapshot {
    pub consecutive_failures: u32,
    pub is_open: bool,
    pub open_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

/// Exponential-backoff circuit breaker for failing LLM/VLM/Embedding endpoints.
///
/// Opens once `consecutive_failures >= 3` for `60s * 2^(failures - 3)`, capped at `30m`.
#[derive(Debug, Clone)]
pub struct CircuitBreaker {
    failure_threshold: u32,
    base_backoff_secs: u64,
    max_backoff_secs: u64,
    consecutive_failures: u32,
    open_until: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::new()
    }
}

impl CircuitBreaker {
    pub fn new() -> Self {
        Self::with_config(
            DEFAULT_FAILURE_THRESHOLD,
            DEFAULT_BASE_BACKOFF_SECS,
            DEFAULT_MAX_BACKOFF_SECS,
        )
    }

    pub fn with_config(
        failure_threshold: u32,
        base_backoff_secs: u64,
        max_backoff_secs: u64,
    ) -> Self {
        Self {
            failure_threshold: failure_threshold.max(1),
            base_backoff_secs: base_backoff_secs.max(1),
            max_backoff_secs: max_backoff_secs.max(base_backoff_secs.max(1)),
            consecutive_failures: 0,
            open_until: None,
            last_error: None,
        }
    }

    pub fn backoff_duration_for_failures(&self, consecutive_failures: u32) -> Duration {
        if consecutive_failures < self.failure_threshold {
            return Duration::ZERO;
        }
        let exp = (consecutive_failures - self.failure_threshold).min(20);
        let multiplier = 1u64 << exp;
        let secs = self
            .base_backoff_secs
            .saturating_mul(multiplier)
            .min(self.max_backoff_secs);
        Duration::from_secs(secs)
    }

    pub fn is_open(&self) -> bool {
        self.is_open_at(Utc::now())
    }

    pub fn is_open_at(&self, now: DateTime<Utc>) -> bool {
        matches!(self.open_until, Some(until) if now < until)
    }

    pub fn remaining_cooldown_at(&self, now: DateTime<Utc>) -> Option<Duration> {
        let until = self.open_until?;
        if now >= until {
            return None;
        }
        (until - now).to_std().ok()
    }

    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    pub fn open_until(&self) -> Option<DateTime<Utc>> {
        self.open_until
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn snapshot_at(&self, now: DateTime<Utc>) -> CircuitBreakerSnapshot {
        CircuitBreakerSnapshot {
            consecutive_failures: self.consecutive_failures,
            is_open: self.is_open_at(now),
            open_until: self.open_until,
            last_error: self.last_error.clone(),
        }
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.open_until = None;
        self.last_error = None;
    }

    pub fn record_failure(&mut self, error: impl Into<String>) -> Option<Duration> {
        self.record_failure_at(Utc::now(), error)
    }

    pub fn record_failure_at(
        &mut self,
        now: DateTime<Utc>,
        error: impl Into<String>,
    ) -> Option<Duration> {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.last_error = Some(redact_secrets(&error.into()));

        let backoff = self.backoff_duration_for_failures(self.consecutive_failures);
        if backoff.is_zero() {
            self.open_until = None;
            None
        } else {
            let delta = chrono::Duration::from_std(backoff)
                .unwrap_or_else(|_| chrono::Duration::seconds(self.max_backoff_secs as i64));
            self.open_until = Some(now + delta);
            Some(backoff)
        }
    }
}

/// Pure budget & per-slot circuit-breaker coordinator.
///
/// Prevents runaway retries and token/VLM spend when endpoints fail or daily caps are reached.
#[derive(Debug)]
pub struct BudgetGuard {
    failure_threshold: u32,
    base_backoff_secs: u64,
    max_backoff_secs: u64,
    breakers: Mutex<HashMap<AiSlotKind, CircuitBreaker>>,
}

impl Default for BudgetGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl BudgetGuard {
    pub fn new() -> Self {
        Self::with_config(
            DEFAULT_FAILURE_THRESHOLD,
            DEFAULT_BASE_BACKOFF_SECS,
            DEFAULT_MAX_BACKOFF_SECS,
        )
    }

    pub fn with_config(
        failure_threshold: u32,
        base_backoff_secs: u64,
        max_backoff_secs: u64,
    ) -> Self {
        Self {
            failure_threshold: failure_threshold.max(1),
            base_backoff_secs: base_backoff_secs.max(1),
            max_backoff_secs: max_backoff_secs.max(base_backoff_secs.max(1)),
            breakers: Mutex::new(HashMap::new()),
        }
    }

    pub fn check_daily_budget(
        bucket: BudgetBucket,
        calls_used: u32,
        limit: u32,
    ) -> Result<(), AmbraError> {
        if calls_used >= limit {
            return Err(AmbraError::BudgetExceeded(bucket_label(bucket).to_string()));
        }
        Ok(())
    }

    pub fn remaining_budget(calls_used: u32, limit: u32) -> u32 {
        limit.saturating_sub(calls_used)
    }

    pub fn can_execute_slot(&self, slot: AiSlotKind) -> Result<(), AmbraError> {
        self.can_execute_slot_at(slot, Utc::now())
    }

    pub fn can_execute_slot_at(
        &self,
        slot: AiSlotKind,
        now: DateTime<Utc>,
    ) -> Result<(), AmbraError> {
        let guard = self
            .breakers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(breaker) = guard.get(&slot) {
            if let Some(remaining) = breaker.remaining_cooldown_at(now) {
                return Err(AmbraError::AiProvider(format!(
                    "Circuit breaker open for {:?} slot ({}s remaining)",
                    slot,
                    remaining.as_secs().max(1)
                )));
            }
        }
        Ok(())
    }

    pub fn check_call_allowed(
        &self,
        slot: AiSlotKind,
        daily_budget: Option<(BudgetBucket, u32, u32)>,
    ) -> Result<(), AmbraError> {
        self.check_call_allowed_at(slot, daily_budget, Utc::now())
    }

    pub fn check_call_allowed_at(
        &self,
        slot: AiSlotKind,
        daily_budget: Option<(BudgetBucket, u32, u32)>,
        now: DateTime<Utc>,
    ) -> Result<(), AmbraError> {
        if let Some((bucket, used, limit)) = daily_budget {
            Self::check_daily_budget(bucket, used, limit)?;
        }
        self.can_execute_slot_at(slot, now)
    }

    pub fn record_success(&self, slot: AiSlotKind) {
        let mut guard = self
            .breakers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(breaker) = guard.get_mut(&slot) {
            breaker.record_success();
        }
    }

    pub fn record_failure(&self, slot: AiSlotKind, error: &str) -> Option<Duration> {
        self.record_failure_at(slot, Utc::now(), error)
    }

    pub fn record_failure_at(
        &self,
        slot: AiSlotKind,
        now: DateTime<Utc>,
        error: &str,
    ) -> Option<Duration> {
        let mut guard = self
            .breakers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let breaker = guard.entry(slot).or_insert_with(|| {
            CircuitBreaker::with_config(
                self.failure_threshold,
                self.base_backoff_secs,
                self.max_backoff_secs,
            )
        });
        breaker.record_failure_at(now, error)
    }

    pub fn slot_snapshot(&self, slot: AiSlotKind) -> CircuitBreakerSnapshot {
        self.slot_snapshot_at(slot, Utc::now())
    }

    pub fn slot_snapshot_at(&self, slot: AiSlotKind, now: DateTime<Utc>) -> CircuitBreakerSnapshot {
        let guard = self
            .breakers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .get(&slot)
            .map(|b| b.snapshot_at(now))
            .unwrap_or(CircuitBreakerSnapshot {
                consecutive_failures: 0,
                is_open: false,
                open_until: None,
                last_error: None,
            })
    }

    pub fn reset_slot(&self, slot: AiSlotKind) {
        let mut guard = self
            .breakers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(&slot);
    }
}

pub fn bucket_label(bucket: BudgetBucket) -> &'static str {
    match bucket {
        BudgetBucket::ScreenVlm => "screen_vlm",
        BudgetBucket::Proactive => "proactive",
        BudgetBucket::Rumination => "rumination",
        BudgetBucket::Embedding => "embedding",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circuit_breaker_exponential_backoff_and_cap() {
        let mut cb = CircuitBreaker::new();
        let t0 = Utc::now();

        // Failures 1 & 2 do not open the breaker
        assert_eq!(cb.record_failure_at(t0, "timeout 1"), None);
        assert!(!cb.is_open_at(t0));
        assert_eq!(cb.record_failure_at(t0, "timeout 2"), None);
        assert!(!cb.is_open_at(t0));

        // Failure 3 opens for 60s
        assert_eq!(
            cb.record_failure_at(t0, "timeout 3"),
            Some(Duration::from_secs(60))
        );
        assert!(cb.is_open_at(t0 + chrono::Duration::seconds(59)));
        assert!(!cb.is_open_at(t0 + chrono::Duration::seconds(60)));

        // Failure 4 -> 120s, 5 -> 240s, 6 -> 480s, 7 -> 960s, 8+ -> capped at 1800s (30m)
        assert_eq!(
            cb.record_failure_at(t0, "timeout 4"),
            Some(Duration::from_secs(120))
        );
        assert_eq!(
            cb.record_failure_at(t0, "timeout 5"),
            Some(Duration::from_secs(240))
        );
        assert_eq!(
            cb.record_failure_at(t0, "timeout 6"),
            Some(Duration::from_secs(480))
        );
        assert_eq!(
            cb.record_failure_at(t0, "timeout 7"),
            Some(Duration::from_secs(960))
        );
        assert_eq!(
            cb.record_failure_at(t0, "timeout 8"),
            Some(Duration::from_secs(1800))
        );
        assert_eq!(
            cb.record_failure_at(t0, "timeout 9"),
            Some(Duration::from_secs(1800))
        );

        // Success resets state completely
        cb.record_success();
        assert_eq!(cb.consecutive_failures(), 0);
        assert!(!cb.is_open_at(t0));
        assert_eq!(cb.open_until(), None);
        assert_eq!(cb.last_error(), None);
    }

    #[test]
    fn budget_guard_enforces_daily_cap_and_slot_breaker_independently() {
        let guard = BudgetGuard::new();
        let t0 = Utc::now();

        assert!(BudgetGuard::check_daily_budget(BudgetBucket::ScreenVlm, 39, 40).is_ok());
        assert_eq!(BudgetGuard::remaining_budget(39, 40), 1);
        assert_eq!(
            BudgetGuard::check_daily_budget(BudgetBucket::ScreenVlm, 40, 40).unwrap_err(),
            AmbraError::BudgetExceeded("screen_vlm".to_string())
        );

        // Trip Vision breaker, Chat remains open for execution
        for _ in 0..3 {
            guard.record_failure_at(AiSlotKind::Vision, t0, "502 bad gateway");
        }
        assert!(matches!(
            guard.check_call_allowed_at(
                AiSlotKind::Vision,
                Some((BudgetBucket::ScreenVlm, 1, 40)),
                t0 + chrono::Duration::seconds(10)
            ),
            Err(AmbraError::AiProvider(_))
        ));
        assert!(guard
            .check_call_allowed_at(AiSlotKind::Chat, None, t0 + chrono::Duration::seconds(10))
            .is_ok());

        // Reset restores Vision
        guard.record_success(AiSlotKind::Vision);
        assert!(!guard.slot_snapshot_at(AiSlotKind::Vision, t0).is_open);
        assert!(guard.can_execute_slot_at(AiSlotKind::Vision, t0).is_ok());
    }

    #[test]
    fn circuit_breaker_redacts_secrets_and_recovers_after_cooldown() {
        let mut cb = CircuitBreaker::new();
        let t0 = Utc::now();
        let fake_sk = format!("{}-{}{}", "sk", "proj", "1234567890abcdefghij");

        for _ in 0..3 {
            cb.record_failure_at(t0, format!("upstream rejected {fake_sk}"));
        }
        assert!(cb.is_open_at(t0));
        let err = cb.last_error().unwrap();
        assert!(!err.contains(&fake_sk));

        // After 60s cooldown expires, half-open allows probe; next failure doubles to 120s
        let t1 = t0 + chrono::Duration::seconds(60);
        assert!(!cb.is_open_at(t1));
        assert_eq!(
            cb.record_failure_at(t1, "probe failed"),
            Some(Duration::from_secs(120))
        );
        assert!(cb.is_open_at(t1 + chrono::Duration::seconds(119)));

        // Successful probe resets
        cb.record_success();
        assert_eq!(cb.consecutive_failures(), 0);
        assert!(!cb.is_open_at(t1));
    }
}
