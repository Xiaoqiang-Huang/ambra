use std::path::Path;

use ambra_core::config::ScreenSenseConfig;
use ambra_core::privacy::{DEFAULT_PROCESS_BLACKLIST, DEFAULT_TITLE_BLACKLIST_REGEX};
use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivacyDecision {
    Allowed,
    Blocked { tier: u8, reason: String },
}

impl PrivacyDecision {
    pub fn is_blocked(&self) -> bool {
        matches!(self, Self::Blocked { .. })
    }
}

/// 3-tier pre-capture privacy filter that runs strictly BEFORE any screen capture call.
#[derive(Debug, Clone)]
pub struct ScreenPrivacyFilter {
    process_blacklist: Vec<String>,
    title_regexes: Vec<Regex>,
}

impl Default for ScreenPrivacyFilter {
    fn default() -> Self {
        Self::from_config(&ScreenSenseConfig::default())
    }
}

impl ScreenPrivacyFilter {
    pub fn from_config(config: &ScreenSenseConfig) -> Self {
        Self::new(&config.process_blacklist, &config.title_blacklist_regex)
    }

    pub fn new(user_processes: &[String], user_title_regexes: &[String]) -> Self {
        let mut process_blacklist: Vec<String> = Vec::new();
        for raw in DEFAULT_PROCESS_BLACKLIST
            .iter()
            .copied()
            .chain(user_processes.iter().map(String::as_str))
        {
            let norm = normalize_process_token(raw);
            if !norm.is_empty() && !process_blacklist.contains(&norm) {
                process_blacklist.push(norm);
            }
        }

        let mut seen_patterns: Vec<String> = Vec::new();
        let mut title_regexes: Vec<Regex> = Vec::new();
        for raw in DEFAULT_TITLE_BLACKLIST_REGEX
            .iter()
            .copied()
            .chain(user_title_regexes.iter().map(String::as_str))
        {
            let trimmed = raw.trim();
            if trimmed.is_empty() || seen_patterns.iter().any(|p| p == trimmed) {
                continue;
            }
            seen_patterns.push(trimmed.to_string());
            if let Ok(re) = Regex::new(trimmed) {
                title_regexes.push(re);
            }
        }

        Self {
            process_blacklist,
            title_regexes,
        }
    }

    /// Evaluates Tier 1 (process blacklist), Tier 2 (title regex), and Tier 3 (active Ambra doc).
    pub fn evaluate(
        &self,
        app_name: &str,
        window_title: &str,
        active_ambra_doc_excluded: bool,
    ) -> PrivacyDecision {
        let (app_full, app_stem) = extract_process_names(app_name);

        // Tier 1: Process blacklist (case-insensitive exact/substring match)
        for blocked in &self.process_blacklist {
            if app_full == *blocked
                || app_stem == *blocked
                || app_full.contains(blocked)
                || app_stem.contains(blocked)
            {
                return PrivacyDecision::Blocked {
                    tier: 1,
                    reason: format!("Process '{app_name}' matched blacklist '{blocked}'"),
                };
            }
        }

        // Tier 2: Title regex blacklist
        for re in &self.title_regexes {
            if re.is_match(window_title) {
                return PrivacyDecision::Blocked {
                    tier: 2,
                    reason: format!("Window title matched privacy pattern '{}'", re.as_str()),
                };
            }
        }

        // Tier 3: Active Ambra foreground document protection
        if is_ambra_process(&app_full, &app_stem) && active_ambra_doc_excluded {
            return PrivacyDecision::Blocked {
                tier: 3,
                reason: "Active Ambra document is marked ai_excluded".to_string(),
            };
        }

        PrivacyDecision::Allowed
    }
}

fn normalize_process_token(raw: &str) -> String {
    let trimmed = raw.trim().to_lowercase();
    trimmed.strip_suffix(".exe").unwrap_or(&trimmed).to_string()
}

fn extract_process_names(app_name: &str) -> (String, String) {
    let trimmed = app_name.trim();
    let lower = trimmed.to_lowercase();
    let file_name = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_else(|| lower.clone());
    let stem = file_name
        .strip_suffix(".exe")
        .unwrap_or(&file_name)
        .to_string();
    (lower, stem)
}

pub fn is_ambra_process(app_full_lower: &str, app_stem_lower: &str) -> bool {
    app_stem_lower == "ambra"
        || app_full_lower == "ambra"
        || app_full_lower == "ambra.exe"
        || app_full_lower.ends_with("\\ambra.exe")
        || app_full_lower.ends_with("/ambra")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier1_blocks_default_and_user_process_blacklist() {
        let mut cfg = ScreenSenseConfig::default();
        cfg.process_blacklist.push("MyBankApp.exe".to_string());
        let filter = ScreenPrivacyFilter::from_config(&cfg);

        assert_eq!(
            filter.evaluate("1Password.exe", "Vault", false),
            PrivacyDecision::Blocked {
                tier: 1,
                reason: "Process '1Password.exe' matched blacklist '1password'".to_string(),
            }
        );
        assert!(matches!(
            filter.evaluate("C:\\Program Files\\Bitwarden\\Bitwarden.exe", "Main", false),
            PrivacyDecision::Blocked { tier: 1, .. }
        ));
        assert!(matches!(
            filter.evaluate("mybankapp", "Account Summary", false),
            PrivacyDecision::Blocked { tier: 1, .. }
        ));
        assert_eq!(
            filter.evaluate("Code.exe", "ambra-vision/src/lib.rs", false),
            PrivacyDecision::Allowed
        );
    }

    #[test]
    fn tier2_blocks_sensitive_window_titles() {
        let mut cfg = ScreenSenseConfig::default();
        cfg.title_blacklist_regex.push(r"(?i)payroll".to_string());
        let filter = ScreenPrivacyFilter::from_config(&cfg);

        for sensitive_title in [
            "New InPrivate window - Edge",
            "无痕浏览",
            "Chrome Incognito",
            "编辑 .env - VS Code",
            "用户密码设置",
            "登录 - 招商银行",
            "Q4 Payroll Sheet",
        ] {
            assert!(
                matches!(
                    filter.evaluate("msedge.exe", sensitive_title, false),
                    PrivacyDecision::Blocked { tier: 2, .. }
                ),
                "Expected title '{sensitive_title}' to be blocked"
            );
        }
    }

    #[test]
    fn tier3_blocks_ambra_when_active_doc_is_ai_excluded() {
        let filter = ScreenPrivacyFilter::default();

        assert!(matches!(
            filter.evaluate("ambra.exe", "Ambra - Journal", true),
            PrivacyDecision::Blocked { tier: 3, .. }
        ));
        assert!(matches!(
            filter.evaluate("Ambra", "Ambra - Daily Reflection", true),
            PrivacyDecision::Blocked { tier: 3, .. }
        ));
        assert_eq!(
            filter.evaluate("ambra.exe", "Ambra - Architecture", false),
            PrivacyDecision::Allowed
        );
    }

    #[test]
    fn mixed_case_env_inprivate_password_and_nested_ambra_path_are_blocked() {
        let filter = ScreenPrivacyFilter::default();

        for (app, title, excluded, expected_tier) in [
            ("Code.exe", ".ENV - ambra", false, 2),
            ("msedge.exe", "INPRIVATE Browsing", false, 2),
            ("msedge.exe", "inprivate window", false, 2),
            ("chrome.exe", "导出密码备份", false, 2),
            (
                "C:\\Users\\demo\\AppData\\Local\\Ambra\\ambra.exe",
                "Ambra - Journal",
                true,
                3,
            ),
        ] {
            let decision = filter.evaluate(app, title, excluded);
            assert_eq!(
                decision,
                PrivacyDecision::Blocked {
                    tier: expected_tier,
                    reason: match decision {
                        PrivacyDecision::Blocked { ref reason, .. } => reason.clone(),
                        PrivacyDecision::Allowed => String::new(),
                    }
                },
                "Expected tier {expected_tier} block for ({app}, {title}, {excluded})"
            );
        }
    }
}
