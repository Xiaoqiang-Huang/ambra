use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(tag = "code", content = "message")]
pub enum AmbraError {
    #[error("Vault path invalid or inaccessible: {0}")]
    VaultIo(String),
    #[error("Path traversal rejected: {0}")]
    PathSecurityViolation(String),
    #[error("Database error: {0}")]
    Database(String),
    #[error("AI provider request failed: {0}")]
    AiProvider(String),
    #[error("Daily budget exceeded for bucket: {0}")]
    BudgetExceeded(String),
    #[error("Screen sense requires explicit user consent before enabling")]
    ScreenSenseConsentRequired,
    #[error("Screen capture unavailable on current platform: {0}")]
    ScreenCaptureUnavailable(String),
    #[error("Invalid input: {0}")]
    Validation(String),
    #[error("Customization pack I/O failed: {0}")]
    PackIo(String),
}
