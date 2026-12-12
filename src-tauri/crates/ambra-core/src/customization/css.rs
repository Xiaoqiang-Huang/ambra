//! Conservative sanitizer for user-supplied theme stylesheets.
//!
//! Theme CSS is injected into the webview as a `<style>` element, so it can never execute
//! script, but it could still try to exfiltrate data through remote `url()` loads or pull in
//! foreign stylesheets. The sanitizer therefore:
//! - strips every `@import` rule and `@charset`/`@namespace` at-rule,
//! - removes CSS escape sequences (`\`), which could otherwise disguise `url(` tokens,
//! - neutralizes `url(...)` targets that are remote (`http:`, `https:`, `//`), scripted
//!   (`javascript:`, `vbscript:`), local-file (`file:`) or escaping the pack (`..`, absolute),
//! - blanks quoted strings that point at remote/scripted URLs (e.g. inside `image-set()`).
//!
//! Relative `url()` targets inside the pack are kept as `url("relative/path")`; the frontend
//! resolves them against the pack folder through the Tauri asset protocol.

use regex::Regex;
use std::sync::OnceLock;

/// Maximum accepted stylesheet size (bytes).
pub const MAX_THEME_CSS_BYTES: usize = 256 * 1024;

fn import_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)@(import|charset|namespace)\b[^;{}]*;?"#).expect("valid import regex")
    })
}

fn url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)url\(\s*("[^"]*"|'[^']*'|[^)]*?)\s*\)"#).expect("valid url regex")
    })
}

fn string_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#""[^"]*"|'[^']*'"#).expect("valid string regex"))
}

fn is_dangerous_target(target: &str) -> bool {
    let lower = target.trim().to_ascii_lowercase();
    let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    compact.starts_with("http:")
        || compact.starts_with("https:")
        || compact.starts_with("//")
        || compact.starts_with("javascript:")
        || compact.starts_with("vbscript:")
        || compact.starts_with("file:")
        || compact.starts_with("ftp:")
        || compact.starts_with("ws:")
        || compact.starts_with("wss:")
}

fn is_safe_relative(target: &str) -> bool {
    let t = target.trim();
    if t.is_empty() || t.starts_with('/') || t.contains(':') {
        return false;
    }
    !t.split('/').any(|seg| seg == ".." || seg == ".")
}

fn rewrite_url(target_raw: &str) -> String {
    let target = target_raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim();
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("data:image/") && !lower.starts_with("data:image/svg") {
        return format!("url(\"{target}\")");
    }
    if is_dangerous_target(target) || !is_safe_relative(target) {
        return "none".to_string();
    }
    format!("url(\"{target}\")")
}

/// Sanitizes theme CSS; see module docs for the exact rules.
pub fn sanitize_theme_css(input: &str) -> String {
    let mut css: String = input.chars().take(MAX_THEME_CSS_BYTES).collect();
    css = css.replace('\\', "");
    css = css.replace("</", "");
    css = import_re().replace_all(&css, "").into_owned();
    css = url_re()
        .replace_all(&css, |caps: &regex::Captures<'_>| rewrite_url(&caps[1]))
        .into_owned();
    css = string_re()
        .replace_all(&css, |caps: &regex::Captures<'_>| {
            let inner = &caps[0][1..caps[0].len() - 1];
            if is_dangerous_target(inner) {
                "\"\"".to_string()
            } else {
                caps[0].to_string()
            }
        })
        .into_owned();
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_imports_and_remote_urls() {
        let css = r#"@import url("https://evil.example/x.css");
@IMPORT 'foo.css';
.a { background: url(https://evil.example/p.png); }
.b { background: url('//evil.example/p.png'); }
.c { background: url("javascript:alert(1)"); }
.d { background: url(img/bg.png); }
.e { background: url("../secret.png"); }
.f { background: url(C:/Windows/x.png); }
.g { background-image: image-set("https://evil.example/a.png" 1x); }
.h { background: url("data:image/png;base64,AAAA"); }
.i { background: url("data:image/svg+xml,<svg/>"); }"#;
        let out = sanitize_theme_css(css);
        assert!(!out.to_lowercase().contains("@import"));
        assert!(!out.contains("evil.example"));
        assert!(!out.contains("javascript"));
        assert!(out.contains(r#"url("img/bg.png")"#));
        assert!(!out.contains("secret.png"));
        assert!(!out.contains("Windows"));
        assert!(out.contains("data:image/png;base64,AAAA"));
        assert!(!out.contains("svg+xml"));
    }

    #[test]
    fn removes_escapes_and_style_breakouts() {
        let out =
            sanitize_theme_css(r".x { background: u\72l(http://evil/a.png) } </style><script>");
        assert!(!out.contains('\\'));
        assert!(!out.contains("</"));
        assert!(!out.contains("url(http"));
    }

    #[test]
    fn keeps_plain_css() {
        let css = ".ambra-workbench { border-radius: 12px; color: #fff; }";
        assert_eq!(sanitize_theme_css(css), css);
    }
}
