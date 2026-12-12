use std::sync::Arc;

use ambra_ai::MockAiClient;
use ambra_core::dto::PersonaDimension;
use ambra_core::{AmbraError, ScreenStateReader};
use ambra_memory::MemoryEngine;

pub struct CompanionRuntime {
    screen_reader: Arc<dyn ScreenStateReader>,
}

impl CompanionRuntime {
    pub fn new(screen_reader: Arc<dyn ScreenStateReader>) -> Self {
        Self { screen_reader }
    }

    pub fn active_memory_dimensions() -> [PersonaDimension; 5] {
        MemoryEngine::<MockAiClient>::supported_dimensions()
    }

    pub async fn is_flow_protected(&self) -> Result<bool, AmbraError> {
        let snap = self.screen_reader.current_focus_snapshot().await?;
        Ok(snap.focus_score >= 75 && !snap.stuck_signal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_core::FocusSnapshot;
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
