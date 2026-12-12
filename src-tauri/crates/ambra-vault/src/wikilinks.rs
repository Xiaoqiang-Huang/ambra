#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLink {
    pub target_raw: String,
    pub target_path: Option<String>,
    pub alias: Option<String>,
}

/// Returns sorted, merged `[start, end)` byte ranges for fenced code blocks (` ``` ` / `~~~`).
pub(crate) fn find_fenced_code_blocks(text: &str) -> Vec<(usize, usize)> {
    let mut blocks = Vec::new();
    let mut offset = 0usize;
    let mut active_fence: Option<(char, usize, usize)> = None; // (fence_char, fence_len, block_start)

    for line in text.split_inclusive('\n') {
        let line_start = offset;
        let line_end = offset + line.len();
        offset = line_end;

        let trimmed_end = line.trim_end_matches(['\r', '\n']);
        let leading_spaces = trimmed_end.bytes().take_while(|&b| b == b' ').count();

        if let Some((fence_char, fence_len, block_start)) = active_fence {
            if leading_spaces <= 3 {
                let rest = &trimmed_end[leading_spaces..];
                let count = rest.chars().take_while(|&c| c == fence_char).count();
                if count >= fence_len && rest[count * fence_char.len_utf8()..].trim().is_empty() {
                    blocks.push((block_start, line_end));
                    active_fence = None;
                    continue;
                }
            }
        } else if leading_spaces <= 3 {
            let rest = &trimmed_end[leading_spaces..];
            if let Some(first) = rest.chars().next() {
                if first == '`' || first == '~' {
                    let count = rest.chars().take_while(|&c| c == first).count();
                    if count >= 3 {
                        let info = &rest[count * first.len_utf8()..];
                        // CommonMark: backtick fence info strings cannot contain backticks.
                        if first == '~' || !info.contains('`') {
                            active_fence = Some((first, count, line_start));
                        }
                    }
                }
            }
        }
    }

    if let Some((_, _, block_start)) = active_fence {
        blocks.push((block_start, text.len()));
    }

    blocks
}

/// Returns sorted, merged `[start, end)` byte ranges covering fenced code blocks and inline code spans.
pub(crate) fn find_code_spans(text: &str) -> Vec<(usize, usize)> {
    let fences = find_fenced_code_blocks(text);
    let mut spans = fences.clone();

    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut fence_idx = 0usize;

    while i < len {
        while fence_idx < fences.len() && i >= fences[fence_idx].1 {
            fence_idx += 1;
        }
        if fence_idx < fences.len() && i >= fences[fence_idx].0 && i < fences[fence_idx].1 {
            i = fences[fence_idx].1;
            continue;
        }

        if bytes[i] == b'`' {
            // Skip escaped backtick
            if i > 0 && bytes[i - 1] == b'\\' {
                i += 1;
                continue;
            }
            let open_start = i;
            let mut tick_len = 0usize;
            while i < len && bytes[i] == b'`' {
                tick_len += 1;
                i += 1;
            }

            // Search for matching closing run of exact length `tick_len` within non-fence region / paragraph
            let mut j = i;
            let mut closed_end = None;
            let next_fence_start = if fence_idx < fences.len() {
                fences[fence_idx].0
            } else {
                len
            };

            while j < next_fence_start {
                if j + 1 < next_fence_start && bytes[j] == b'\n' && bytes[j + 1] == b'\n' {
                    break;
                }
                if j + 3 < next_fence_start
                    && bytes[j] == b'\r'
                    && bytes[j + 1] == b'\n'
                    && bytes[j + 2] == b'\r'
                    && bytes[j + 3] == b'\n'
                {
                    break;
                }
                if bytes[j] == b'`' {
                    let mut close_len = 0usize;
                    while j < next_fence_start && bytes[j] == b'`' {
                        close_len += 1;
                        j += 1;
                    }
                    if close_len == tick_len {
                        closed_end = Some(j);
                        break;
                    }
                } else {
                    j += 1;
                }
            }

            if let Some(end) = closed_end {
                spans.push((open_start, end));
                i = end;
            }
        } else {
            i += 1;
        }
    }

    spans.sort_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (s, e) in spans {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

pub(crate) fn is_inside_spans(pos: usize, spans: &[(usize, usize)]) -> bool {
    let idx = spans.partition_point(|&(s, _)| s <= pos);
    if idx == 0 {
        false
    } else {
        let (s, e) = spans[idx - 1];
        pos >= s && pos < e
    }
}

pub(crate) fn normalize_rel_path(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    let mut parts = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    parts.join("/")
}

pub(crate) fn strip_md_extension(path: &str) -> &str {
    if path.len() >= 3 && path[path.len() - 3..].eq_ignore_ascii_case(".md") {
        &path[..path.len() - 3]
    } else {
        path
    }
}

fn path_stem_no_ext(path: &str) -> &str {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    strip_md_extension(file_name)
}

pub(crate) fn paths_equal(a: &str, b: &str) -> bool {
    let na = normalize_rel_path(a);
    let nb = normalize_rel_path(b);
    if cfg!(windows) {
        na.eq_ignore_ascii_case(&nb)
    } else {
        na == nb
    }
}

/// Resolves a wikilink target (with optional `#Heading`) against known vault relative paths.
pub fn resolve_wikilink_target(target_raw: &str, all_vault_paths: &[String]) -> Option<String> {
    let path_part = target_raw.split('#').next().unwrap_or("").trim();
    if path_part.is_empty() {
        return None;
    }

    let norm_target = normalize_rel_path(path_part);
    if norm_target.is_empty() {
        return None;
    }

    let normalized_vault: Vec<String> = all_vault_paths
        .iter()
        .map(|p| normalize_rel_path(p))
        .collect();

    let with_md = if norm_target.to_ascii_lowercase().ends_with(".md") {
        norm_target.clone()
    } else {
        format!("{norm_target}.md")
    };

    // 1. Exact relative path match (exact case first, then case-insensitive)
    if let Some(found) = normalized_vault
        .iter()
        .find(|p| *p == &norm_target || *p == &with_md)
    {
        return Some(found.clone());
    }
    if let Some(found) = normalized_vault
        .iter()
        .find(|p| p.eq_ignore_ascii_case(&norm_target) || p.eq_ignore_ascii_case(&with_md))
    {
        return Some(found.clone());
    }

    // 2. If target has folder prefix, try suffix match (`.../Folder/Note.md`)
    if norm_target.contains('/') {
        let suffix_exact = format!("/{norm_target}");
        let suffix_md = format!("/{with_md}");

        let mut suffix_matches: Vec<&String> = normalized_vault
            .iter()
            .filter(|p| p.ends_with(&suffix_exact) || p.ends_with(&suffix_md))
            .collect();
        if suffix_matches.is_empty() {
            let lower_s = suffix_exact.to_ascii_lowercase();
            let lower_smd = suffix_md.to_ascii_lowercase();
            suffix_matches = normalized_vault
                .iter()
                .filter(|p| {
                    let lp = p.to_ascii_lowercase();
                    lp.ends_with(&lower_s) || lp.ends_with(&lower_smd)
                })
                .collect();
        }
        if let Some(unique) = pick_unique_shortest(&suffix_matches) {
            return Some(unique);
        }
        return None;
    }

    // 3. Unique shortest stem match
    let target_stem = strip_md_extension(&norm_target);
    let exact_stem_matches: Vec<&String> = normalized_vault
        .iter()
        .filter(|p| path_stem_no_ext(p) == target_stem)
        .collect();

    if !exact_stem_matches.is_empty() {
        if let Some(unique) = pick_unique_shortest(&exact_stem_matches) {
            return Some(unique);
        }
    }

    let ci_stem_matches: Vec<&String> = normalized_vault
        .iter()
        .filter(|p| path_stem_no_ext(p).eq_ignore_ascii_case(target_stem))
        .collect();

    pick_unique_shortest(&ci_stem_matches)
}

fn pick_unique_shortest(candidates: &[&String]) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }
    if candidates.len() == 1 {
        return Some(candidates[0].clone());
    }

    let mut ranked: Vec<((usize, usize), &String)> = candidates
        .iter()
        .map(|&p| ((p.matches('/').count(), p.chars().count()), p))
        .collect();
    ranked.sort_by_key(|&(rank, _)| rank);

    if ranked[0].0 < ranked[1].0 {
        Some(ranked[0].1.clone())
    } else {
        None
    }
}

struct RawWikiSpan {
    /// Byte index of the opening `[[`
    open_start: usize,
    /// Byte index immediately after closing `]]`
    close_end: usize,
    /// Target + optional `#heading`
    target_and_heading: String,
    /// Optional alias after `|`
    alias: Option<String>,
}

fn scan_wikilink_spans(body: &str) -> Vec<RawWikiSpan> {
    let code_spans = find_code_spans(body);
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut results = Vec::new();
    let mut i = 0usize;

    while i + 1 < len {
        if is_inside_spans(i, &code_spans) {
            i += 1;
            continue;
        }

        if bytes[i] == b'[' && bytes[i + 1] == b'[' {
            // Skip embeds like ![[image.png]] and escaped \[[...]]
            if i > 0 && (bytes[i - 1] == b'!' || bytes[i - 1] == b'\\') {
                i += 2;
                continue;
            }

            let content_start = i + 2;
            let mut j = content_start;
            let mut found_close = None;

            while j + 1 < len {
                if bytes[j] == b'\n' || bytes[j] == b'\r' {
                    break;
                }
                if bytes[j] == b'[' && bytes[j + 1] == b'[' {
                    break;
                }
                if bytes[j] == b']' && bytes[j + 1] == b']' {
                    if !is_inside_spans(j, &code_spans) {
                        found_close = Some(j);
                    }
                    break;
                }
                j += 1;
            }

            if let Some(close_start) = found_close {
                let inner = &body[content_start..close_start];
                if !inner.trim().is_empty() {
                    let (target_part, alias_part) = match inner.split_once('|') {
                        Some((t, a)) => {
                            let trimmed_alias = a.trim();
                            let alias = if trimmed_alias.is_empty() {
                                None
                            } else {
                                Some(trimmed_alias.to_string())
                            };
                            (t.trim().to_string(), alias)
                        }
                        None => (inner.trim().to_string(), None),
                    };

                    if !target_part.is_empty() {
                        results.push(RawWikiSpan {
                            open_start: i,
                            close_end: close_start + 2,
                            target_and_heading: target_part,
                            alias: alias_part,
                        });
                    }
                }
                i = close_start + 2;
                continue;
            }
        }

        i += 1;
    }

    results
}

pub fn extract_wikilinks(body: &str, all_vault_paths: &[String]) -> Vec<ParsedLink> {
    scan_wikilink_spans(body)
        .into_iter()
        .map(|span| {
            let target_path = resolve_wikilink_target(&span.target_and_heading, all_vault_paths);
            ParsedLink {
                target_raw: span.target_and_heading,
                target_path,
                alias: span.alias,
            }
        })
        .collect()
}

/// Splits optional leading YAML frontmatter (`--- ... ---`), returning `(frontmatter_raw_with_delimiters, body)`.
pub(crate) fn split_frontmatter_raw(content: &str) -> (&str, &str) {
    let trimmed_bom = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let bom_len = content.len() - trimmed_bom.len();

    let after_open = if let Some(rest) = trimmed_bom.strip_prefix("---\r\n") {
        rest
    } else if let Some(rest) = trimmed_bom.strip_prefix("---\n") {
        rest
    } else {
        return ("", content);
    };

    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        let stripped = line.trim_end_matches(['\r', '\n']);
        if stripped == "---" || stripped == "..." {
            let body_start_in_trimmed =
                (trimmed_bom.len() - after_open.len()) + offset + line.len();
            let split_at = bom_len + body_start_in_trimmed;
            return (&content[..split_at], &content[split_at..]);
        }
        offset += line.len();
    }

    ("", content)
}

/// Rewrites `[[Target]]`, `[[Target|Alias]]`, `[[Target#Heading]]`, `[[Target#Heading|Alias]]`
/// where `Target` resolved to `old_path`, preserving `#heading` and `|alias`, and skipping
/// frontmatter, fenced code blocks, and inline code spans.
pub fn rewrite_wikilinks(
    content: &str,
    old_path: &str,
    new_path: &str,
    pre_rename_paths: &[String],
) -> (String, usize) {
    let norm_old = normalize_rel_path(old_path);
    let norm_new = normalize_rel_path(new_path);

    let (frontmatter_prefix, body) = split_frontmatter_raw(content);
    let spans = scan_wikilink_spans(body);
    if spans.is_empty() {
        return (content.to_string(), 0);
    }

    // Build post-rename path list to check whether the new stem is unique.
    let mut post_rename_paths: Vec<String> = pre_rename_paths
        .iter()
        .map(|p| normalize_rel_path(p))
        .filter(|p| !paths_equal(p, &norm_old))
        .collect();
    post_rename_paths.push(norm_new.clone());

    let new_stem = path_stem_no_ext(&norm_new);
    let new_no_ext = strip_md_extension(&norm_new);
    let new_stem_unique = resolve_wikilink_target(new_stem, &post_rename_paths)
        .as_deref()
        .is_some_and(|resolved| paths_equal(resolved, &norm_new));

    let mut out = String::with_capacity(content.len() + 32);
    out.push_str(frontmatter_prefix);

    let mut cursor = 0usize;
    let mut rewritten_count = 0usize;

    for span in spans {
        let (target_part, heading_part) = match span.target_and_heading.split_once('#') {
            Some((t, h)) => (t.trim(), Some(h.trim())),
            None => (span.target_and_heading.as_str(), None),
        };

        let Some(resolved) = resolve_wikilink_target(target_part, pre_rename_paths) else {
            continue;
        };
        if !paths_equal(&resolved, &norm_old) {
            continue;
        }

        out.push_str(&body[cursor..span.open_start]);

        let old_had_slash = target_part.contains('/') || target_part.contains('\\');
        let old_had_ext = target_part.to_ascii_lowercase().ends_with(".md");
        let base_target = if !old_had_slash && new_stem_unique {
            new_stem
        } else {
            new_no_ext
        };

        out.push_str("[[");
        out.push_str(base_target);
        if old_had_ext {
            out.push_str(".md");
        }
        if let Some(heading) = heading_part {
            out.push('#');
            out.push_str(heading);
        }
        if let Some(alias) = &span.alias {
            out.push('|');
            out.push_str(alias);
        }
        out.push_str("]]");

        cursor = span.close_end;
        rewritten_count += 1;
    }

    if rewritten_count == 0 {
        return (content.to_string(), 0);
    }

    out.push_str(&body[cursor..]);
    (out, rewritten_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_resolves_wikilinks_skipping_code_and_embeds() {
        let vault_paths = vec![
            "Notes/Design.md".to_string(),
            "Archive/Deep/Design.md".to_string(),
            "Daily/2026-12-12.md".to_string(),
            "Projects/Ambra.md".to_string(),
        ];

        let doc = r#"---
title: Test
---
See [[Design]], [[Projects/Ambra|Ambra App]], [[2026-12-12#Evening|Tonight]], and [[MissingNote]].
Do not parse ![[Attachments/pic.png]] or `[[InlineCode]]`.

```markdown
[[CodeFenceLink]]
```
"#;

        let (_, body) = split_frontmatter_raw(doc);
        let links = extract_wikilinks(body, &vault_paths);

        assert_eq!(links.len(), 4);
        assert_eq!(links[0].target_raw, "Design");
        assert_eq!(links[0].target_path.as_deref(), Some("Notes/Design.md"));
        assert_eq!(links[0].alias, None);

        assert_eq!(links[1].target_raw, "Projects/Ambra");
        assert_eq!(links[1].target_path.as_deref(), Some("Projects/Ambra.md"));
        assert_eq!(links[1].alias.as_deref(), Some("Ambra App"));

        assert_eq!(links[2].target_raw, "2026-12-12#Evening");
        assert_eq!(links[2].target_path.as_deref(), Some("Daily/2026-12-12.md"));
        assert_eq!(links[2].alias.as_deref(), Some("Tonight"));

        assert_eq!(links[3].target_raw, "MissingNote");
        assert_eq!(links[3].target_path, None);
    }

    #[test]
    fn rewrites_wikilinks_preserving_aliases_headings_and_skipping_code() {
        let vault_paths = vec!["Notes/OldName.md".to_string(), "Notes/Other.md".to_string()];

        let content = concat!(
            "---\nlink: \"[[OldName]]\"\n---\n",
            "Link 1: [[OldName]]\n",
            "Link 2: [[OldName|Display Alias]]\n",
            "Link 3: [[Notes/OldName#Section 2|Custom]]\n",
            "Link 4: [[OldName#Top]]\n",
            "Inline code: `[[OldName]]` and ``[[OldName|Alias]]``\n",
            "```rust\nlet s = \"[[OldName]]\";\n```\n",
            "Unrelated: [[Other]]\n"
        );

        let (rewritten, count) = rewrite_wikilinks(
            content,
            "Notes/OldName.md",
            "Archive/NewName.md",
            &vault_paths,
        );

        assert_eq!(count, 4);
        assert!(rewritten.contains("link: \"[[OldName]]\""));
        assert!(rewritten.contains("Link 1: [[NewName]]"));
        assert!(rewritten.contains("Link 2: [[NewName|Display Alias]]"));
        assert!(rewritten.contains("Link 3: [[Archive/NewName#Section 2|Custom]]"));
        assert!(rewritten.contains("Link 4: [[NewName#Top]]"));
        assert!(rewritten.contains("Inline code: `[[OldName]]` and ``[[OldName|Alias]]``"));
        assert!(rewritten.contains("let s = \"[[OldName]]\";"));
        assert!(rewritten.contains("Unrelated: [[Other]]"));
    }

    #[test]
    fn windows_case_insensitive_resolution() {
        let vault_paths = vec!["Notes/Architecture.md".to_string()];
        let resolved = resolve_wikilink_target("architecture#Storage", &vault_paths);
        assert_eq!(resolved.as_deref(), Some("Notes/Architecture.md"));
    }

    #[test]
    fn cjk_nested_folder_rename_preserves_headings_aliases_and_fenced_blocks() {
        let vault_paths = vec![
            "项目/设计文档.md".to_string(),
            "归档/设计文档.md".to_string(),
            "日记/中文笔记.md".to_string(),
        ];

        let content = concat!(
            "---\ntitle: \"[[项目/设计文档]]\"\n---\n",
            "主链接：[[项目/设计文档#核心架构|架构总览]]\n",
            "唯一中文链接：[[中文笔记#今日复盘|复盘入口]]\n",
            "行内代码：`[[项目/设计文档#核心架构|不改]]`\n",
            "~~~markdown\n[[项目/设计文档#核心架构|波浪线围栏不改]]\n~~~\n",
            "```md\n[[项目/设计文档]]\n[[中文笔记#今日复盘|反引号围栏不改]]\n```\n"
        );

        let (r1, c1) = rewrite_wikilinks(
            content,
            "项目/设计文档.md",
            "核心/系统设计/设计文档.md",
            &vault_paths,
        );
        assert_eq!(c1, 1);
        assert!(r1.contains("title: \"[[项目/设计文档]]\""));
        assert!(r1.contains("主链接：[[核心/系统设计/设计文档#核心架构|架构总览]]"));
        assert!(r1.contains("`[[项目/设计文档#核心架构|不改]]`"));
        assert!(r1.contains("[[项目/设计文档#核心架构|波浪线围栏不改]]"));
        assert!(r1.contains("```\n") || r1.contains("```md\n[[项目/设计文档]]"));

        // Renaming CJK unique stem into nested folder preserves #heading + |alias
        let (r2, c2) = rewrite_wikilinks(
            &r1,
            "日记/中文笔记.md",
            "归档/2026/年度复盘笔记.md",
            &vault_paths,
        );
        assert_eq!(c2, 1);
        assert!(r2.contains("唯一中文链接：[[年度复盘笔记#今日复盘|复盘入口]]"));
        assert!(r2.contains("[[中文笔记#今日复盘|反引号围栏不改]]"));
    }
}
