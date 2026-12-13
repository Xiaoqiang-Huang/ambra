pub mod config;
pub mod customization;
pub mod dto;
pub mod error;
pub mod path_guard;
pub mod privacy;
pub mod privacy_shield;

pub use config::{
    validate_cache_isolation, AiProviderKind, AiSlotConfig, AiSlotsConfig, AppConfig, AppPaths,
    BrowserBridgeConfig, BudgetConfig, CompanionConfig, LanguageCode, MemoryConfig,
    PrivacyRedactionConfig, RelationMode, ScreenSenseConfig, ScreenStorageMode, ThemeMode,
};
pub use error::AmbraError;
pub use path_guard::{resolve_safe_vault_path, resolve_safe_vault_path_with_options};
pub use privacy::{
    redact_secrets, FocusSnapshot, ScreenStateReader, DEFAULT_PROCESS_BLACKLIST,
    DEFAULT_TITLE_BLACKLIST_REGEX,
};
pub use privacy_shield::{
    is_local_ai_endpoint, MaskTextResult, PrivacyShield, RedactAction, RedactKind,
    RedactionAuditEntry, RedactionHitDto, SensitiveSpan, StreamUnmasker,
};

pub fn new_prefixed_id(prefix: &str) -> String {
    format!("{prefix}_{}", ulid::Ulid::new())
}
