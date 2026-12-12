use std::sync::OnceLock;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::AmbraError;

pub const DEFAULT_PROCESS_BLACKLIST: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "keepassxc",
    "enpass",
    "lastpass",
    "dashlane",
    "lockapp",
    "credentialuibroker",
    "consent",
    "cmb",
    "icbc",
    "ccb",
    "alipay",
    "wechatpay",
];

pub const DEFAULT_TITLE_BLACKLIST_REGEX: &[&str] = &[
    r"(?i)(无痕|InPrivate|Incognito|Private|密码|password|login|登录|验证码|银行|支付|\.env|secret|token)",
    r"(?i)(1password|bitwarden|keepass|keychain|credential)",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FocusSnapshot {
    pub app_name: String,
    pub window_title: String,
    pub idle_sec: u32,
    pub is_fullscreen: bool,
    pub focus_score: u8,
    pub stuck_signal: bool,
    pub active_ambra_doc_excluded: bool,
    pub captured_at: DateTime<Utc>,
}

impl Default for FocusSnapshot {
    fn default() -> Self {
        Self {
            app_name: String::new(),
            window_title: String::new(),
            idle_sec: 0,
            is_fullscreen: false,
            focus_score: 0,
            stuck_signal: false,
            active_ambra_doc_excluded: false,
            captured_at: Utc::now(),
        }
    }
}

#[async_trait]
pub trait ScreenStateReader: Send + Sync {
    async fn current_focus_snapshot(&self) -> Result<FocusSnapshot, AmbraError>;
}

pub fn redact_secrets(input: &str) -> String {
    static SECRET_PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let patterns = SECRET_PATTERNS.get_or_init(|| {
        vec![
            (
                Regex::new(r"sk-[A-Za-z0-9_-]{20,}").expect("valid regex"),
                "[REDACTED_API_KEY]",
            ),
            (
                Regex::new(r"ghp_[A-Za-z0-9]{30,}").expect("valid regex"),
                "[REDACTED_GITHUB_TOKEN]",
            ),
            (
                Regex::new(r"(?i)(bearer\s+)[A-Za-z0-9._\-]{16,}").expect("valid regex"),
                "${1}[REDACTED_TOKEN]",
            ),
            (
                Regex::new(
                    r"-----BEGIN (RSA|EC|OPENSSH|PRIVATE) KEY-----[\s\S]*?-----END (RSA|EC|OPENSSH|PRIVATE) KEY-----",
                )
                .expect("valid regex"),
                "[REDACTED_PRIVATE_KEY]",
            ),
        ]
    });

    let mut out = input.to_string();
    for (re, replacement) in patterns {
        out = re.replace_all(&out, *replacement).into_owned();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_secret_patterns() {
        let sk_prefix = format!("{}-{}", "sk", "proj");
        let sk_dummy = format!("{sk_prefix}{}", "1234567890abcdefghij");
        let ghp_dummy = format!("{}_{}", "ghp", "1234567890".repeat(4));
        let raw = format!("key={sk_dummy} token={ghp_dummy}");
        let redacted = redact_secrets(&raw);
        assert!(!redacted.contains(&sk_dummy));
        assert!(!redacted.contains(&ghp_dummy));
        assert!(redacted.contains("[REDACTED_API_KEY]"));
        assert!(redacted.contains("[REDACTED_GITHUB_TOKEN]"));
    }

    #[test]
    fn default_title_regex_compiles_and_matches_sensitive_titles() {
        let re = Regex::new(DEFAULT_TITLE_BLACKLIST_REGEX[0]).unwrap();
        assert!(re.is_match("New InPrivate window"));
        assert!(re.is_match("密码管理 - Vault"));
        assert!(re.is_match("editing .env file"));
        assert!(!re.is_match("Ambra Architecture Notes"));
    }
}
