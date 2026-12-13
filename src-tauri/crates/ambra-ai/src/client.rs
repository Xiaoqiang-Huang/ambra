use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use ambra_core::dto::{AiTestConnectionReceipt, OllamaModelInfo as CoreOllamaModelInfo};
use ambra_core::{
    is_local_ai_endpoint, redact_secrets, AiProviderKind, AiSlotConfig, AmbraError,
    PrivacyRedactionConfig, PrivacyShield, RedactionHitDto, StreamUnmasker,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ocr_blackout::{blackout_sensitive_image_base64, default_ocr_engine, OcrEngineTrait};

pub use ambra_core::AiProviderKind as AiProvider;

const DEFAULT_OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_ANTHROPIC_MAX_TOKENS: u32 = 2048;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum AiSlotKind {
    Chat,
    Background,
    Vision,
    Embedding,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiToolDeclaration {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageInput {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<AiToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ChatMessageInput {
    pub fn text(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            image_base64: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    pub fn with_image(
        role: impl Into<String>,
        content: impl Into<String>,
        image_base64: impl Into<String>,
    ) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            image_base64: Some(image_base64.into()),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    pub fn assistant_tool_calls(content: impl Into<String>, tool_calls: Vec<AiToolCall>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
            image_base64: None,
            tool_calls,
            tool_call_id: None,
            name: None,
        }
    }

    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            image_base64: None,
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatCompletionRequest {
    pub slot: AiSlotKind,
    pub messages: Vec<ChatMessageInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub json_mode: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<AiToolDeclaration>,
}

impl Default for ChatCompletionRequest {
    fn default() -> Self {
        Self {
            slot: AiSlotKind::Chat,
            messages: Vec::new(),
            temperature: None,
            max_tokens: None,
            json_mode: false,
            tools: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChatCompletionResponse {
    pub content: String,
    pub tokens_in: u32,
    pub tokens_out: u32,
    pub model: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<AiToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub models: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl From<ConnectionTestResult> for AiTestConnectionReceipt {
    fn from(value: ConnectionTestResult) -> Self {
        Self {
            ok: value.ok,
            latency_ms: value.latency_ms,
            models: if value.models.is_empty() {
                None
            } else {
                Some(value.models)
            },
            error: value.error,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModelInfo {
    pub name: String,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameter_size: Option<String>,
    pub supports_vision: bool,
}

impl From<OllamaModelInfo> for CoreOllamaModelInfo {
    fn from(value: OllamaModelInfo) -> Self {
        Self {
            name: value.name,
            size_bytes: value.size_bytes,
            modified_at: value.modified_at,
        }
    }
}

#[async_trait]
pub trait AiClient: Send + Sync {
    async fn complete_chat(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        req: ChatCompletionRequest,
    ) -> Result<ChatCompletionResponse, AmbraError>;

    async fn complete_chat_stream(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        req: ChatCompletionRequest,
        on_delta: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ChatCompletionResponse, AmbraError>;

    async fn embed(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        inputs: Vec<String>,
    ) -> Result<Vec<Vec<f32>>, AmbraError>;

    async fn test_connection(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
    ) -> ConnectionTestResult;

    async fn detect_local_ollama(&self, base_url: &str)
        -> Result<Vec<OllamaModelInfo>, AmbraError>;
}

#[derive(Clone)]
pub struct HttpAiClient {
    client: reqwest::Client,
    privacy_shield: Arc<PrivacyShield>,
    privacy_config: Arc<RwLock<PrivacyRedactionConfig>>,
    ocr_engine: Arc<dyn OcrEngineTrait>,
}

impl std::fmt::Debug for HttpAiClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpAiClient").finish_non_exhaustive()
    }
}

impl HttpAiClient {
    pub fn new() -> Result<Self, AmbraError> {
        Self::with_timeout(Duration::from_secs(120))
    }

    pub fn with_timeout(request_timeout: Duration) -> Result<Self, AmbraError> {
        Self::with_privacy(
            request_timeout,
            Arc::new(PrivacyShield::new()),
            Arc::new(RwLock::new(PrivacyRedactionConfig::default())),
            default_ocr_engine(),
        )
    }

    pub fn with_privacy(
        request_timeout: Duration,
        privacy_shield: Arc<PrivacyShield>,
        privacy_config: Arc<RwLock<PrivacyRedactionConfig>>,
        ocr_engine: Arc<dyn OcrEngineTrait>,
    ) -> Result<Self, AmbraError> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(request_timeout)
            .build()
            .map_err(|e| AmbraError::AiProvider(format!("Failed to build HTTP client: {e}")))?;
        Ok(Self {
            client,
            privacy_shield,
            privacy_config,
            ocr_engine,
        })
    }

    pub fn inner(&self) -> &reqwest::Client {
        &self.client
    }

    fn current_privacy_config(&self) -> PrivacyRedactionConfig {
        self.privacy_config
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    async fn prepare_cloud_request(
        &self,
        slot: &AiSlotConfig,
        req: ChatCompletionRequest,
    ) -> Result<(ChatCompletionRequest, bool), AmbraError> {
        if is_local_ai_endpoint(slot) {
            return Ok((req, false));
        }
        let cfg = self.current_privacy_config();
        if !cfg.enabled {
            return Ok((req, false));
        }

        let slot_label = format!("{:?}", req.slot).to_ascii_lowercase();
        let provider_label = format!("{:?}", slot.provider).to_ascii_lowercase();
        let mut masked_req = req;
        let mut all_hits: Vec<RedactionHitDto> = Vec::new();
        let mut total_blackout_boxes = 0usize;
        let mut extra_audit_notes: Vec<String> = Vec::new();

        for msg in &mut masked_req.messages {
            let text_res = self.privacy_shield.mask_text(&msg.content, &cfg);
            all_hits.extend(text_res.hits);
            if text_res.blocked {
                self.privacy_shield.record_audit(
                    &slot_label,
                    &provider_label,
                    &all_hits,
                    total_blackout_boxes,
                    true,
                );
                return Err(AmbraError::Validation(
                    text_res
                        .block_reason
                        .unwrap_or_else(|| "隐私脱敏已拦截高危凭证请求".to_string()),
                ));
            }
            msg.content = text_res.masked;

            for tc in &mut msg.tool_calls {
                let (masked_args, tc_hits, block_reason) =
                    self.privacy_shield.mask_json_value(&tc.arguments, &cfg);
                all_hits.extend(tc_hits);
                if let Some(reason) = block_reason {
                    self.privacy_shield.record_audit(
                        &slot_label,
                        &provider_label,
                        &all_hits,
                        total_blackout_boxes,
                        true,
                    );
                    return Err(AmbraError::Validation(reason));
                }
                tc.arguments = masked_args;
            }

            if cfg.image_ocr_blackout {
                if let Some(img_b64) = msg.image_base64.take() {
                    let shield = self.privacy_shield.clone();
                    let cfg_clone = cfg.clone();
                    let ocr = self.ocr_engine.clone();
                    let ocr_res = tokio::task::spawn_blocking(move || {
                        blackout_sensitive_image_base64(&img_b64, &shield, &cfg_clone, ocr.as_ref())
                    })
                    .await
                    .map_err(|e| AmbraError::AiProvider(format!("OCR task join error: {e}")))?;

                    match ocr_res {
                        Ok(outcome) => {
                            total_blackout_boxes += outcome.blackout_boxes;
                            all_hits.extend(outcome.hits);
                            if outcome.blackout_boxes == 0 {
                                extra_audit_notes
                                    .push(format!("OCR_CLEAN ({})", outcome.ocr_engine));
                            } else {
                                extra_audit_notes.push(format!(
                                    "OCR_BLACKOUT ({} boxes via {})",
                                    outcome.blackout_boxes, outcome.ocr_engine
                                ));
                            }
                            msg.image_base64 = Some(outcome.image_base64);
                        }
                        Err(err) => {
                            extra_audit_notes.push(format!("OCR_BLOCKED: {err}"));
                            self.privacy_shield.record_audit_with_notes(
                                &slot_label,
                                &provider_label,
                                &all_hits,
                                total_blackout_boxes,
                                true,
                                &extra_audit_notes,
                            );
                            return Err(err);
                        }
                    }
                }
            }
        }

        self.privacy_shield.record_audit_with_notes(
            &slot_label,
            &provider_label,
            &all_hits,
            total_blackout_boxes,
            false,
            &extra_audit_notes,
        );

        Ok((masked_req, true))
    }

    fn unmask_response(&self, mut resp: ChatCompletionResponse) -> ChatCompletionResponse {
        resp.content = self.privacy_shield.unmask_text(&resp.content);
        for tc in &mut resp.tool_calls {
            tc.arguments = self.privacy_shield.unmask_json_value(&tc.arguments);
        }
        resp
    }
}

#[async_trait]
impl AiClient for HttpAiClient {
    async fn complete_chat(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        req: ChatCompletionRequest,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        validate_slot_for_inference(slot, api_key)?;
        if req.messages.is_empty() {
            return Err(AmbraError::Validation(
                "Chat completion requires at least one message".to_string(),
            ));
        }
        let base_url = resolve_base_url(slot)?;
        let (req, masked_for_cloud) = self.prepare_cloud_request(slot, req).await?;

        let resp = match slot.provider {
            AiProviderKind::Openai => {
                self.openai_complete_chat(&base_url, slot, api_key, &req)
                    .await
            }
            AiProviderKind::Anthropic => {
                let key = require_api_key(api_key, "Anthropic")?;
                self.anthropic_complete_chat(&base_url, slot, key, &req)
                    .await
            }
            AiProviderKind::Ollama => self.ollama_complete_chat(&base_url, slot, &req).await,
            AiProviderKind::Disabled => Err(AmbraError::AiProvider(
                "AI slot provider is disabled".to_string(),
            )),
        }?;

        if masked_for_cloud {
            Ok(self.unmask_response(resp))
        } else {
            Ok(resp)
        }
    }

    async fn complete_chat_stream(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        req: ChatCompletionRequest,
        on_delta: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        validate_slot_for_inference(slot, api_key)?;
        if req.messages.is_empty() {
            return Err(AmbraError::Validation(
                "Chat completion requires at least one message".to_string(),
            ));
        }
        let base_url = resolve_base_url(slot)?;
        let (req, masked_for_cloud) = self.prepare_cloud_request(slot, req).await?;

        if !masked_for_cloud {
            return match slot.provider {
                AiProviderKind::Openai => {
                    self.openai_complete_chat_stream(&base_url, slot, api_key, &req, &on_delta)
                        .await
                }
                AiProviderKind::Anthropic => {
                    let key = require_api_key(api_key, "Anthropic")?;
                    self.anthropic_complete_chat_stream(&base_url, slot, key, &req, &on_delta)
                        .await
                }
                AiProviderKind::Ollama => {
                    self.ollama_complete_chat_stream(&base_url, slot, &req, &on_delta)
                        .await
                }
                AiProviderKind::Disabled => Err(AmbraError::AiProvider(
                    "AI slot provider is disabled".to_string(),
                )),
            };
        }

        // Wrap SSE delta channel with cross-chunk StreamUnmasker so split placeholders restore whole.
        let (raw_tx, mut raw_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let shield = self.privacy_shield.clone();
        let forward_tx = on_delta;
        let forwarder = tokio::spawn(async move {
            let mut unmasker = StreamUnmasker::new(&shield);
            while let Some(chunk) = raw_rx.recv().await {
                let clean = unmasker.push(&chunk);
                if !clean.is_empty() {
                    let _ = forward_tx.send(clean);
                }
            }
            let tail = unmasker.finish();
            if !tail.is_empty() {
                let _ = forward_tx.send(tail);
            }
        });

        let stream_res = match slot.provider {
            AiProviderKind::Openai => {
                self.openai_complete_chat_stream(&base_url, slot, api_key, &req, &raw_tx)
                    .await
            }
            AiProviderKind::Anthropic => {
                let key = require_api_key(api_key, "Anthropic")?;
                self.anthropic_complete_chat_stream(&base_url, slot, key, &req, &raw_tx)
                    .await
            }
            AiProviderKind::Ollama => {
                self.ollama_complete_chat_stream(&base_url, slot, &req, &raw_tx)
                    .await
            }
            AiProviderKind::Disabled => Err(AmbraError::AiProvider(
                "AI slot provider is disabled".to_string(),
            )),
        };

        drop(raw_tx);
        let _ = forwarder.await;
        Ok(self.unmask_response(stream_res?))
    }

    async fn embed(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        mut inputs: Vec<String>,
    ) -> Result<Vec<Vec<f32>>, AmbraError> {
        validate_slot_for_inference(slot, api_key)?;
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let base_url = resolve_base_url(slot)?;

        if !is_local_ai_endpoint(slot) {
            let cfg = self.current_privacy_config();
            if cfg.enabled {
                let mut all_hits = Vec::new();
                for text in &mut inputs {
                    let res = self.privacy_shield.mask_text(text, &cfg);
                    all_hits.extend(res.hits);
                    if res.blocked {
                        self.privacy_shield.record_audit(
                            "embedding",
                            &format!("{:?}", slot.provider).to_ascii_lowercase(),
                            &all_hits,
                            0,
                            true,
                        );
                        return Err(AmbraError::Validation(
                            res.block_reason
                                .unwrap_or_else(|| "隐私脱敏已拦截高危凭证嵌入请求".to_string()),
                        ));
                    }
                    *text = res.masked;
                }
                self.privacy_shield.record_audit(
                    "embedding",
                    &format!("{:?}", slot.provider).to_ascii_lowercase(),
                    &all_hits,
                    0,
                    false,
                );
            }
        }

        match slot.provider {
            AiProviderKind::Openai => {
                self.openai_embed(&base_url, slot, api_key, &inputs).await
            }
            AiProviderKind::Anthropic => Err(AmbraError::AiProvider(
                "Anthropic does not provide an embeddings API; configure OpenAI or Ollama for embedding".to_string(),
            )),
            AiProviderKind::Ollama => self.ollama_embed(&base_url, slot, &inputs).await,
            AiProviderKind::Disabled => Err(AmbraError::AiProvider(
                "AI slot provider is disabled".to_string(),
            )),
        }
    }

    async fn test_connection(
        &self,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
    ) -> ConnectionTestResult {
        let start = Instant::now();
        if !slot.enabled || slot.provider == AiProviderKind::Disabled {
            return ConnectionTestResult {
                ok: false,
                latency_ms: 0,
                models: Vec::new(),
                error: Some("AI slot is disabled or unconfigured".to_string()),
            };
        }

        let base_url = match resolve_base_url(slot) {
            Ok(url) => url,
            Err(err) => {
                return ConnectionTestResult {
                    ok: false,
                    latency_ms: start.elapsed().as_millis() as u64,
                    models: Vec::new(),
                    error: Some(sanitize_error_message(&err.to_string(), api_key)),
                };
            }
        };

        let result = match slot.provider {
            AiProviderKind::Openai => self.openai_list_models(&base_url, api_key).await,
            AiProviderKind::Anthropic => match require_api_key(api_key, "Anthropic") {
                Ok(key) => self.anthropic_test_connection(&base_url, slot, key).await,
                Err(err) => Err(err),
            },
            AiProviderKind::Ollama => self
                .detect_local_ollama(&base_url)
                .await
                .map(|models| models.into_iter().map(|m| m.name).collect()),
            AiProviderKind::Disabled => {
                Err(AmbraError::AiProvider("AI slot is disabled".to_string()))
            }
        };

        let latency_ms = start.elapsed().as_millis() as u64;
        match result {
            Ok(models) => ConnectionTestResult {
                ok: true,
                latency_ms,
                models,
                error: None,
            },
            Err(err) => ConnectionTestResult {
                ok: false,
                latency_ms,
                models: Vec::new(),
                error: Some(sanitize_error_message(&err.to_string(), api_key)),
            },
        }
    }

    async fn detect_local_ollama(
        &self,
        base_url: &str,
    ) -> Result<Vec<OllamaModelInfo>, AmbraError> {
        let trimmed = base_url.trim().trim_end_matches('/');
        let base = if trimmed.is_empty() {
            DEFAULT_OLLAMA_BASE_URL
        } else {
            trimmed
        };
        let url = format!("{base}/api/tags");

        let resp = self
            .client
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| {
                AmbraError::AiProvider(format!("Failed to connect to Ollama at {base}: {e}"))
            })?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| AmbraError::AiProvider(format!("Failed reading Ollama tags: {e}")))?;

        if !status.is_success() {
            return Err(AmbraError::AiProvider(format!(
                "Ollama /api/tags returned HTTP {status}: {}",
                truncate_body(&body, 256)
            )));
        }

        parse_ollama_tags(&body)
    }
}

impl HttpAiClient {
    async fn openai_complete_chat(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        req: &ChatCompletionRequest,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        let url = format!("{base_url}/chat/completions");
        let payload = build_openai_chat_payload(slot, req, false);

        let mut builder = self.client.post(&url).json(&payload);
        if let Some(key) = non_empty_key(api_key) {
            builder = builder.bearer_auth(key);
        }

        let resp = builder.send().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("OpenAI request failed: {e}"),
                api_key,
            ))
        })?;

        let status = resp.status();
        let body = resp.text().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("Failed reading OpenAI response: {e}"),
                api_key,
            ))
        })?;

        if !status.is_success() {
            return Err(AmbraError::AiProvider(sanitize_error_message(
                &format!("OpenAI HTTP {status}: {}", truncate_body(&body, 512)),
                api_key,
            )));
        }

        parse_openai_chat_response(&body, &slot.model)
    }

    async fn openai_complete_chat_stream(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        req: &ChatCompletionRequest,
        on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        let url = format!("{base_url}/chat/completions");
        let payload = build_openai_chat_payload(slot, req, true);

        let mut builder = self.client.post(&url).json(&payload);
        if let Some(key) = non_empty_key(api_key) {
            builder = builder.bearer_auth(key);
        }

        let resp = builder.send().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("OpenAI stream request failed: {e}"),
                api_key,
            ))
        })?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AmbraError::AiProvider(sanitize_error_message(
                &format!("OpenAI HTTP {status}: {}", truncate_body(&body, 512)),
                api_key,
            )));
        }

        read_openai_sse_stream(resp, &slot.model, api_key, on_delta).await
    }

    async fn openai_embed(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        api_key: Option<&str>,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, AmbraError> {
        let url = format!("{base_url}/embeddings");
        let payload = json!({
            "model": slot.model,
            "input": inputs,
        });

        let mut builder = self.client.post(&url).json(&payload);
        if let Some(key) = non_empty_key(api_key) {
            builder = builder.bearer_auth(key);
        }

        let resp = builder.send().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("OpenAI embeddings request failed: {e}"),
                api_key,
            ))
        })?;

        let status = resp.status();
        let body = resp.text().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("Failed reading embeddings response: {e}"),
                api_key,
            ))
        })?;

        if !status.is_success() {
            return Err(AmbraError::AiProvider(sanitize_error_message(
                &format!(
                    "OpenAI embeddings HTTP {status}: {}",
                    truncate_body(&body, 512)
                ),
                api_key,
            )));
        }

        parse_openai_embeddings_response(&body, inputs.len())
    }

    async fn openai_list_models(
        &self,
        base_url: &str,
        api_key: Option<&str>,
    ) -> Result<Vec<String>, AmbraError> {
        let url = format!("{base_url}/models");
        let mut builder = self.client.get(&url).timeout(Duration::from_secs(10));
        if let Some(key) = non_empty_key(api_key) {
            builder = builder.bearer_auth(key);
        }

        let resp = builder.send().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("OpenAI connection test failed: {e}"),
                api_key,
            ))
        })?;

        let status = resp.status();
        let body = resp.text().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("Failed reading OpenAI models: {e}"),
                api_key,
            ))
        })?;

        if !status.is_success() {
            return Err(AmbraError::AiProvider(sanitize_error_message(
                &format!(
                    "OpenAI /models HTTP {status}: {}",
                    truncate_body(&body, 256)
                ),
                api_key,
            )));
        }

        let parsed: Value = serde_json::from_str(&body).map_err(|e| {
            AmbraError::AiProvider(format!("Invalid JSON from OpenAI /models: {e}"))
        })?;

        let models = parsed
            .get("data")
            .and_then(Value::as_array)
            .or_else(|| parsed.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        Ok(models)
    }

    async fn anthropic_complete_chat(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        api_key: &str,
        req: &ChatCompletionRequest,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        let root = base_url.strip_suffix("/v1").unwrap_or(base_url);
        let url = format!("{root}/v1/messages");
        let payload = build_anthropic_chat_payload(slot, req, false);

        let resp = self
            .client
            .post(&url)
            .header("x-api-key", api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&payload)
            .send()
            .await
            .map_err(|e| {
                AmbraError::AiProvider(sanitize_error_message(
                    &format!("Anthropic request failed: {e}"),
                    Some(api_key),
                ))
            })?;

        let status = resp.status();
        let body = resp.text().await.map_err(|e| {
            AmbraError::AiProvider(sanitize_error_message(
                &format!("Failed reading Anthropic response: {e}"),
                Some(api_key),
            ))
        })?;

        if !status.is_success() {
            return Err(AmbraError::AiProvider(sanitize_error_message(
                &format!("Anthropic HTTP {status}: {}", truncate_body(&body, 512)),
                Some(api_key),
            )));
        }

        parse_anthropic_chat_response(&body, &slot.model)
    }

    async fn anthropic_complete_chat_stream(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        api_key: &str,
        req: &ChatCompletionRequest,
        on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        let root = base_url.strip_suffix("/v1").unwrap_or(base_url);
        let url = format!("{root}/v1/messages");
        let payload = build_anthropic_chat_payload(slot, req, true);

        let resp = self
            .client
            .post(&url)
            .header("x-api-key", api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&payload)
            .send()
            .await
            .map_err(|e| {
                AmbraError::AiProvider(sanitize_error_message(
                    &format!("Anthropic stream request failed: {e}"),
                    Some(api_key),
                ))
            })?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AmbraError::AiProvider(sanitize_error_message(
                &format!("Anthropic HTTP {status}: {}", truncate_body(&body, 512)),
                Some(api_key),
            )));
        }

        read_anthropic_sse_stream(resp, &slot.model, Some(api_key), on_delta).await
    }

    async fn anthropic_test_connection(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        api_key: &str,
    ) -> Result<Vec<String>, AmbraError> {
        let root = base_url.strip_suffix("/v1").unwrap_or(base_url);
        let models_url = format!("{root}/v1/models");

        let resp = self
            .client
            .get(&models_url)
            .timeout(Duration::from_secs(10))
            .header("x-api-key", api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .send()
            .await
            .map_err(|e| {
                AmbraError::AiProvider(sanitize_error_message(
                    &format!("Anthropic connection test failed: {e}"),
                    Some(api_key),
                ))
            })?;

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status.is_success() {
            let parsed: Value = serde_json::from_str(&body).map_err(|e| {
                AmbraError::AiProvider(format!("Invalid JSON from Anthropic /v1/models: {e}"))
            })?;
            let models = parsed
                .get("data")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            return Ok(models);
        }

        Err(AmbraError::AiProvider(sanitize_error_message(
            &format!(
                "Anthropic /v1/models HTTP {status} (model '{}'): {}",
                slot.model,
                truncate_body(&body, 256)
            ),
            Some(api_key),
        )))
    }

    async fn ollama_complete_chat(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        req: &ChatCompletionRequest,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        let url = format!("{base_url}/api/chat");
        let payload = build_ollama_chat_payload(slot, req, false);

        let resp = self
            .client
            .post(&url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| AmbraError::AiProvider(format!("Ollama chat request failed: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| AmbraError::AiProvider(format!("Failed reading Ollama response: {e}")))?;

        if !status.is_success() {
            return Err(AmbraError::AiProvider(format!(
                "Ollama HTTP {status}: {}",
                truncate_body(&body, 512)
            )));
        }

        parse_ollama_chat_response(&body, &slot.model)
    }

    async fn ollama_complete_chat_stream(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        req: &ChatCompletionRequest,
        on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<ChatCompletionResponse, AmbraError> {
        let url = format!("{base_url}/api/chat");
        let payload = build_ollama_chat_payload(slot, req, true);

        let resp = self
            .client
            .post(&url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| AmbraError::AiProvider(format!("Ollama stream request failed: {e}")))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AmbraError::AiProvider(format!(
                "Ollama HTTP {status}: {}",
                truncate_body(&body, 512)
            )));
        }

        read_ollama_ndjson_stream(resp, &slot.model, on_delta).await
    }

    async fn ollama_embed(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, AmbraError> {
        let embed_url = format!("{base_url}/api/embed");
        let payload = json!({
            "model": slot.model,
            "input": inputs,
        });

        let resp = self
            .client
            .post(&embed_url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| AmbraError::AiProvider(format!("Ollama embed request failed: {e}")))?;

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return self.ollama_embed_legacy(base_url, slot, inputs).await;
        }

        let body = resp.text().await.map_err(|e| {
            AmbraError::AiProvider(format!("Failed reading Ollama embed response: {e}"))
        })?;
        if !status.is_success() {
            return Err(AmbraError::AiProvider(format!(
                "Ollama /api/embed HTTP {status}: {}",
                truncate_body(&body, 512)
            )));
        }

        parse_ollama_embed_response(&body, inputs.len())
    }

    async fn ollama_embed_legacy(
        &self,
        base_url: &str,
        slot: &AiSlotConfig,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, AmbraError> {
        let legacy_url = format!("{base_url}/api/embeddings");
        let mut results = Vec::with_capacity(inputs.len());

        for input in inputs {
            let payload = json!({
                "model": slot.model,
                "prompt": input,
            });
            let resp = self
                .client
                .post(&legacy_url)
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    AmbraError::AiProvider(format!("Ollama legacy embeddings failed: {e}"))
                })?;

            let status = resp.status();
            let body = resp.text().await.map_err(|e| {
                AmbraError::AiProvider(format!("Failed reading Ollama embeddings: {e}"))
            })?;
            if !status.is_success() {
                return Err(AmbraError::AiProvider(format!(
                    "Ollama /api/embeddings HTTP {status}: {}",
                    truncate_body(&body, 512)
                )));
            }

            let parsed: Value = serde_json::from_str(&body).map_err(|e| {
                AmbraError::AiProvider(format!("Invalid JSON from Ollama /api/embeddings: {e}"))
            })?;
            let vec =
                parse_f32_vec(parsed.get("embedding").ok_or_else(|| {
                    AmbraError::AiProvider("Missing 'embedding' field".to_string())
                })?)?;
            results.push(vec);
        }

        Ok(results)
    }
}

fn validate_slot_for_inference(
    slot: &AiSlotConfig,
    api_key: Option<&str>,
) -> Result<(), AmbraError> {
    if !slot.enabled || slot.provider == AiProviderKind::Disabled {
        return Err(AmbraError::AiProvider(
            "AI slot is disabled or unconfigured".to_string(),
        ));
    }
    if slot.model.trim().is_empty() {
        return Err(AmbraError::AiProvider(
            "AI model is not configured for this slot".to_string(),
        ));
    }
    if slot.provider == AiProviderKind::Anthropic {
        let _ = require_api_key(api_key, "Anthropic")?;
    }
    Ok(())
}

fn resolve_base_url(slot: &AiSlotConfig) -> Result<String, AmbraError> {
    let trimmed = slot.base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        if slot.provider == AiProviderKind::Ollama {
            return Ok(DEFAULT_OLLAMA_BASE_URL.to_string());
        }
        return Err(AmbraError::AiProvider(format!(
            "Base URL is not configured for {:?} provider",
            slot.provider
        )));
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err(AmbraError::AiProvider(
            "AI provider base URL must start with http:// or https://".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn non_empty_key(api_key: Option<&str>) -> Option<&str> {
    api_key.map(str::trim).filter(|k| !k.is_empty())
}

fn require_api_key<'a>(
    api_key: Option<&'a str>,
    provider_name: &str,
) -> Result<&'a str, AmbraError> {
    non_empty_key(api_key).ok_or_else(|| {
        AmbraError::AiProvider(format!("API key is not configured for {provider_name}"))
    })
}

pub fn sanitize_error_message(message: &str, api_key: Option<&str>) -> String {
    let mut sanitized = message.to_string();
    if let Some(key) = non_empty_key(api_key) {
        sanitized = sanitized.replace(key, "[REDACTED]");
    }
    redact_secrets(&sanitized)
}

fn truncate_body(body: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in body.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn format_data_url(raw_or_data_url: &str) -> String {
    let trimmed = raw_or_data_url.trim();
    if trimmed.starts_with("data:") {
        trimmed.to_string()
    } else {
        format!("data:image/jpeg;base64,{trimmed}")
    }
}

fn split_data_url(raw_or_data_url: &str) -> (&str, &str) {
    let trimmed = raw_or_data_url.trim();
    if let Some(rest) = trimmed.strip_prefix("data:") {
        if let Some((meta, data)) = rest.split_once(";base64,") {
            let media_type = if meta.is_empty() { "image/jpeg" } else { meta };
            return (media_type, data);
        }
    }
    ("image/jpeg", trimmed)
}

fn parse_tool_arguments_value(raw: Option<&Value>) -> Value {
    match raw {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                json!({})
            } else {
                serde_json::from_str(trimmed).unwrap_or_else(|_| json!({}))
            }
        }
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(other) if !other.is_null() => other.clone(),
        _ => json!({}),
    }
}

pub fn build_openai_chat_payload(
    slot: &AiSlotConfig,
    req: &ChatCompletionRequest,
    stream: bool,
) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|msg| {
            if msg.role.eq_ignore_ascii_case("tool") {
                json!({
                    "role": "tool",
                    "tool_call_id": msg.tool_call_id.clone().unwrap_or_default(),
                    "content": msg.content,
                })
            } else if !msg.tool_calls.is_empty() {
                let tc_json: Vec<Value> = msg
                    .tool_calls
                    .iter()
                    .map(|tc| {
                        json!({
                            "id": tc.id,
                            "type": "function",
                            "function": {
                                "name": tc.name,
                                "arguments": serde_json::to_string(&tc.arguments)
                                    .unwrap_or_else(|_| "{}".to_string()),
                            }
                        })
                    })
                    .collect();
                json!({
                    "role": "assistant",
                    "content": if msg.content.is_empty() { Value::Null } else { json!(msg.content) },
                    "tool_calls": tc_json,
                })
            } else if let Some(img) = msg.image_base64.as_deref().filter(|s| !s.trim().is_empty()) {
                let mut parts = Vec::new();
                if !msg.content.is_empty() {
                    parts.push(json!({
                        "type": "text",
                        "text": msg.content,
                    }));
                }
                parts.push(json!({
                    "type": "image_url",
                    "image_url": {
                        "url": format_data_url(img),
                    }
                }));
                json!({
                    "role": msg.role,
                    "content": parts,
                })
            } else {
                json!({
                    "role": msg.role,
                    "content": msg.content,
                })
            }
        })
        .collect();

    let mut payload = json!({
        "model": slot.model,
        "messages": messages,
        "stream": stream,
    });
    if let Some(obj) = payload.as_object_mut() {
        if let Some(temp) = req.temperature {
            obj.insert("temperature".to_string(), json!(temp));
        }
        if let Some(max_tokens) = req.max_tokens {
            obj.insert("max_tokens".to_string(), json!(max_tokens));
        }
        if !req.tools.is_empty() {
            let tools_json: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        }
                    })
                })
                .collect();
            obj.insert("tools".to_string(), Value::Array(tools_json));
        } else if req.json_mode {
            obj.insert(
                "response_format".to_string(),
                json!({ "type": "json_object" }),
            );
        }
    }
    payload
}

pub fn build_anthropic_chat_payload(
    slot: &AiSlotConfig,
    req: &ChatCompletionRequest,
    stream: bool,
) -> Value {
    let mut system_parts = Vec::new();
    let mut messages: Vec<Value> = Vec::new();

    for msg in &req.messages {
        if msg.role.eq_ignore_ascii_case("system") {
            if !msg.content.trim().is_empty() {
                system_parts.push(msg.content.clone());
            }
            continue;
        }

        if msg.role.eq_ignore_ascii_case("tool") {
            let block = json!({
                "type": "tool_result",
                "tool_use_id": msg.tool_call_id.clone().unwrap_or_default(),
                "content": msg.content,
            });
            let merged = if let Some(last) = messages.last_mut() {
                if last.get("role").and_then(Value::as_str) == Some("user")
                    && last
                        .get("content")
                        .and_then(Value::as_array)
                        .is_some_and(|arr| {
                            arr.iter().all(|b| {
                                b.get("type").and_then(Value::as_str) == Some("tool_result")
                            })
                        })
                {
                    if let Some(arr) = last.get_mut("content").and_then(Value::as_array_mut) {
                        arr.push(block.clone());
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };
            if !merged {
                messages.push(json!({
                    "role": "user",
                    "content": [block],
                }));
            }
            continue;
        }

        if !msg.tool_calls.is_empty() {
            let mut blocks = Vec::new();
            if !msg.content.is_empty() {
                blocks.push(json!({
                    "type": "text",
                    "text": msg.content,
                }));
            }
            for tc in &msg.tool_calls {
                blocks.push(json!({
                    "type": "tool_use",
                    "id": tc.id,
                    "name": tc.name,
                    "input": tc.arguments,
                }));
            }
            messages.push(json!({
                "role": "assistant",
                "content": blocks,
            }));
            continue;
        }

        let role = if msg.role.eq_ignore_ascii_case("assistant") {
            "assistant"
        } else {
            "user"
        };

        if let Some(img) = msg.image_base64.as_deref().filter(|s| !s.trim().is_empty()) {
            let (media_type, raw_data) = split_data_url(img);
            let mut blocks = vec![json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": media_type,
                    "data": raw_data,
                }
            })];
            if !msg.content.is_empty() {
                blocks.push(json!({
                    "type": "text",
                    "text": msg.content,
                }));
            }
            messages.push(json!({
                "role": role,
                "content": blocks,
            }));
        } else {
            messages.push(json!({
                "role": role,
                "content": msg.content,
            }));
        }
    }

    let mut payload = json!({
        "model": slot.model,
        "max_tokens": req.max_tokens.unwrap_or(DEFAULT_ANTHROPIC_MAX_TOKENS),
        "messages": messages,
        "stream": stream,
    });
    if let Some(obj) = payload.as_object_mut() {
        if !system_parts.is_empty() {
            obj.insert("system".to_string(), json!(system_parts.join("\n\n")));
        }
        if let Some(temp) = req.temperature {
            obj.insert("temperature".to_string(), json!(temp));
        }
        if !req.tools.is_empty() {
            let tools_json: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters,
                    })
                })
                .collect();
            obj.insert("tools".to_string(), Value::Array(tools_json));
        }
    }
    payload
}

pub fn build_ollama_chat_payload(
    slot: &AiSlotConfig,
    req: &ChatCompletionRequest,
    stream: bool,
) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|msg| {
            let mut entry = json!({
                "role": msg.role,
                "content": msg.content,
            });
            if let Some(obj) = entry.as_object_mut() {
                if msg.role.eq_ignore_ascii_case("tool") {
                    if let Some(name) = &msg.name {
                        obj.insert("tool_name".to_string(), json!(name));
                    }
                }
                if !msg.tool_calls.is_empty() {
                    let tc_json: Vec<Value> = msg
                        .tool_calls
                        .iter()
                        .map(|tc| {
                            json!({
                                "function": {
                                    "name": tc.name,
                                    "arguments": tc.arguments,
                                }
                            })
                        })
                        .collect();
                    obj.insert("tool_calls".to_string(), Value::Array(tc_json));
                }
                if let Some(img) = msg.image_base64.as_deref().filter(|s| !s.trim().is_empty()) {
                    let (_, raw_data) = split_data_url(img);
                    obj.insert("images".to_string(), json!([raw_data]));
                }
            }
            entry
        })
        .collect();

    let mut payload = json!({
        "model": slot.model,
        "messages": messages,
        "stream": stream,
    });
    if let Some(obj) = payload.as_object_mut() {
        if !req.tools.is_empty() {
            let tools_json: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        }
                    })
                })
                .collect();
            obj.insert("tools".to_string(), Value::Array(tools_json));
        } else if req.json_mode {
            obj.insert("format".to_string(), json!("json"));
        }
        if req.temperature.is_some() || req.max_tokens.is_some() {
            let mut options = serde_json::Map::new();
            if let Some(temp) = req.temperature {
                options.insert("temperature".to_string(), json!(temp));
            }
            if let Some(max_tokens) = req.max_tokens {
                options.insert("num_predict".to_string(), json!(max_tokens));
            }
            obj.insert("options".to_string(), Value::Object(options));
        }
    }
    payload
}

pub fn parse_openai_chat_response(
    body: &str,
    fallback_model: &str,
) -> Result<ChatCompletionResponse, AmbraError> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON from OpenAI: {e}")))?;

    if let Some(err_msg) = parsed
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
    {
        return Err(AmbraError::AiProvider(format!("OpenAI error: {err_msg}")));
    }

    let choice = parsed
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| {
            AmbraError::AiProvider("Missing choices[0] in OpenAI response".to_string())
        })?;
    let stop_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(str::to_string);
    let message = choice.get("message").ok_or_else(|| {
        AmbraError::AiProvider("Missing choices[0].message in OpenAI response".to_string())
    })?;

    let content = match message.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    };

    let tool_calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter_map(|(idx, item)| {
                    let func = item.get("function")?;
                    let name = func.get("name")?.as_str()?.trim();
                    if name.is_empty() {
                        return None;
                    }
                    let id = item
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("call_{idx}"));
                    let arguments = parse_tool_arguments_value(func.get("arguments"));
                    Some(AiToolCall {
                        id,
                        name: name.to_string(),
                        arguments,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let tokens_in = parsed
        .get("usage")
        .and_then(|u| u.get("prompt_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let tokens_out = parsed
        .get("usage")
        .and_then(|u| u.get("completion_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let model = parsed
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(fallback_model)
        .to_string();

    Ok(ChatCompletionResponse {
        content,
        tokens_in,
        tokens_out,
        model,
        tool_calls,
        stop_reason,
    })
}

pub fn parse_openai_embeddings_response(
    body: &str,
    expected_len: usize,
) -> Result<Vec<Vec<f32>>, AmbraError> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON from OpenAI embeddings: {e}")))?;

    let data = parsed
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AmbraError::AiProvider("Missing 'data' array in embeddings response".to_string())
        })?;

    let mut indexed: Vec<(usize, Vec<f32>)> = Vec::with_capacity(data.len());
    for (fallback_idx, item) in data.iter().enumerate() {
        let index = item
            .get("index")
            .and_then(Value::as_u64)
            .map(|i| i as usize)
            .unwrap_or(fallback_idx);
        let embedding_val = item
            .get("embedding")
            .ok_or_else(|| AmbraError::AiProvider("Missing 'embedding' vector".to_string()))?;
        indexed.push((index, parse_f32_vec(embedding_val)?));
    }

    indexed.sort_by_key(|(idx, _)| *idx);
    let vectors: Vec<Vec<f32>> = indexed.into_iter().map(|(_, v)| v).collect();
    if vectors.len() != expected_len {
        return Err(AmbraError::AiProvider(format!(
            "Embeddings count mismatch: expected {expected_len}, got {}",
            vectors.len()
        )));
    }
    Ok(vectors)
}

pub fn parse_anthropic_chat_response(
    body: &str,
    fallback_model: &str,
) -> Result<ChatCompletionResponse, AmbraError> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON from Anthropic: {e}")))?;

    if let Some(err_msg) = parsed
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
    {
        return Err(AmbraError::AiProvider(format!(
            "Anthropic error: {err_msg}"
        )));
    }

    let blocks = parsed.get("content").and_then(Value::as_array);
    let content = blocks
        .map(|arr| {
            arr.iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();

    let tool_calls = blocks
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter(|(_, b)| b.get("type").and_then(Value::as_str) == Some("tool_use"))
                .filter_map(|(idx, b)| {
                    let name = b.get("name")?.as_str()?.trim();
                    if name.is_empty() {
                        return None;
                    }
                    let id = b
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("toolu_{idx}"));
                    let arguments = parse_tool_arguments_value(b.get("input"));
                    Some(AiToolCall {
                        id,
                        name: name.to_string(),
                        arguments,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let stop_reason = parsed
        .get("stop_reason")
        .and_then(Value::as_str)
        .map(str::to_string);

    let tokens_in = parsed
        .get("usage")
        .and_then(|u| u.get("input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let tokens_out = parsed
        .get("usage")
        .and_then(|u| u.get("output_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let model = parsed
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(fallback_model)
        .to_string();

    Ok(ChatCompletionResponse {
        content,
        tokens_in,
        tokens_out,
        model,
        tool_calls,
        stop_reason,
    })
}

pub fn parse_ollama_chat_response(
    body: &str,
    fallback_model: &str,
) -> Result<ChatCompletionResponse, AmbraError> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON from Ollama: {e}")))?;

    if let Some(err_msg) = parsed.get("error").and_then(Value::as_str) {
        return Err(AmbraError::AiProvider(format!("Ollama error: {err_msg}")));
    }

    let message = parsed.get("message");
    let content = message
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let tool_calls = message
        .and_then(|m| m.get("tool_calls"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter_map(|(idx, item)| {
                    let func = item.get("function")?;
                    let name = func.get("name")?.as_str()?.trim();
                    if name.is_empty() {
                        return None;
                    }
                    let id = item
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("ollama_call_{idx}"));
                    let arguments = parse_tool_arguments_value(func.get("arguments"));
                    Some(AiToolCall {
                        id,
                        name: name.to_string(),
                        arguments,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let stop_reason = parsed
        .get("done_reason")
        .and_then(Value::as_str)
        .map(str::to_string);
    let tokens_in = parsed
        .get("prompt_eval_count")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let tokens_out = parsed
        .get("eval_count")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let model = parsed
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(fallback_model)
        .to_string();

    Ok(ChatCompletionResponse {
        content,
        tokens_in,
        tokens_out,
        model,
        tool_calls,
        stop_reason,
    })
}

pub fn parse_ollama_embed_response(
    body: &str,
    expected_len: usize,
) -> Result<Vec<Vec<f32>>, AmbraError> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON from Ollama /api/embed: {e}")))?;

    let embeddings = parsed
        .get("embeddings")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AmbraError::AiProvider("Missing 'embeddings' array in Ollama response".to_string())
        })?;

    let vectors: Result<Vec<Vec<f32>>, AmbraError> = embeddings.iter().map(parse_f32_vec).collect();
    let vectors = vectors?;
    if vectors.len() != expected_len {
        return Err(AmbraError::AiProvider(format!(
            "Ollama embeddings count mismatch: expected {expected_len}, got {}",
            vectors.len()
        )));
    }
    Ok(vectors)
}

pub fn parse_ollama_tags(body: &str) -> Result<Vec<OllamaModelInfo>, AmbraError> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON from Ollama /api/tags: {e}")))?;

    let models = parsed
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AmbraError::AiProvider("Missing 'models' array in Ollama tags".to_string())
        })?;

    let mut out = Vec::with_capacity(models.len());
    for item in models {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let size_bytes = item.get("size").and_then(Value::as_u64).unwrap_or(0);
        let modified_at = item
            .get("modified_at")
            .and_then(Value::as_str)
            .map(str::to_string);
        let details = item.get("details");
        let parameter_size = details
            .and_then(|d| d.get("parameter_size"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let family = details
            .and_then(|d| d.get("family"))
            .and_then(Value::as_str);
        let families: Vec<&str> = details
            .and_then(|d| d.get("families"))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();

        let supports_vision = detect_ollama_vision_support(name, family, &families);
        out.push(OllamaModelInfo {
            name: name.to_string(),
            size_bytes,
            modified_at,
            parameter_size,
            supports_vision,
        });
    }
    Ok(out)
}

fn detect_ollama_vision_support(name: &str, family: Option<&str>, families: &[&str]) -> bool {
    let vision_family = |f: &str| {
        let lower = f.to_ascii_lowercase();
        lower.contains("clip")
            || lower.contains("vl")
            || lower.contains("llava")
            || lower.contains("mllama")
            || lower.contains("vision")
    };
    if family.is_some_and(vision_family) || families.iter().copied().any(vision_family) {
        return true;
    }

    let lower_name = name.to_ascii_lowercase();
    [
        "-vl",
        "vl:",
        "2.5vl",
        "llava",
        "bakllava",
        "moondream",
        "minicpm-v",
        "vision",
        "mllama",
        "pixtral",
        "internvl",
    ]
    .iter()
    .any(|needle| lower_name.contains(needle))
}

fn parse_f32_vec(val: &Value) -> Result<Vec<f32>, AmbraError> {
    let arr = val.as_array().ok_or_else(|| {
        AmbraError::AiProvider("Expected numeric array for embedding".to_string())
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let num = item.as_f64().ok_or_else(|| {
            AmbraError::AiProvider("Non-numeric element in embedding vector".to_string())
        })?;
        out.push(num as f32);
    }
    Ok(out)
}

async fn read_openai_sse_stream(
    mut resp: reqwest::Response,
    fallback_model: &str,
    api_key: Option<&str>,
    on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Result<ChatCompletionResponse, AmbraError> {
    let mut state = OpenAiSseAccumulator {
        model: fallback_model.to_string(),
        ..Default::default()
    };
    let mut buffer = Vec::new();

    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        AmbraError::AiProvider(sanitize_error_message(
            &format!("OpenAI stream read failed: {e}"),
            api_key,
        ))
    })? {
        buffer.extend_from_slice(&chunk);
        while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            if process_openai_sse_line(&line, &mut state, on_delta)? {
                return Ok(state.into_response());
            }
        }
    }

    if !buffer.is_empty() {
        let line = String::from_utf8_lossy(&buffer);
        let _ = process_openai_sse_line(&line, &mut state, on_delta)?;
    }

    Ok(state.into_response())
}

#[derive(Default)]
struct PartialToolCallAcc {
    id: String,
    name: String,
    arguments_raw: String,
    initial_arguments: Option<Value>,
}

#[derive(Default)]
struct OpenAiSseAccumulator {
    content: String,
    tokens_in: u32,
    tokens_out: u32,
    model: String,
    tool_calls: Vec<PartialToolCallAcc>,
    stop_reason: Option<String>,
}

impl OpenAiSseAccumulator {
    fn into_response(self) -> ChatCompletionResponse {
        let tool_calls = self
            .tool_calls
            .into_iter()
            .enumerate()
            .filter(|(_, tc)| !tc.name.trim().is_empty())
            .map(|(idx, tc)| {
                let id = if tc.id.trim().is_empty() {
                    format!("call_{idx}")
                } else {
                    tc.id
                };
                let arguments = if !tc.arguments_raw.trim().is_empty() {
                    serde_json::from_str(&tc.arguments_raw).unwrap_or_else(|_| json!({}))
                } else {
                    tc.initial_arguments.unwrap_or_else(|| json!({}))
                };
                AiToolCall {
                    id,
                    name: tc.name,
                    arguments,
                }
            })
            .collect();

        ChatCompletionResponse {
            content: self.content,
            tokens_in: self.tokens_in,
            tokens_out: self.tokens_out,
            model: self.model,
            tool_calls,
            stop_reason: self.stop_reason,
        }
    }
}

fn process_openai_sse_line(
    raw_line: &str,
    acc: &mut OpenAiSseAccumulator,
    on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Result<bool, AmbraError> {
    let line = raw_line.trim_end_matches(&['\r', '\n'][..]).trim();
    if line.is_empty() || line.starts_with(':') {
        return Ok(false);
    }
    let Some(data) = line.strip_prefix("data:").map(str::trim_start) else {
        return Ok(false);
    };
    if data == "[DONE]" {
        return Ok(true);
    }

    let parsed: Value = serde_json::from_str(data)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON in OpenAI SSE chunk: {e}")))?;
    if let Some(err_msg) = parsed
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
    {
        return Err(AmbraError::AiProvider(format!(
            "OpenAI stream error: {err_msg}"
        )));
    }

    if let Some(model) = parsed.get("model").and_then(Value::as_str) {
        acc.model = model.to_string();
    }
    if let Some(usage) = parsed.get("usage") {
        if let Some(prompt) = usage.get("prompt_tokens").and_then(Value::as_u64) {
            acc.tokens_in = prompt as u32;
        }
        if let Some(completion) = usage.get("completion_tokens").and_then(Value::as_u64) {
            acc.tokens_out = completion as u32;
        }
    }

    if let Some(choice) = parsed
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    {
        if let Some(finish) = choice.get("finish_reason").and_then(Value::as_str) {
            acc.stop_reason = Some(finish.to_string());
        }
        if let Some(delta_obj) = choice.get("delta") {
            if let Some(delta) = delta_obj.get("content").and_then(Value::as_str) {
                if !delta.is_empty() {
                    acc.content.push_str(delta);
                    let _ = on_delta.send(delta.to_string());
                }
            }
            if let Some(tc_arr) = delta_obj.get("tool_calls").and_then(Value::as_array) {
                for (fallback_idx, tc_delta) in tc_arr.iter().enumerate() {
                    let idx = tc_delta
                        .get("index")
                        .and_then(Value::as_u64)
                        .map(|i| i as usize)
                        .unwrap_or(fallback_idx);
                    if acc.tool_calls.len() <= idx {
                        acc.tool_calls
                            .resize_with(idx + 1, PartialToolCallAcc::default);
                    }
                    let slot_tc = &mut acc.tool_calls[idx];
                    if let Some(id) = tc_delta.get("id").and_then(Value::as_str) {
                        if !id.is_empty() {
                            slot_tc.id = id.to_string();
                        }
                    }
                    if let Some(func) = tc_delta.get("function") {
                        if let Some(name) = func.get("name").and_then(Value::as_str) {
                            slot_tc.name.push_str(name);
                        }
                        if let Some(args_part) = func.get("arguments").and_then(Value::as_str) {
                            slot_tc.arguments_raw.push_str(args_part);
                        }
                    }
                }
            }
        }
    }

    Ok(false)
}

async fn read_anthropic_sse_stream(
    mut resp: reqwest::Response,
    fallback_model: &str,
    api_key: Option<&str>,
    on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Result<ChatCompletionResponse, AmbraError> {
    let mut state = AnthropicSseAccumulator {
        model: fallback_model.to_string(),
        ..Default::default()
    };
    let mut buffer = Vec::new();

    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        AmbraError::AiProvider(sanitize_error_message(
            &format!("Anthropic stream read failed: {e}"),
            api_key,
        ))
    })? {
        buffer.extend_from_slice(&chunk);
        while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            if process_anthropic_sse_line(&line, &mut state, on_delta)? {
                return Ok(state.into_response());
            }
        }
    }

    if !buffer.is_empty() {
        let line = String::from_utf8_lossy(&buffer);
        let _ = process_anthropic_sse_line(&line, &mut state, on_delta)?;
    }

    Ok(state.into_response())
}

#[derive(Default)]
struct AnthropicSseAccumulator {
    content: String,
    tokens_in: u32,
    tokens_out: u32,
    model: String,
    tool_blocks: Vec<(usize, PartialToolCallAcc)>,
    stop_reason: Option<String>,
}

impl AnthropicSseAccumulator {
    fn into_response(self) -> ChatCompletionResponse {
        let tool_calls = self
            .tool_blocks
            .into_iter()
            .enumerate()
            .filter(|(_, (_, tc))| !tc.name.trim().is_empty())
            .map(|(idx, (_, tc))| {
                let id = if tc.id.trim().is_empty() {
                    format!("toolu_{idx}")
                } else {
                    tc.id
                };
                let arguments = if !tc.arguments_raw.trim().is_empty() {
                    serde_json::from_str(&tc.arguments_raw).unwrap_or_else(|_| json!({}))
                } else {
                    tc.initial_arguments.unwrap_or_else(|| json!({}))
                };
                AiToolCall {
                    id,
                    name: tc.name,
                    arguments,
                }
            })
            .collect();

        ChatCompletionResponse {
            content: self.content,
            tokens_in: self.tokens_in,
            tokens_out: self.tokens_out,
            model: self.model,
            tool_calls,
            stop_reason: self.stop_reason,
        }
    }
}

fn process_anthropic_sse_line(
    raw_line: &str,
    acc: &mut AnthropicSseAccumulator,
    on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Result<bool, AmbraError> {
    let line = raw_line.trim_end_matches(&['\r', '\n'][..]).trim();
    if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
        return Ok(false);
    }
    let Some(data) = line.strip_prefix("data:").map(str::trim_start) else {
        return Ok(false);
    };
    if data.is_empty() {
        return Ok(false);
    }

    let parsed: Value = serde_json::from_str(data)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON in Anthropic SSE chunk: {e}")))?;

    let event_type = parsed.get("type").and_then(Value::as_str).unwrap_or("");
    match event_type {
        "message_start" => {
            if let Some(msg) = parsed.get("message") {
                if let Some(model) = msg.get("model").and_then(Value::as_str) {
                    acc.model = model.to_string();
                }
                if let Some(in_tok) = msg
                    .get("usage")
                    .and_then(|u| u.get("input_tokens"))
                    .and_then(Value::as_u64)
                {
                    acc.tokens_in = in_tok as u32;
                }
            }
        }
        "content_block_start" => {
            let block_idx = parsed.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            if let Some(cb) = parsed.get("content_block") {
                if cb.get("type").and_then(Value::as_str) == Some("tool_use") {
                    let id = cb
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let name = cb
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let initial_arguments = cb
                        .get("input")
                        .filter(|v| v.as_object().is_some_and(|m| !m.is_empty()))
                        .cloned();
                    acc.tool_blocks.push((
                        block_idx,
                        PartialToolCallAcc {
                            id,
                            name,
                            arguments_raw: String::new(),
                            initial_arguments,
                        },
                    ));
                }
            }
        }
        "content_block_delta" => {
            let block_idx = parsed.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            if let Some(delta) = parsed.get("delta") {
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str) {
                            if !text.is_empty() {
                                acc.content.push_str(text);
                                let _ = on_delta.send(text.to_string());
                            }
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(part) = delta.get("partial_json").and_then(Value::as_str) {
                            if let Some((_, tc)) = acc
                                .tool_blocks
                                .iter_mut()
                                .rev()
                                .find(|(idx, _)| *idx == block_idx)
                            {
                                tc.arguments_raw.push_str(part);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        "message_delta" => {
            if let Some(stop) = parsed
                .get("delta")
                .and_then(|d| d.get("stop_reason"))
                .and_then(Value::as_str)
            {
                acc.stop_reason = Some(stop.to_string());
            }
            if let Some(out_tok) = parsed
                .get("usage")
                .and_then(|u| u.get("output_tokens"))
                .and_then(Value::as_u64)
            {
                acc.tokens_out = out_tok as u32;
            }
        }
        "message_stop" => return Ok(true),
        "error" => {
            let err_msg = parsed
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Anthropic stream error");
            return Err(AmbraError::AiProvider(format!(
                "Anthropic stream error: {err_msg}"
            )));
        }
        _ => {}
    }

    Ok(false)
}

async fn read_ollama_ndjson_stream(
    mut resp: reqwest::Response,
    fallback_model: &str,
    on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Result<ChatCompletionResponse, AmbraError> {
    let mut acc = OllamaNdjsonAccumulator {
        model: fallback_model.to_string(),
        ..Default::default()
    };
    let mut buffer = Vec::new();

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| AmbraError::AiProvider(format!("Ollama stream read failed: {e}")))?
    {
        buffer.extend_from_slice(&chunk);
        while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            if process_ollama_ndjson_line(&line, &mut acc, on_delta)? {
                return Ok(acc.into_response());
            }
        }
    }

    if !buffer.is_empty() {
        let line = String::from_utf8_lossy(&buffer);
        let _ = process_ollama_ndjson_line(&line, &mut acc, on_delta)?;
    }

    Ok(acc.into_response())
}

#[derive(Default)]
struct OllamaNdjsonAccumulator {
    content: String,
    tokens_in: u32,
    tokens_out: u32,
    model: String,
    tool_calls: Vec<AiToolCall>,
    stop_reason: Option<String>,
}

impl OllamaNdjsonAccumulator {
    fn into_response(self) -> ChatCompletionResponse {
        ChatCompletionResponse {
            content: self.content,
            tokens_in: self.tokens_in,
            tokens_out: self.tokens_out,
            model: self.model,
            tool_calls: self.tool_calls,
            stop_reason: self.stop_reason,
        }
    }
}

fn process_ollama_ndjson_line(
    raw_line: &str,
    acc: &mut OllamaNdjsonAccumulator,
    on_delta: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Result<bool, AmbraError> {
    let line = raw_line.trim_end_matches(&['\r', '\n'][..]).trim();
    if line.is_empty() {
        return Ok(false);
    }

    let parsed: Value = serde_json::from_str(line)
        .map_err(|e| AmbraError::AiProvider(format!("Invalid JSON in Ollama stream chunk: {e}")))?;
    if let Some(err_msg) = parsed.get("error").and_then(Value::as_str) {
        return Err(AmbraError::AiProvider(format!(
            "Ollama stream error: {err_msg}"
        )));
    }

    if let Some(model) = parsed.get("model").and_then(Value::as_str) {
        acc.model = model.to_string();
    }
    if let Some(msg) = parsed.get("message") {
        if let Some(delta) = msg.get("content").and_then(Value::as_str) {
            if !delta.is_empty() {
                acc.content.push_str(delta);
                let _ = on_delta.send(delta.to_string());
            }
        }
        if let Some(tc_arr) = msg.get("tool_calls").and_then(Value::as_array) {
            for item in tc_arr {
                if let Some(func) = item.get("function") {
                    if let Some(name) = func
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let next_idx = acc.tool_calls.len();
                        let id = item
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("ollama_call_{next_idx}"));
                        let arguments = parse_tool_arguments_value(func.get("arguments"));
                        acc.tool_calls.push(AiToolCall {
                            id,
                            name: name.to_string(),
                            arguments,
                        });
                    }
                }
            }
        }
    }
    if parsed.get("done").and_then(Value::as_bool) == Some(true) {
        if let Some(reason) = parsed.get("done_reason").and_then(Value::as_str) {
            acc.stop_reason = Some(reason.to_string());
        }
        if let Some(in_tok) = parsed.get("prompt_eval_count").and_then(Value::as_u64) {
            acc.tokens_in = in_tok as u32;
        }
        if let Some(out_tok) = parsed.get("eval_count").and_then(Value::as_u64) {
            acc.tokens_out = out_tok as u32;
        }
        return Ok(true);
    }

    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn openai_slot(base_url: String) -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Openai,
            base_url,
            model: "gpt-4o-mini".to_string(),
            enabled: true,
        }
    }

    fn anthropic_slot(base_url: String) -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Anthropic,
            base_url,
            model: "claude-3-5-sonnet-latest".to_string(),
            enabled: true,
        }
    }

    fn ollama_slot(base_url: String) -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url,
            model: "qwen2.5:7b".to_string(),
            enabled: true,
        }
    }

    async fn spawn_mock_http_server(
        routes: Vec<(&'static str, u16, &'static str, String)>,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        let handle = tokio::spawn(async move {
            let mut captured = Vec::new();
            for _ in 0..routes.len() {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut expected_body_len = 0usize;
                let mut header_end = None;

                loop {
                    let n = socket.read(&mut tmp).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let headers = String::from_utf8_lossy(&buf[..pos + 4]);
                            for line in headers.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        expected_body_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if buf.len() >= end + expected_body_len {
                            break;
                        }
                    }
                }

                let req_str = String::from_utf8_lossy(&buf).to_string();
                let first_line = req_str.lines().next().unwrap_or("");
                let req_path = first_line.split_whitespace().nth(1).unwrap_or("");
                captured.push(req_str.clone());

                let (_, status, content_type, body) = routes
                    .iter()
                    .find(|(path, _, _, _)| *path == req_path)
                    .cloned()
                    .unwrap_or((
                        "",
                        404,
                        "application/json",
                        "{\"error\":\"not found\"}".to_string(),
                    ));

                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    500 => "Internal Server Error",
                    _ => "Error",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
            captured
        });

        (base_url, handle)
    }

    #[test]
    fn payload_builders_construct_provider_specific_shapes() {
        let req = ChatCompletionRequest {
            slot: AiSlotKind::Vision,
            messages: vec![
                ChatMessageInput::text("system", "Be concise."),
                ChatMessageInput::with_image("user", "Describe this", "AAAA"),
            ],
            temperature: Some(0.2),
            max_tokens: Some(512),
            json_mode: true,
            tools: Vec::new(),
        };

        let oa = build_openai_chat_payload(&openai_slot("http://localhost".into()), &req, true);
        assert_eq!(oa["model"], "gpt-4o-mini");
        assert_eq!(oa["stream"], true);
        assert_eq!(oa["response_format"]["type"], "json_object");
        assert_eq!(
            oa["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/jpeg;base64,AAAA"
        );

        let ant =
            build_anthropic_chat_payload(&anthropic_slot("http://localhost".into()), &req, false);
        assert_eq!(ant["system"], "Be concise.");
        assert_eq!(ant["messages"].as_array().unwrap().len(), 1);
        assert_eq!(ant["messages"][0]["role"], "user");
        assert_eq!(ant["messages"][0]["content"][0]["type"], "image");
        assert_eq!(ant["messages"][0]["content"][0]["source"]["data"], "AAAA");
        assert_eq!(ant["max_tokens"], 512);

        let ol = build_ollama_chat_payload(&ollama_slot("http://localhost".into()), &req, true);
        assert_eq!(ol["format"], "json");
        assert_eq!(ol["stream"], true);
        assert_eq!(ol["messages"][1]["images"][0], "AAAA");
        assert_eq!(ol["options"]["num_predict"], 512);
    }

    #[test]
    fn parses_sse_and_ollama_streams_and_tags() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut oa_acc = OpenAiSseAccumulator {
            model: "gpt-4o-mini".into(),
            ..Default::default()
        };
        assert!(!process_openai_sse_line(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}",
            &mut oa_acc,
            &tx
        )
        .unwrap());
        assert!(!process_openai_sse_line(
            "data: {\"choices\":[{\"delta\":{\"content\":\"世界\"}}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}",
            &mut oa_acc,
            &tx
        )
        .unwrap());
        assert!(process_openai_sse_line("data: [DONE]", &mut oa_acc, &tx).unwrap());
        assert_eq!(oa_acc.content, "你好世界");
        assert_eq!(oa_acc.tokens_in, 10);
        assert_eq!(oa_acc.tokens_out, 2);
        assert_eq!(rx.try_recv().unwrap(), "你好");
        assert_eq!(rx.try_recv().unwrap(), "世界");

        let (tx2, mut rx2) = tokio::sync::mpsc::unbounded_channel();
        let mut ant_acc = AnthropicSseAccumulator::default();
        assert!(!process_anthropic_sse_line("event: message_start", &mut ant_acc, &tx2).unwrap());
        assert!(!process_anthropic_sse_line(
            "data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-3-5-sonnet\",\"usage\":{\"input_tokens\":21}}}",
            &mut ant_acc,
            &tx2
        )
        .unwrap());
        assert!(!process_anthropic_sse_line(
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}",
            &mut ant_acc,
            &tx2
        )
        .unwrap());
        assert!(!process_anthropic_sse_line(
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":7}}",
            &mut ant_acc,
            &tx2
        )
        .unwrap());
        assert!(process_anthropic_sse_line(
            "data: {\"type\":\"message_stop\"}",
            &mut ant_acc,
            &tx2
        )
        .unwrap());
        assert_eq!(ant_acc.content, "Hello");
        assert_eq!(ant_acc.tokens_in, 21);
        assert_eq!(ant_acc.tokens_out, 7);
        assert_eq!(rx2.try_recv().unwrap(), "Hello");

        let tags_json = r#"{
            "models": [
                {
                    "name": "qwen2.5vl:7b",
                    "size": 5000000000,
                    "modified_at": "2026-01-01T00:00:00Z",
                    "details": { "family": "qwen25vl", "families": ["qwen25vl", "clip"], "parameter_size": "7.6B" }
                },
                {
                    "name": "nomic-embed-text:latest",
                    "size": 274000000,
                    "details": { "family": "nomic-bert", "parameter_size": "137M" }
                }
            ]
        }"#;
        let tags = parse_ollama_tags(tags_json).unwrap();
        assert_eq!(tags.len(), 2);
        assert!(tags[0].supports_vision);
        assert_eq!(tags[0].parameter_size.as_deref(), Some("7.6B"));
        assert!(!tags[1].supports_vision);
    }

    #[tokio::test]
    async fn disabled_and_unconfigured_slots_fail_cleanly_without_secret_leaks() {
        let client = HttpAiClient::new().unwrap();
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
            client.complete_chat(&disabled, None, req.clone()).await,
            Err(AmbraError::AiProvider(_))
        ));
        assert!(!client.test_connection(&disabled, None).await.ok);

        let fake_secret = format!("{}-{}{}", "sk", "proj", "1234567890abcdefghij");
        let sanitized = sanitize_error_message(
            &format!("Auth failed for key {fake_secret}"),
            Some(&fake_secret),
        );
        assert!(!sanitized.contains(&fake_secret));
        assert!(sanitized.contains("[REDACTED]"));

        // Anthropic without API key fails cleanly before making any HTTP call
        let ant = anthropic_slot("http://127.0.0.1:9".into());
        assert!(matches!(
            client.complete_chat(&ant, None, req).await,
            Err(AmbraError::AiProvider(_))
        ));
    }

    #[tokio::test]
    async fn http_client_roundtrips_against_local_mock_servers() {
        let client = HttpAiClient::new().unwrap();
        let fake_key = format!("{}-{}", "testkey", "9876543210");

        // 1. OpenAI chat + stream + embeddings + models
        let (oa_base, oa_handle) = spawn_mock_http_server(vec![
            (
                "/chat/completions",
                200,
                "text/event-stream",
                "data: {\"model\":\"gpt-4o-mini\",\"choices\":[{\"delta\":{\"content\":\"Hi \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Ambra\"}}],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n".to_string(),
            ),
            (
                "/embeddings",
                200,
                "application/json",
                "{\"data\":[{\"index\":1,\"embedding\":[0.0,1.0]},{\"index\":0,\"embedding\":[1.0,0.0]}]}".to_string(),
            ),
            (
                "/models",
                200,
                "application/json",
                "{\"data\":[{\"id\":\"gpt-4o-mini\"}]}".to_string(),
            ),
        ])
        .await;

        let oa = openai_slot(oa_base);
        let req = ChatCompletionRequest {
            slot: AiSlotKind::Chat,
            messages: vec![ChatMessageInput::text("user", "hello")],
            temperature: Some(0.5),
            max_tokens: Some(64),
            json_mode: false,
            tools: Vec::new(),
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let streamed = client
            .complete_chat_stream(&oa, Some(&fake_key), req, tx)
            .await
            .unwrap();
        assert_eq!(streamed.content, "Hi Ambra");
        assert_eq!(rx.try_recv().unwrap(), "Hi ");
        assert_eq!(rx.try_recv().unwrap(), "Ambra");

        let vecs = client
            .embed(&oa, Some(&fake_key), vec!["a".into(), "b".into()])
            .await
            .unwrap();
        assert_eq!(vecs, vec![vec![1.0, 0.0], vec![0.0, 1.0]]);

        let conn = client.test_connection(&oa, Some(&fake_key)).await;
        assert!(conn.ok);
        assert_eq!(conn.models, vec!["gpt-4o-mini"]);
        let captured_oa = oa_handle.await.unwrap();
        assert!(captured_oa[0].contains(&format!("Bearer {fake_key}")));

        // 2. Anthropic SSE + headers
        let (ant_base, ant_handle) = spawn_mock_http_server(vec![(
            "/v1/messages",
            200,
            "text/event-stream",
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-3-5-sonnet-latest\",\"usage\":{\"input_tokens\":14}}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Anthropic OK\"}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":3}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n".to_string(),
        )])
        .await;
        let ant = anthropic_slot(ant_base);
        let (tx_a, mut rx_a) = tokio::sync::mpsc::unbounded_channel();
        let ant_res = client
            .complete_chat_stream(
                &ant,
                Some(&fake_key),
                ChatCompletionRequest {
                    slot: AiSlotKind::Chat,
                    messages: vec![
                        ChatMessageInput::text("system", "sys"),
                        ChatMessageInput::text("user", "ping"),
                    ],
                    temperature: None,
                    max_tokens: Some(128),
                    json_mode: false,
                    tools: Vec::new(),
                },
                tx_a,
            )
            .await
            .unwrap();
        assert_eq!(ant_res.content, "Anthropic OK");
        assert_eq!(ant_res.tokens_in, 14);
        assert_eq!(ant_res.tokens_out, 3);
        assert_eq!(rx_a.try_recv().unwrap(), "Anthropic OK");
        let captured_ant = ant_handle.await.unwrap();
        let lower_headers = captured_ant[0].to_ascii_lowercase();
        assert!(lower_headers.contains("anthropic-version: 2023-06-01"));
        assert!(captured_ant[0].contains(&fake_key));

        // 3. Ollama NDJSON + /api/embed fallback to /api/embeddings + /api/tags
        let (ol_base, _ol_handle) = spawn_mock_http_server(vec![
            (
                "/api/chat",
                200,
                "application/x-ndjson",
                "{\"model\":\"qwen2.5:7b\",\"message\":{\"role\":\"assistant\",\"content\":\"Ol\"},\"done\":false}\n{\"model\":\"qwen2.5:7b\",\"message\":{\"role\":\"assistant\",\"content\":\"lama\"},\"done\":true,\"prompt_eval_count\":9,\"eval_count\":4}\n".to_string(),
            ),
            (
                "/api/embed",
                404,
                "application/json",
                "{\"error\":\"not found\"}".to_string(),
            ),
            (
                "/api/embeddings",
                200,
                "application/json",
                "{\"embedding\":[0.25,0.75]}".to_string(),
            ),
            (
                "/api/tags",
                200,
                "application/json",
                "{\"models\":[{\"name\":\"qwen2.5vl:7b\",\"size\":5000,\"details\":{\"families\":[\"clip\"],\"parameter_size\":\"7B\"}}]}".to_string(),
            ),
        ])
        .await;
        let ol = ollama_slot(ol_base.clone());
        let (tx_o, mut rx_o) = tokio::sync::mpsc::unbounded_channel();
        let ol_res = client
            .complete_chat_stream(
                &ol,
                None,
                ChatCompletionRequest {
                    slot: AiSlotKind::Chat,
                    messages: vec![ChatMessageInput::text("user", "hi")],
                    temperature: None,
                    max_tokens: None,
                    json_mode: true,
                    tools: Vec::new(),
                },
                tx_o,
            )
            .await
            .unwrap();
        assert_eq!(ol_res.content, "Ollama");
        assert_eq!(ol_res.tokens_in, 9);
        assert_eq!(ol_res.tokens_out, 4);
        assert_eq!(rx_o.try_recv().unwrap(), "Ol");
        assert_eq!(rx_o.try_recv().unwrap(), "lama");

        let ol_vecs = client.embed(&ol, None, vec!["hello".into()]).await.unwrap();
        assert_eq!(ol_vecs, vec![vec![0.25, 0.75]]);

        let detected = client.detect_local_ollama(&ol_base).await.unwrap();
        assert_eq!(detected.len(), 1);
        assert!(detected[0].supports_vision);
        let core_info: CoreOllamaModelInfo = detected[0].clone().into();
        assert_eq!(core_info.name, "qwen2.5vl:7b");
    }

    #[tokio::test]
    async fn http_client_handles_non_streaming_and_redacts_http_errors() {
        let client = HttpAiClient::new().unwrap();
        let fake_key = format!("{}-{}{}", "sk", "live", "abcdef1234567890ghij");

        let (base, _handle) = spawn_mock_http_server(vec![
            (
                "/chat/completions",
                200,
                "application/json",
                "{\"model\":\"gpt-4o-mini\",\"choices\":[{\"message\":{\"content\":\"non-stream ok\"}}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}".to_string(),
            ),
            (
                "/v1/messages",
                500,
                "application/json",
                format!("{{\"error\":{{\"message\":\"rejected {fake_key}\"}}}}"),
            ),
            (
                "/api/chat",
                200,
                "application/json",
                "{\"model\":\"qwen2.5:7b\",\"message\":{\"role\":\"assistant\",\"content\":\"ollama ok\"},\"prompt_eval_count\":4,\"eval_count\":2}".to_string(),
            ),
            (
                "/api/embed",
                200,
                "application/json",
                "{\"embeddings\":[[0.5,0.5],[0.1,0.9]]}".to_string(),
            ),
        ])
        .await;

        let req = ChatCompletionRequest {
            slot: AiSlotKind::Chat,
            messages: vec![ChatMessageInput::text("user", "hello")],
            temperature: None,
            max_tokens: Some(32),
            json_mode: false,
            tools: Vec::new(),
        };

        let oa_res = client
            .complete_chat(&openai_slot(base.clone()), Some(&fake_key), req.clone())
            .await
            .unwrap();
        assert_eq!(oa_res.content, "non-stream ok");
        assert_eq!(oa_res.tokens_in, 3);

        let ant_err = client
            .complete_chat(&anthropic_slot(base.clone()), Some(&fake_key), req.clone())
            .await
            .unwrap_err();
        let err_str = ant_err.to_string();
        assert!(!err_str.contains(&fake_key));

        let ol_res = client
            .complete_chat(&ollama_slot(base.clone()), None, req)
            .await
            .unwrap();
        assert_eq!(ol_res.content, "ollama ok");

        let ol_vecs = client
            .embed(&ollama_slot(base), None, vec!["x".into(), "y".into()])
            .await
            .unwrap();
        assert_eq!(ol_vecs, vec![vec![0.5, 0.5], vec![0.1, 0.9]]);
    }

    #[test]
    fn tool_calling_payloads_and_streams_roundtrip_across_providers() {
        let tool_decl = AiToolDeclaration {
            name: "vault_search".to_string(),
            description: "Search notes".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"]
            }),
        };
        let tc = AiToolCall {
            id: "call_1".to_string(),
            name: "vault_search".to_string(),
            arguments: json!({ "query": "Ambra" }),
        };
        let req = ChatCompletionRequest {
            slot: AiSlotKind::Chat,
            messages: vec![
                ChatMessageInput::text("user", "search Ambra"),
                ChatMessageInput::assistant_tool_calls("", vec![tc.clone()]),
                ChatMessageInput::tool_result("call_1", "vault_search", "Found Welcome.md"),
            ],
            temperature: Some(0.2),
            max_tokens: Some(256),
            json_mode: true,
            tools: vec![tool_decl],
        };

        let oa = build_openai_chat_payload(&openai_slot("http://localhost".into()), &req, false);
        assert_eq!(oa["tools"][0]["function"]["name"], "vault_search");
        assert!(oa.get("response_format").is_none());
        assert_eq!(oa["messages"][1]["tool_calls"][0]["id"], "call_1");
        assert_eq!(oa["messages"][2]["role"], "tool");

        let ant =
            build_anthropic_chat_payload(&anthropic_slot("http://localhost".into()), &req, false);
        assert_eq!(ant["tools"][0]["name"], "vault_search");
        assert_eq!(ant["messages"][1]["content"][0]["type"], "tool_use");
        assert_eq!(ant["messages"][2]["content"][0]["type"], "tool_result");

        let ol = build_ollama_chat_payload(&ollama_slot("http://localhost".into()), &req, false);
        assert_eq!(ol["tools"][0]["function"]["name"], "vault_search");
        assert!(ol.get("format").is_none());
        assert_eq!(ol["messages"][2]["tool_name"], "vault_search");

        // Streamed OpenAI tool_calls delta
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut oa_acc = OpenAiSseAccumulator::default();
        process_openai_sse_line(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_9\",\"function\":{\"name\":\"vault_search\",\"arguments\":\"{\\\"query\\\":\"}}]}}]}",
            &mut oa_acc,
            &tx,
        )
        .unwrap();
        process_openai_sse_line(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"Pi\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}",
            &mut oa_acc,
            &tx,
        )
        .unwrap();
        let oa_resp = oa_acc.into_response();
        assert_eq!(oa_resp.tool_calls.len(), 1);
        assert_eq!(oa_resp.tool_calls[0].id, "call_9");
        assert_eq!(oa_resp.tool_calls[0].arguments["query"], "Pi");
        assert_eq!(oa_resp.stop_reason.as_deref(), Some("tool_calls"));
    }
}
