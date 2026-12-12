use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError};
use async_trait::async_trait;
use sha2::{Digest, Sha256};

use crate::client::{
    AiClient, AiToolCall, ChatCompletionRequest, ChatCompletionResponse, ConnectionTestResult,
    OllamaModelInfo,
};

pub const DEFAULT_MOCK_EMBEDDING_DIM: usize = 64;

#[derive(Debug, Default, Clone)]
pub struct MockCallCounts {
    pub chat_calls: usize,
    pub stream_calls: usize,
    pub embed_calls: usize,
    pub test_connection_calls: usize,
    pub detect_ollama_calls: usize,
}

#[derive(Debug)]
struct MockAiState {
    default_reply: String,
    default_model: String,
    queued_responses: VecDeque<Result<ChatCompletionResponse, AmbraError>>,
    queued_embed_errors: VecDeque<AmbraError>,
    persistent_error: Option<AmbraError>,
    stream_chunk_chars: usize,
    embedding_dim: usize,
    ollama_models: Vec<OllamaModelInfo>,
    connection_override: Option<ConnectionTestResult>,
    counts: MockCallCounts,
    recorded_requests: Vec<ChatCompletionRequest>,
    recorded_embed_inputs: Vec<Vec<String>>,
}

impl Default for MockAiState {
    fn default() -> Self {
        Self {
            default_reply: "mock response".to_string(),
            default_model: "mock-model".to_string(),
            queued_responses: VecDeque::new(),
            queued_embed_errors: VecDeque::new(),
            persistent_error: None,
            stream_chunk_chars: 4,
            embedding_dim: DEFAULT_MOCK_EMBEDDING_DIM,
            ollama_models: vec![OllamaModelInfo {
                name: "qwen2.5:7b".to_string(),
                size_bytes: 4_700_000_000,
                modified_at: None,
                parameter_size: Some("7.6B".to_string()),
                supports_vision: false,
            }],
            connection_override: None,
            counts: MockCallCounts::default(),
            recorded_requests: Vec::new(),
            recorded_embed_inputs: Vec::new(),
        }
    }
}

/// Thread-safe deterministic mock AI client for unit and integration tests.
#[derive(Debug, Clone, Default)]
pub struct MockAiClient {
    state: Arc<Mutex<MockAiState>>,
}

impl MockAiClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_canned_reply(reply: impl Into<String>) -> Self {
        let client = Self::new();
        client.set_default_reply(reply);
        client
    }

    pub fn with_embedding_dim(dim: usize) -> Self {
        let client = Self::new();
        client.set_embedding_dim(dim);
        client
    }

    pub fn set_default_reply(&self, reply: impl Into<String>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.default_reply = reply.into();
    }

    pub fn set_default_model(&self, model: impl Into<String>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.default_model = model.into();
    }

    pub fn set_embedding_dim(&self, dim: usize) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.embedding_dim = dim;
    }

    pub fn set_stream_chunk_chars(&self, chunk_chars: usize) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.stream_chunk_chars = chunk_chars.max(1);
    }

    pub fn enqueue_reply(&self, content: impl Into<String>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let text = content.into();
        let model = guard.default_model.clone();
        guard.queued_responses.push_back(Ok(ChatCompletionResponse {
            tokens_in: 12,
            tokens_out: text.chars().count() as u32,
            content: text,
            model,
            tool_calls: Vec::new(),
            stop_reason: Some("stop".to_string()),
        }));
    }

    pub fn enqueue_tool_calls(&self, content: impl Into<String>, tool_calls: Vec<AiToolCall>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let text = content.into();
        let model = guard.default_model.clone();
        guard.queued_responses.push_back(Ok(ChatCompletionResponse {
            tokens_in: 12,
            tokens_out: (text.chars().count() + 16) as u32,
            content: text,
            model,
            tool_calls,
            stop_reason: Some("tool_calls".to_string()),
        }));
    }

    pub fn enqueue_chat_result(&self, result: Result<ChatCompletionResponse, AmbraError>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.queued_responses.push_back(result);
    }

    pub fn enqueue_chat_error(&self, err: AmbraError) {
        self.enqueue_chat_result(Err(err));
    }

    pub fn enqueue_embed_error(&self, err: AmbraError) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.queued_embed_errors.push_back(err);
    }

    pub fn set_persistent_error(&self, err: Option<AmbraError>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.persistent_error = err;
    }

    pub fn set_ollama_models(&self, models: Vec<OllamaModelInfo>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.ollama_models = models;
    }

    pub fn set_connection_override(&self, result: Option<ConnectionTestResult>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.connection_override = result;
    }

    pub fn call_counts(&self) -> MockCallCounts {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.counts.clone()
    }

    pub fn recorded_requests(&self) -> Vec<ChatCompletionRequest> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.recorded_requests.clone()
    }

    pub fn recorded_embed_inputs(&self) -> Vec<Vec<String>> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.recorded_embed_inputs.clone()
    }

    pub fn reset_history(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.counts = MockCallCounts::default();
        guard.recorded_requests.clear();
        guard.recorded_embed_inputs.clear();
    }
}

fn ensure_mock_slot_enabled(slot: &AiSlotConfig) -> Result<(), AmbraError> {
    if !slot.enabled || slot.provider == AiProviderKind::Disabled {
        return Err(AmbraError::AiProvider(
            "AI slot is disabled or unconfigured".to_string(),
        ));
    }
    Ok(())
}

/// Generates a deterministic, L2-normalized pseudo-embedding of length `dim`
/// using token & character n-gram projections seeded by SHA-256.
///
/// Texts sharing tokens/characters naturally achieve higher cosine similarity
/// than unrelated texts while remaining 100% deterministic across runs.
pub fn deterministic_embedding(text: &str, dim: usize) -> Result<Vec<f32>, AmbraError> {
    if dim == 0 {
        return Err(AmbraError::Validation(
            "Embedding dimension must be greater than 0".to_string(),
        ));
    }

    let mut vec = vec![0.0f64; dim];
    let normalized = text.trim().to_lowercase();

    let mut features: Vec<(String, f64)> = Vec::new();
    for word in normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        features.push((format!("w:{word}"), 2.0));
    }

    let chars: Vec<char> = normalized.chars().filter(|c| !c.is_whitespace()).collect();
    for window in chars.windows(2) {
        let ngram: String = window.iter().collect();
        features.push((format!("b:{ngram}"), 1.0));
    }
    if features.is_empty() {
        features.push(("__empty__".to_string(), 1.0));
    }

    let projections = dim.min(6);
    for (feature, weight) in features {
        let digest = Sha256::digest(feature.as_bytes());
        let mut seed = u64::from_le_bytes([
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        ]);
        for _ in 0..projections {
            seed = splitmix64(seed);
            let idx = (seed as usize) % dim;
            let sign = if (seed >> 63) == 0 { 1.0 } else { -1.0 };
            vec[idx] += sign * weight;
        }
    }

    let norm_sq: f64 = vec.iter().map(|v| v * v).sum();
    if norm_sq <= f64::EPSILON {
        let mut fallback = vec![0.0f32; dim];
        fallback[0] = 1.0;
        return Ok(fallback);
    }

    let norm = norm_sq.sqrt();
    Ok(vec.into_iter().map(|v| (v / norm) as f32).collect())
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[async_trait]
impl AiClient for MockAiClient {
    async fn complete_chat(
        &self,
        slot: &AiSlotConfig,
        _api_key: Option<&str>,
        req: ChatCompletionRequest,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        ensure_mock_slot_enabled(slot)?;

        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.counts.chat_calls += 1;
        guard.recorded_requests.push(req.clone());

        if let Some(err) = &guard.persistent_error {
            return Err(err.clone());
        }
        if let Some(next) = guard.queued_responses.pop_front() {
            return next;
        }

        let model = if slot.model.trim().is_empty() {
            guard.default_model.clone()
        } else {
            slot.model.clone()
        };
        let tokens_in = req
            .messages
            .iter()
            .map(|m| m.content.chars().count() as u32)
            .sum();
        let tokens_out = guard.default_reply.chars().count() as u32;

        Ok(ChatCompletionResponse {
            content: guard.default_reply.clone(),
            tokens_in,
            tokens_out,
            model,
            tool_calls: Vec::new(),
            stop_reason: Some("stop".to_string()),
        })
    }

    async fn complete_chat_stream(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        req: ChatCompletionRequest,
        on_delta: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        ensure_mock_slot_enabled(slot)?;

        let chunk_chars = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.counts.stream_calls += 1;
            guard.stream_chunk_chars
        };

        let response = self.complete_chat(slot, api_key, req).await?;

        let mut buf = String::new();
        for ch in response.content.chars() {
            buf.push(ch);
            if buf.chars().count() >= chunk_chars {
                let _ = on_delta.send(std::mem::take(&mut buf));
            }
        }
        if !buf.is_empty() {
            let _ = on_delta.send(buf);
        }

        Ok(response)
    }

    async fn embed(
        &self,
        slot: &AiSlotConfig,
        _api_key: Option<&str>,
        inputs: Vec<String>,
    ) -> Result<Vec<Vec<f32>>, AmbraError> {
        ensure_mock_slot_enabled(slot)?;

        let dim = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.counts.embed_calls += 1;
            guard.recorded_embed_inputs.push(inputs.clone());
            if let Some(err) = &guard.persistent_error {
                return Err(err.clone());
            }
            if let Some(err) = guard.queued_embed_errors.pop_front() {
                return Err(err);
            }
            guard.embedding_dim
        };

        inputs
            .iter()
            .map(|text| deterministic_embedding(text, dim))
            .collect()
    }

    async fn test_connection(
        &self,
        slot: &AiSlotConfig,
        _api_key: Option<&str>,
    ) -> ConnectionTestResult {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.counts.test_connection_calls += 1;

        if let Some(override_res) = &guard.connection_override {
            return override_res.clone();
        }
        if let Some(err) = &guard.persistent_error {
            return ConnectionTestResult {
                ok: false,
                latency_ms: 1,
                models: Vec::new(),
                error: Some(err.to_string()),
            };
        }
        if let Err(err) = ensure_mock_slot_enabled(slot) {
            return ConnectionTestResult {
                ok: false,
                latency_ms: 0,
                models: Vec::new(),
                error: Some(err.to_string()),
            };
        }
        let model = if slot.model.trim().is_empty() {
            guard.default_model.clone()
        } else {
            slot.model.clone()
        };
        ConnectionTestResult {
            ok: true,
            latency_ms: 1,
            models: vec![model],
            error: None,
        }
    }

    async fn detect_local_ollama(
        &self,
        _base_url: &str,
    ) -> Result<Vec<OllamaModelInfo>, AmbraError> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.counts.detect_ollama_calls += 1;

        if let Some(err) = &guard.persistent_error {
            return Err(err.clone());
        }
        Ok(guard.ollama_models.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{AiSlotKind, ChatMessageInput};

    fn enabled_slot() -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5:7b".to_string(),
            enabled: true,
        }
    }

    fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
        dot / (norm_a * norm_b)
    }

    #[tokio::test]
    async fn mock_queues_responses_streams_chunks_and_injects_failures() {
        let mock = MockAiClient::with_canned_reply("fallback");
        mock.set_stream_chunk_chars(3);
        mock.enqueue_reply("hello world");
        mock.enqueue_chat_error(AmbraError::AiProvider("injected 503".to_string()));

        let slot = enabled_slot();
        let req = ChatCompletionRequest {
            slot: AiSlotKind::Chat,
            messages: vec![ChatMessageInput::text("user", "hi")],
            temperature: None,
            max_tokens: None,
            json_mode: false,
            tools: Vec::new(),
        };

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let res = mock
            .complete_chat_stream(&slot, None, req.clone(), tx)
            .await
            .unwrap();
        assert_eq!(res.content, "hello world");

        let mut streamed = String::new();
        let mut chunks = 0;
        while let Ok(delta) = rx.try_recv() {
            streamed.push_str(&delta);
            chunks += 1;
        }
        assert_eq!(streamed, "hello world");
        assert!(chunks >= 3);

        let err = mock
            .complete_chat(&slot, None, req.clone())
            .await
            .unwrap_err();
        assert!(matches!(err, AmbraError::AiProvider(_)));

        let fallback = mock.complete_chat(&slot, None, req).await.unwrap();
        assert_eq!(fallback.content, "fallback");

        let counts = mock.call_counts();
        assert_eq!(counts.stream_calls, 1);
        assert_eq!(counts.chat_calls, 3);
    }

    #[tokio::test]
    async fn mock_deterministic_embeddings_preserve_identity_and_similarity() {
        let mock = MockAiClient::with_embedding_dim(128);
        let slot = enabled_slot();

        let vecs = mock
            .embed(
                &slot,
                None,
                vec![
                    "Rust SQLite vector memory".to_string(),
                    "Rust SQLite vector memory".to_string(),
                    "Rust SQLite hybrid search".to_string(),
                    "Strawberry banana smoothie".to_string(),
                ],
            )
            .await
            .unwrap();

        assert_eq!(vecs.len(), 4);
        for v in &vecs {
            assert_eq!(v.len(), 128);
            let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-4);
        }

        assert_eq!(vecs[0], vecs[1]);
        let sim_related = cosine_similarity(&vecs[0], &vecs[2]);
        let sim_unrelated = cosine_similarity(&vecs[0], &vecs[3]);
        assert!(
            sim_related > sim_unrelated + 0.15,
            "related={sim_related} unrelated={sim_unrelated}"
        );
    }

    #[tokio::test]
    async fn mock_rejects_disabled_slot() {
        let mock = MockAiClient::new();
        let disabled = AiSlotConfig::default();
        let req = ChatCompletionRequest {
            slot: AiSlotKind::Chat,
            messages: vec![ChatMessageInput::text("user", "hi")],
            temperature: None,
            max_tokens: None,
            json_mode: false,
            tools: Vec::new(),
        };
        assert!(matches!(
            mock.complete_chat(&disabled, None, req).await,
            Err(AmbraError::AiProvider(_))
        ));
        assert!(!mock.test_connection(&disabled, None).await.ok);
    }

    #[test]
    fn deterministic_embedding_validates_dim_and_handles_cjk() {
        assert!(matches!(
            deterministic_embedding("hello", 0),
            Err(AmbraError::Validation(_))
        ));

        let a = deterministic_embedding("琥珀 本地记忆 检索", 64).unwrap();
        let b = deterministic_embedding("琥珀 本地记忆 搜索", 64).unwrap();
        let c = deterministic_embedding("天气 预报 晴朗", 64).unwrap();
        assert!(cosine_similarity(&a, &b) > cosine_similarity(&a, &c));
    }
}
