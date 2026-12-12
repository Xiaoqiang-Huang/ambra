use std::path::{Path, PathBuf};

use ambra_ai::AiClient;
use ambra_core::dto::ImportLegacyReceipt;
use ambra_core::{AiSlotConfig, AmbraError};
use ambra_db::repos::vault_repo::{DocChunkInput, DocLinkInput, UpsertDocumentInput};
use ambra_db::DbHandle;
use ambra_vault::{parse_document, ParsedVaultDoc, VaultEngine};

use crate::consolidation::{ConsolidationInput, ConsolidationPipeline};
use crate::overview::READ_ONLY_MIRROR_MARKER;

const IGNORED_IMPORT_DIRS: &[&str] = &[".git", ".obsidian", ".ambra", "node_modules"];

#[derive(Debug, Clone)]
struct LegacySourceFile {
    abs_path: PathBuf,
    rel_path: String,
    priority: u8,
}

pub async fn import_legacy_vault(
    source_dir: &Path,
    vault: &VaultEngine,
    db: &DbHandle,
    ai: Option<(&dyn AiClient, &AiSlotConfig, Option<&str>)>,
) -> Result<ImportLegacyReceipt, AmbraError> {
    if !source_dir.exists() || !source_dir.is_dir() {
        return Err(AmbraError::VaultIo(format!(
            "Legacy source directory does not exist or is not a directory: '{}'",
            source_dir.display()
        )));
    }

    let canonical_source = std::fs::canonicalize(source_dir).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Cannot access legacy source directory '{}': {e}",
            source_dir.display()
        ))
    })?;

    let mut files = Vec::new();
    collect_legacy_markdown_files(&canonical_source, &canonical_source, "", &mut files)?;

    // Prioritize daily/stream/persona notes first, then deterministic path order.
    files.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.rel_path.to_lowercase().cmp(&b.rel_path.to_lowercase()))
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });

    let pipeline = ConsolidationPipeline::new(db.clone());
    let mut imported_docs = 0usize;
    let mut extracted_candidates = 0usize;
    let mut skipped_count = 0usize;

    for file in files {
        let Ok(content) = std::fs::read_to_string(&file.abs_path) else {
            skipped_count += 1;
            continue;
        };

        if content.contains(READ_ONLY_MIRROR_MARKER) {
            skipped_count += 1;
            continue;
        }

        let probe_parsed = parse_document(&file.rel_path, &content, 0, &[]);
        if probe_parsed.ai_excluded {
            skipped_count += 1;
            continue;
        }

        let dest_rel =
            resolve_non_colliding_import_path(vault, &file.rel_path, &probe_parsed.content_hash)?;
        let receipt = vault.write_atomic(&dest_rel, &content)?;
        let all_vault_paths = vault.list_markdown_paths()?;
        let parsed = parse_document(&receipt.path, &content, receipt.mtime_ms, &all_vault_paths);

        db.vault()
            .upsert_document(parsed_to_upsert_input(parsed))
            .await?;
        imported_docs += 1;

        let outcome = pipeline
            .consolidate(
                ConsolidationInput {
                    text: content,
                    source_ref: receipt.path,
                    allow_auto_promote: false,
                },
                ai,
                None,
            )
            .await?;
        extracted_candidates += outcome.staged_candidates.len();
    }

    Ok(ImportLegacyReceipt {
        imported_docs,
        extracted_candidates,
        skipped_count,
    })
}

fn collect_legacy_markdown_files(
    source_root: &Path,
    dir: &Path,
    rel_prefix: &str,
    out: &mut Vec<LegacySourceFile>,
) -> Result<(), AmbraError> {
    let entries = std::fs::read_dir(dir).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to read legacy directory '{}': {e}",
            dir.display()
        ))
    })?;

    for entry_res in entries {
        let entry = entry_res.map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed reading legacy entry in '{}': {e}",
                dir.display()
            ))
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if IGNORED_IMPORT_DIRS
            .iter()
            .any(|ignored| name.eq_ignore_ascii_case(ignored))
            || name.to_ascii_lowercase().ends_with(".tmp")
        {
            continue;
        }

        let entry_path = entry.path();
        let Ok(canonical_entry) = std::fs::canonicalize(&entry_path) else {
            continue;
        };
        if !canonical_entry.starts_with(source_root) {
            continue;
        }

        let Ok(meta) = std::fs::metadata(&canonical_entry) else {
            continue;
        };
        let rel_path = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };

        if meta.is_dir() {
            collect_legacy_markdown_files(source_root, &canonical_entry, &rel_path, out)?;
        } else if meta.is_file() && name.to_ascii_lowercase().ends_with(".md") {
            let priority = classify_legacy_priority(&rel_path);
            out.push(LegacySourceFile {
                abs_path: canonical_entry,
                rel_path,
                priority,
            });
        }
    }

    Ok(())
}

fn classify_legacy_priority(rel_path: &str) -> u8 {
    let lower = rel_path.to_lowercase();
    let segments: Vec<&str> = lower.split('/').collect();
    if segments.iter().any(|seg| {
        seg.starts_with("日记")
            || seg.starts_with("daily")
            || seg.starts_with("stream")
            || seg.starts_with("persona")
    }) {
        0
    } else {
        1
    }
}

fn resolve_non_colliding_import_path(
    vault: &VaultEngine,
    source_rel_path: &str,
    incoming_hash: &str,
) -> Result<String, AmbraError> {
    let norm_rel = source_rel_path.trim().replace('\\', "/");
    let clean_segments: Vec<String> = norm_rel
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .map(sanitize_segment)
        .collect();

    let base_rel = if clean_segments
        .first()
        .is_some_and(|first| first.eq_ignore_ascii_case("Imported"))
    {
        clean_segments.join("/")
    } else if clean_segments.is_empty() {
        "Imported/note.md".to_string()
    } else {
        format!("Imported/{}", clean_segments.join("/"))
    };

    if let Ok((existing_content, _)) = vault.read_raw(&base_rel) {
        let existing_probe = parse_document(&base_rel, &existing_content, 0, &[]);
        if existing_probe.content_hash == incoming_hash {
            return Ok(base_rel);
        }
    } else {
        return Ok(base_rel);
    }

    let (stem, ext) = match base_rel.rsplit_once('.') {
        Some((s, e)) => (s, Some(e)),
        None => (base_rel.as_str(), None),
    };

    let mut counter = 1usize;
    loop {
        let candidate = match ext {
            Some(e) => format!("{stem}-{counter}.{e}"),
            None => format!("{stem}-{counter}"),
        };
        match vault.read_raw(&candidate) {
            Ok((existing_content, _)) => {
                let probe = parse_document(&candidate, &existing_content, 0, &[]);
                if probe.content_hash == incoming_hash {
                    return Ok(candidate);
                }
                counter += 1;
            }
            Err(_) => return Ok(candidate),
        }
    }
}

fn sanitize_segment(seg: &str) -> String {
    let mut cleaned = String::with_capacity(seg.len());
    for ch in seg.chars() {
        if ch.is_control() || matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parsed_to_upsert_input(parsed: ParsedVaultDoc) -> UpsertDocumentInput {
    UpsertDocumentInput {
        path: parsed.path,
        title: parsed.title,
        frontmatter_json: parsed.frontmatter_json,
        tags: parsed.tags,
        ai_excluded: parsed.ai_excluded,
        word_count: parsed.word_count,
        content_hash: parsed.content_hash,
        mtime_ms: parsed.mtime_ms,
        chunks: parsed
            .chunks
            .into_iter()
            .map(|c| DocChunkInput {
                heading: c.heading,
                chunk_index: c.chunk_index,
                content: c.content,
                content_hash: c.content_hash,
            })
            .collect(),
        links: parsed
            .links
            .into_iter()
            .map(|l| DocLinkInput {
                target_raw: l.target_raw,
                target_path: l.target_path,
                alias: l.alias,
            })
            .collect(),
    }
}
