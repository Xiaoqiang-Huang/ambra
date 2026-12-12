use ambra_core::{AiSlotConfig, AmbraError};
use async_trait::async_trait;

#[async_trait]
pub trait AiClient: Send + Sync {
    async fn complete_text(&self, slot: &AiSlotConfig, prompt: &str) -> Result<String, AmbraError>;
}

#[derive(Debug, Default, Clone)]
pub struct MockAiClient {
    pub canned_reply: String,
}

#[async_trait]
impl AiClient for MockAiClient {
    async fn complete_text(
        &self,
        slot: &AiSlotConfig,
        _prompt: &str,
    ) -> Result<String, AmbraError> {
        if !slot.enabled {
            return Err(AmbraError::AiProvider("AI slot is disabled".to_string()));
        }
        Ok(self.canned_reply.clone())
    }
}

#[derive(Debug, Clone)]
pub struct HttpAiClient {
    client: reqwest::Client,
}

impl HttpAiClient {
    pub fn new() -> Result<Self, AmbraError> {
        let client = reqwest::Client::builder()
            .build()
            .map_err(|e| AmbraError::AiProvider(format!("Failed to build HTTP client: {e}")))?;
        Ok(Self { client })
    }

    pub fn inner(&self) -> &reqwest::Client {
        &self.client
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_core::AiProviderKind;

    #[tokio::test]
    async fn mock_ai_client_checks_slot_enabled() {
        let client = MockAiClient {
            canned_reply: "ok".to_string(),
        };
        let disabled = AiSlotConfig::default();
        assert!(matches!(
            client.complete_text(&disabled, "hi").await,
            Err(AmbraError::AiProvider(_))
        ));

        let enabled = AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5:7b".to_string(),
            enabled: true,
        };
        assert_eq!(client.complete_text(&enabled, "hi").await.unwrap(), "ok");
        assert!(HttpAiClient::new().is_ok());
    }
}
