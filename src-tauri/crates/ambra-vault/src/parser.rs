use std::collections::HashSet;
use std::path::Path;

use crate::chunker::{chunk_markdown_body, sha256_hex_str, ParsedChunk};
use crate::wikilinks::{
    extract_wikilinks, find_code_spans, find_fenced_code_blocks, is_inside_spans,
    normalize_rel_path, split_frontmatter_raw, ParsedLink,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedVaultDoc {
    pub path: String,
    pub title: String,
    pub frontmatter_json: String,
    pub tags: Vec<String>,
    pub ai_excluded: bool,
    pub word_count: usize,
    pub content_hash: String,
    pub mtime_ms: i64,
    pub chunks: Vec<ParsedChunk>,
    pub links: Vec<ParsedLink>,
}

pub(crate) fn content_hash_hex(content: &str) -> String {
    let normalized = content.replace("\r\n", "\n");
    sha256_hex_str(&normalized)
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF
            | 0x3400..=0x4DBF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B73F
            | 0x2B740..=0x2B81F
            | 0x2B820..=0x2CEAF
            | 0xF900..=0xFAFF
            | 0x3040..=0x309F
            | 0x30A0..=0x30FF
            | 0xAC00..=0xD7AF
    )
}

pub(crate) fn count_words(content: &str) -> usize {
    let mut count = 0usize;
    let mut in_word = false;

    for ch in content.chars() {
        if is_cjk(ch) {
            if in_word {
                count += 1;
                in_word = false;
            }
            count += 1;
        } else if ch.is_alphanumeric() {
            in_word = true;
        } else if in_word {
            count += 1;
            in_word = false;
        }
    }

    if in_word {
        count += 1;
    }

    count
}

fn extract_yaml_body(frontmatter_raw: &str) -> Option<&str> {
    if frontmatter_raw.is_empty() {
        return None;
    }
    let trimmed_bom = frontmatter_raw
        .strip_prefix('\u{FEFF}')
        .unwrap_or(frontmatter_raw);
    let after_open = trimmed_bom
        .strip_prefix("---\r\n")
        .or_else(|| trimmed_bom.strip_prefix("---\n"))?;

    // Strip the closing `---` / `...` line
    let mut end_idx = after_open.len();
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        let stripped = line.trim_end_matches(['\r', '\n']);
        if stripped == "---" || stripped == "..." {
            end_idx = offset;
            break;
        }
        offset += line.len();
    }

    Some(&after_open[..end_idx])
}

fn parse_frontmatter_json(frontmatter_raw: &str) -> serde_json::Value {
    let Some(yaml_body) = extract_yaml_body(frontmatter_raw) else {
        return serde_json::Value::Object(serde_json::Map::new());
    };

    if yaml_body.trim().is_empty() {
        return serde_json::Value::Object(serde_json::Map::new());
    }

    match serde_yaml::from_str::<serde_yaml::Value>(yaml_body) {
        Ok(yaml_val) => match serde_json::to_value(yaml_val) {
            Ok(json_val) if json_val.is_object() => json_val,
            _ => serde_json::Value::Object(serde_json::Map::new()),
        },
        Err(_) => serde_json::Value::Object(serde_json::Map::new()),
    }
}

fn normalize_tag_token(raw: &str) -> Option<String> {
    let stripped = raw.trim().trim_start_matches('#').trim();
    if stripped.is_empty() {
        return None;
    }
    Some(stripped.to_string())
}

fn extract_frontmatter_tags(fm: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(obj) = fm.as_object() else {
        return out;
    };

    for key in ["tags", "tag"] {
        if let Some(val) = obj.get(key) {
            match val {
                serde_json::Value::Array(items) => {
                    for item in items {
                        if let Some(s) = item.as_str() {
                            if let Some(tag) = normalize_tag_token(s) {
                                out.push(tag);
                            }
                        }
                    }
                }
                serde_json::Value::String(s) => {
                    for part in s.split(|c: char| c == ',' || c.is_whitespace()) {
                        if let Some(tag) = normalize_tag_token(part) {
                            out.push(tag);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    out
}

fn is_valid_tag_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '/'
}

fn extract_inline_tags(body: &str) -> Vec<String> {
    let code_spans = find_code_spans(body);
    let mut tags = Vec::new();

    for (idx, ch) in body.char_indices() {
        if ch != '#' || is_inside_spans(idx, &code_spans) {
            continue;
        }

        // Check preceding character: must be boundary (start of text, whitespace, or non-identifier/non-URL punct)
        if idx > 0 {
            if let Some(prev) = body[..idx].chars().next_back() {
                if prev.is_alphanumeric() || matches!(prev, '_' | '-' | '/' | ':' | '&' | '#') {
                    continue;
                }
            }
        }

        let after = &body[idx + 1..];
        let mut end_rel = 0usize;
        let mut has_alpha = false;
        for (rel, t_ch) in after.char_indices() {
            if is_valid_tag_char(t_ch) {
                if t_ch.is_alphabetic() {
                    has_alpha = true;
                }
                end_rel = rel + t_ch.len_utf8();
            } else {
                break;
            }
        }

        if end_rel > 0 && has_alpha {
            let candidate = after[..end_rel].trim_end_matches(['/', '-']);
            if !candidate.is_empty() && candidate.chars().any(char::is_alphabetic) {
                tags.push(candidate.to_string());
            }
        }
    }

    tags
}

fn is_excluded_tag(tag: &str) -> bool {
    let lower = tag.trim_start_matches('#').to_lowercase();
    matches!(lower.as_str(), "private" | "绝密" | "sensitive")
}

fn detect_ai_excluded(fm: &serde_json::Value, tags: &[String]) -> bool {
    if let Some(obj) = fm.as_object() {
        if let Some(ai_proc) = obj.get("ai_processing") {
            match ai_proc {
                serde_json::Value::Bool(false) => return true,
                serde_json::Value::String(s) if s.trim().eq_ignore_ascii_case("false") => {
                    return true;
                }
                _ => {}
            }
        }

        if let Some(privacy) = obj.get("privacy").and_then(|v| v.as_str()) {
            let p = privacy.trim();
            if p.eq_ignore_ascii_case("sensitive") || p.eq_ignore_ascii_case("private") {
                return true;
            }
        }
    }

    tags.iter().any(|t| is_excluded_tag(t))
}

fn extract_first_h1(body: &str) -> Option<String> {
    let normalized = body.replace("\r\n", "\n");
    let fences = find_fenced_code_blocks(&normalized);
    let mut offset = 0usize;
    let mut fence_idx = 0usize;

    for line in normalized.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();

        while fence_idx < fences.len() && line_start >= fences[fence_idx].1 {
            fence_idx += 1;
        }
        let in_fence = fence_idx < fences.len()
            && line_start >= fences[fence_idx].0
            && line_start < fences[fence_idx].1;
        if in_fence {
            continue;
        }

        let trimmed_end = line.trim_end_matches(['\r', '\n']);
        let leading = trimmed_end.bytes().take_while(|&b| b == b' ').count();
        if leading <= 3 {
            let rest = &trimmed_end[leading..];
            if let Some(after) = rest.strip_prefix("# ") {
                let heading = after.trim().trim_end_matches('#').trim();
                if !heading.is_empty() {
                    return Some(heading.to_string());
                }
            }
        }
    }

    None
}

fn extract_title(rel_path: &str, fm: &serde_json::Value, body: &str) -> String {
    if let Some(title) = fm
        .as_object()
        .and_then(|m| m.get("title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return title.to_string();
    }

    if let Some(h1) = extract_first_h1(body) {
        return h1;
    }

    Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
        .to_string()
}

pub fn parse_document(
    rel_path: &str,
    content: &str,
    mtime_ms: i64,
    all_vault_paths: &[String],
) -> ParsedVaultDoc {
    let norm_path = normalize_rel_path(rel_path);
    let (fm_raw, body) = split_frontmatter_raw(content);
    let fm_value = parse_frontmatter_json(fm_raw);
    let frontmatter_json = serde_json::to_string(&fm_value).unwrap_or_else(|_| "{}".to_string());

    let mut tags = Vec::new();
    let mut seen_tags = HashSet::new();
    for tag in extract_frontmatter_tags(&fm_value)
        .into_iter()
        .chain(extract_inline_tags(body))
    {
        let key = tag.to_lowercase();
        if seen_tags.insert(key) {
            tags.push(tag);
        }
    }

    let ai_excluded = detect_ai_excluded(&fm_value, &tags);
    let title = extract_title(&norm_path, &fm_value, body);
    let word_count = count_words(content);
    let content_hash = content_hash_hex(content);
    let chunks = chunk_markdown_body(body);
    let links = extract_wikilinks(body, all_vault_paths);

    ParsedVaultDoc {
        path: norm_path,
        title,
        frontmatter_json,
        tags,
        ai_excluded,
        word_count,
        content_hash,
        mtime_ms,
        chunks,
        links,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_ai_excluded_from_frontmatter_and_tags() {
        let doc_bool = "---\nai_processing: false\ntitle: Secret\n---\nBody\n";
        let parsed1 = parse_document("a.md", doc_bool, 100, &[]);
        assert!(parsed1.ai_excluded);
        assert_eq!(parsed1.title, "Secret");

        let doc_str = "---\nai_processing: \"false\"\n---\n# Heading\nBody\n";
        let parsed2 = parse_document("b.md", doc_str, 100, &[]);
        assert!(parsed2.ai_excluded);
        assert_eq!(parsed2.title, "Heading");

        let doc_privacy = "---\nprivacy: sensitive\n---\nBody\n";
        let parsed3 = parse_document("c.md", doc_privacy, 100, &[]);
        assert!(parsed3.ai_excluded);

        let doc_inline_zh = "# Diary\nToday is #绝密 stuff.\n";
        let parsed4 = parse_document("d.md", doc_inline_zh, 100, &[]);
        assert!(parsed4.ai_excluded);
        assert_eq!(parsed4.tags, vec!["绝密"]);

        let doc_fm_tag = "---\ntags: [work, \"#private\"]\n---\nBody\n";
        let parsed5 = parse_document("e.md", doc_fm_tag, 100, &[]);
        assert!(parsed5.ai_excluded);
        assert_eq!(parsed5.tags, vec!["work", "private"]);

        // Tag inside code block should NOT trigger ai_excluded
        let doc_code_only = "# Public\n`#private`\n```\n#绝密\n```\n";
        let parsed6 = parse_document("f.md", doc_code_only, 100, &[]);
        assert!(!parsed6.ai_excluded);
        assert!(parsed6.tags.is_empty());

        let doc_priv_private = "---\nprivacy: private\n---\nHello\n";
        assert!(parse_document("g.md", doc_priv_private, 100, &[]).ai_excluded);

        let doc_sensitive_tag = "Marked #sensitive info\n";
        assert!(parse_document("h.md", doc_sensitive_tag, 100, &[]).ai_excluded);
    }

    #[test]
    fn parses_links_chunks_and_cjk_word_count() {
        let vault_paths = vec!["Notes/Target.md".to_string(), "Notes/Source.md".to_string()];
        let content = "# Source Note\nHello 世界 [[Target|Alias]]\n";
        let parsed = parse_document("Notes/Source.md", content, 42, &vault_paths);

        assert_eq!(parsed.title, "Source Note");
        assert_eq!(parsed.word_count, 7);
        assert_eq!(parsed.links.len(), 1);
        assert_eq!(
            parsed.links[0].target_path.as_deref(),
            Some("Notes/Target.md")
        );
        assert_eq!(parsed.chunks.len(), 1);
    }
}
