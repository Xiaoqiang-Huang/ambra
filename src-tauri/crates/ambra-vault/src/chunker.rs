use sha2::{Digest, Sha256};

use crate::wikilinks::find_fenced_code_blocks;

const TARGET_MIN_CHARS: usize = 300;
const TARGET_MAX_CHARS: usize = 600;
const HARD_MAX_CHARS: usize = 800;
const OVERLAP_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedChunk {
    pub heading: String,
    pub chunk_index: usize,
    pub content: String,
    pub content_hash: String,
}

pub(crate) fn sha256_hex_str(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    hex::encode(digest)
}

fn parse_atx_heading(line: &str) -> Option<(usize, String)> {
    let trimmed_end = line.trim_end_matches(['\r', '\n']);
    let leading_spaces = trimmed_end.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return None;
    }

    let rest = &trimmed_end[leading_spaces..];
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if !(1..=3).contains(&hashes) {
        return None;
    }

    let after_hashes = &rest[hashes..];
    if !after_hashes.starts_with(' ') && !after_hashes.starts_with('\t') {
        return None;
    }

    let mut title = after_hashes.trim();
    // Strip optional closing ATX hashes (`## Heading ##`)
    if let Some(stripped) = title.strip_suffix('#') {
        let candidate = stripped.trim_end_matches('#');
        if candidate.is_empty() || candidate.ends_with(' ') || candidate.ends_with('\t') {
            title = candidate.trim();
        }
    }

    if title.is_empty() {
        None
    } else {
        Some((hashes, title.to_string()))
    }
}

fn tail_chars(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.trim_start().to_string();
    }
    let skip = total - max_chars;
    let byte_idx = text
        .char_indices()
        .nth(skip)
        .map(|(idx, _)| idx)
        .unwrap_or(0);
    text[byte_idx..].trim_start().to_string()
}

fn split_oversized_paragraph(para: &str, max_body_chars: usize) -> Vec<String> {
    let total_chars = para.chars().count();
    if total_chars <= max_body_chars {
        return vec![para.to_string()];
    }

    let target = TARGET_MAX_CHARS.min(max_body_chars).max(200);
    let chars: Vec<(usize, char)> = para.char_indices().collect();
    let len = chars.len();
    let mut parts = Vec::new();
    let mut start_idx = 0usize;

    while start_idx < len {
        let mut end_idx = (start_idx + target).min(len);
        if end_idx < len {
            // Try to snap backwards to whitespace/newline to avoid splitting mid-word
            let search_floor = start_idx + (target / 2);
            let mut snapped = None;
            for k in (search_floor..=end_idx).rev() {
                if chars[k].1.is_whitespace() {
                    snapped = Some(k);
                    break;
                }
            }
            if let Some(k) = snapped {
                if k > start_idx {
                    end_idx = k;
                }
            }
        }

        let start_byte = chars[start_idx].0;
        let end_byte = if end_idx < len {
            chars[end_idx].0
        } else {
            para.len()
        };
        let slice = para[start_byte..end_byte].trim();
        if !slice.is_empty() {
            parts.push(slice.to_string());
        }

        if end_idx >= len {
            break;
        }
        let next_start = end_idx.saturating_sub(OVERLAP_CHARS);
        start_idx = if next_start <= start_idx {
            end_idx
        } else {
            next_start
        };
    }

    parts
}

fn chunk_section_body(breadcrumb: &str, body: &str) -> Vec<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let prefix = if breadcrumb.is_empty() {
        String::new()
    } else {
        format!("[{breadcrumb}]\n")
    };
    let prefix_chars = prefix.chars().count();

    if prefix_chars + trimmed.chars().count() <= HARD_MAX_CHARS {
        return vec![format!("{prefix}{trimmed}")];
    }

    let max_body_chars = HARD_MAX_CHARS.saturating_sub(prefix_chars).max(160);
    let target_max_body = TARGET_MAX_CHARS.min(max_body_chars);

    let raw_paragraphs: Vec<&str> = trimmed
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();

    let mut paragraphs: Vec<String> = Vec::with_capacity(raw_paragraphs.len());
    for p in raw_paragraphs {
        if p.chars().count() > max_body_chars {
            paragraphs.extend(split_oversized_paragraph(p, max_body_chars));
        } else {
            paragraphs.push(p.to_string());
        }
    }

    let mut raw_chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut overlap_only = false;

    for para in paragraphs {
        if current.is_empty() {
            current = para;
            overlap_only = false;
            continue;
        }

        let cur_chars = current.chars().count();
        let para_chars = para.chars().count();
        let combined_chars = cur_chars + 2 + para_chars;

        let should_flush = combined_chars > max_body_chars
            || (cur_chars >= TARGET_MIN_CHARS && combined_chars > target_max_body);

        if should_flush {
            let emitted = current.trim().to_string();
            let overlap = tail_chars(&emitted, OVERLAP_CHARS);
            raw_chunks.push(emitted);

            if !overlap.is_empty() && overlap.chars().count() + 2 + para_chars <= max_body_chars {
                current = format!("{overlap}\n\n{para}");
                overlap_only = false;
            } else {
                current = para;
                overlap_only = false;
            }
        } else {
            current.push_str("\n\n");
            current.push_str(&para);
            overlap_only = false;
        }
    }

    if !current.trim().is_empty() && !overlap_only {
        raw_chunks.push(current.trim().to_string());
    }

    raw_chunks
        .into_iter()
        .map(|chunk_body| format!("{prefix}{chunk_body}"))
        .collect()
}

pub fn chunk_markdown_body(body: &str) -> Vec<ParsedChunk> {
    let normalized = body.replace("\r\n", "\n");
    let fences = find_fenced_code_blocks(&normalized);

    let mut levels: [Option<String>; 3] = [None, None, None];
    let mut current_breadcrumb = String::new();
    let mut current_body = String::new();
    let mut sections: Vec<(String, String)> = Vec::new();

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

        if !in_fence {
            if let Some((level, title)) = parse_atx_heading(line) {
                if !current_body.trim().is_empty() {
                    sections.push((
                        current_breadcrumb.clone(),
                        std::mem::take(&mut current_body),
                    ));
                } else {
                    current_body.clear();
                }

                match level {
                    1 => {
                        levels[0] = Some(title);
                        levels[1] = None;
                        levels[2] = None;
                    }
                    2 => {
                        levels[1] = Some(title);
                        levels[2] = None;
                    }
                    3 => {
                        levels[2] = Some(title);
                    }
                    _ => {}
                }

                current_breadcrumb = levels
                    .iter()
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" > ");
                continue;
            }
        }

        current_body.push_str(line);
    }

    if !current_body.trim().is_empty() {
        sections.push((current_breadcrumb, current_body));
    } else if sections.is_empty() && !normalized.trim().is_empty() {
        // Fallback when a document contains only heading lines and no body paragraphs.
        let trimmed = normalized.trim().to_string();
        sections.push((current_breadcrumb, trimmed));
    }

    let mut chunks = Vec::new();
    for (heading, sec_body) in sections {
        for content in chunk_section_body(&heading, &sec_body) {
            let chunk_index = chunks.len();
            let content_hash = sha256_hex_str(&content);
            chunks.push(ParsedChunk {
                heading: heading.clone(),
                chunk_index,
                content,
                content_hash,
            });
        }
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_aware_chunking_maintains_breadcrumbs_and_ignores_code_headings() {
        let md = r#"Intro paragraph before headings.

# Arch
## Storage
SQLite WAL mode stores notes locally.

```python
# Not a heading
print("hello")
```

### FTS5
Full-text search with unicode61 tokenizer.
"#;

        let chunks = chunk_markdown_body(md);
        assert_eq!(chunks.len(), 3);

        assert_eq!(chunks[0].heading, "");
        assert_eq!(chunks[0].chunk_index, 0);
        assert_eq!(chunks[0].content, "Intro paragraph before headings.");

        assert_eq!(chunks[1].heading, "Arch > Storage");
        assert_eq!(chunks[1].chunk_index, 1);
        assert!(chunks[1].content.starts_with("[Arch > Storage]\n"));
        assert!(chunks[1].content.contains("# Not a heading"));

        assert_eq!(chunks[2].heading, "Arch > Storage > FTS5");
        assert_eq!(chunks[2].chunk_index, 2);
        assert!(chunks[2].content.starts_with("[Arch > Storage > FTS5]\n"));
    }

    #[test]
    fn splits_long_sections_over_800_chars_at_paragraphs_with_80_char_overlap() {
        let p1 = "Alpha paragraph sentence. ".repeat(16); // ~416 chars
        let p2 = "Beta paragraph sentence. ".repeat(16); // ~400 chars
        let p3 = "Gamma paragraph sentence. ".repeat(16); // ~416 chars

        let md = format!("# Guide\n## Details\n{p1}\n\n{p2}\n\n{p3}\n");
        let chunks = chunk_markdown_body(&md);

        assert!(
            chunks.len() >= 3,
            "expected >= 3 chunks, got {}",
            chunks.len()
        );
        for (idx, chunk) in chunks.iter().enumerate() {
            assert_eq!(chunk.chunk_index, idx);
            assert_eq!(chunk.heading, "Guide > Details");
            assert!(chunk.content.starts_with("[Guide > Details]\n"));
            assert!(
                chunk.content.chars().count() <= 800,
                "chunk {idx} exceeded 800 chars: {}",
                chunk.content.chars().count()
            );
        }

        // Verify overlap between consecutive chunks
        let first_body = chunks[0]
            .content
            .strip_prefix("[Guide > Details]\n")
            .unwrap();
        let expected_overlap = tail_chars(first_body, 80);
        let second_body = chunks[1]
            .content
            .strip_prefix("[Guide > Details]\n")
            .unwrap();
        assert!(
            second_body.starts_with(&expected_overlap),
            "expected second chunk to begin with 80-char overlap"
        );
    }

    #[test]
    fn splits_single_oversized_paragraph_without_blank_lines() {
        let huge = "Word ".repeat(300); // 1500 chars, no \n\n
        let md = format!("# Big\n{huge}\n");
        let chunks = chunk_markdown_body(&md);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.content.chars().count() <= 800);
            assert!(chunk.content.starts_with("[Big]\n"));
        }
    }
}
