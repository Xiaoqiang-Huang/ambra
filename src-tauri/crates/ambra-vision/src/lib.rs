use ambra_ai::AiClient;
use ambra_core::{AmbraError, FocusSnapshot, ScreenStateReader};
use ambra_db::DbHandle;
use ambra_vault::VaultHandle;
use async_trait::async_trait;

#[derive(Debug, Default, Clone)]
pub struct VisionStateService {
    snapshot: FocusSnapshot,
}

impl VisionStateService {
    pub fn with_snapshot(snapshot: FocusSnapshot) -> Self {
        Self { snapshot }
    }
}

pub struct VisionPipelineContext<C: AiClient> {
    pub db: DbHandle,
    pub vault: VaultHandle,
    pub ai: C,
}

#[async_trait]
impl ScreenStateReader for VisionStateService {
    async fn current_focus_snapshot(&self) -> Result<FocusSnapshot, AmbraError> {
        Ok(self.snapshot.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
