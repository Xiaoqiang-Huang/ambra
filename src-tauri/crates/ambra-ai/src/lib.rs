pub mod budget;
pub mod client;
pub mod mock;
pub mod ocr_blackout;

pub use budget::{
    bucket_label, BudgetGuard, CircuitBreaker, CircuitBreakerSnapshot, DEFAULT_BASE_BACKOFF_SECS,
    DEFAULT_FAILURE_THRESHOLD, DEFAULT_MAX_BACKOFF_SECS,
};
pub use client::{
    AiClient, AiProvider, AiSlotKind, AiToolCall, AiToolDeclaration, ChatCompletionRequest,
    ChatCompletionResponse, ChatMessageInput, ConnectionTestResult, HttpAiClient, OllamaModelInfo,
};
pub use mock::{deterministic_embedding, MockAiClient, MockCallCounts, DEFAULT_MOCK_EMBEDDING_DIM};
pub use ocr_blackout::{
    blackout_sensitive_image_base64, default_ocr_engine, ImageBlackoutOutcome, OcrEngineTrait,
    OcrLineBox, OcrWordBox,
};
