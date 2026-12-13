//! Built-in `PiTool` suite & privacy guard hooks connecting the open-source **Pi** agent loop
//! (`ambra-pi-agent`) to Ambra's local Markdown Vault, 5D Persona Memory Palace, Open Loops,
//! and the interactive desktop pet (built-in character or a user-installed character pack).

use std::sync::{Arc, Mutex};

use ambra_core::dto::{MemoryHorizon, MemoryRole, OpenLoopDto, PersonaDimension, SearchMode};
use ambra_core::AmbraError;
use ambra_db::repos::memory_repo::NewMemoryCandidate;
use ambra_db::repos::vault_repo::{DocChunkInput, DocLinkInput, UpsertDocumentInput};
use ambra_db::DbHandle;
use ambra_memory::recall::{format_recalled_memory_annotation, recall_hybrid_with_client};
use ambra_pi_agent::{
    extract_string_arg, BeforeToolCallContext, BeforeToolCallResult, PiAgentHooks, PiTool,
    PiToolResult, PiToolUpdateSender,
};
use ambra_vault::{parse_document, ParsedVaultDoc, VaultEngine};
use async_trait::async_trait;
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::cadence::OpenLoopDraft;
use crate::loops::create_loops_from_drafts;

/// Event payload emitted when Pi Agent invokes the `pet_express` tool to animate the desktop pet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PetExpressPayload {
    pub turn_id: String,
    pub emotion: String,
    pub bubble: String,
    pub action: String,
}

/// Shared per-turn side-effect accumulator collected across Pi Agent tool calls.
#[derive(Debug, Default, Clone)]
pub struct AmbraPiToolSideEffects {
    pub verified_refs: Arc<Mutex<Vec<String>>>,
    pub written_vault_paths: Arc<Mutex<Vec<String>>>,
    pub created_open_loops: Arc<Mutex<Vec<OpenLoopDto>>>,
    pub staged_candidates: Arc<Mutex<usize>>,
}

impl AmbraPiToolSideEffects {
    pub fn record_verified_ref(&self, r: impl Into<String>) {
        let val = r.into();
        if val.trim().is_empty() {
            return;
        }
        let mut guard = self
            .verified_refs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.contains(&val) {
            guard.push(val);
        }
    }

    pub fn record_written_path(&self, path: impl Into<String>) {
        let val = path.into();
        self.record_verified_ref(val.clone());
        let mut guard = self
            .written_vault_paths
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.contains(&val) {
            guard.push(val);
        }
    }

    pub fn record_open_loops(&self, loops: Vec<OpenLoopDto>) {
        if loops.is_empty() {
            return;
        }
        let mut guard = self
            .created_open_loops
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.extend(loops);
    }

    pub fn increment_staged_candidates(&self) {
        let mut guard = self
            .staged_candidates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard += 1;
    }

    pub fn snapshot_verified_refs(&self) -> Vec<String> {
        self.verified_refs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn snapshot_written_paths(&self) -> Vec<String> {
        self.written_vault_paths
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn snapshot_open_loops(&self) -> Vec<OpenLoopDto> {
        self.created_open_loops
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn staged_candidates_count(&self) -> usize {
        *self
            .staged_candidates
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn normalize_rel_path(raw: &str) -> String {
    let norm = raw.trim().replace('\\', "/");
    let stripped = norm.trim_start_matches("./").trim_start_matches('/');
    if stripped.to_ascii_lowercase().ends_with(".md") {
        stripped.to_string()
    } else {
        format!("{stripped}.md")
    }
}

fn parsed_doc_to_upsert(parsed: ParsedVaultDoc) -> UpsertDocumentInput {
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

/// Pi `beforeToolCall` policy hook enforcing `ai_excluded` privacy boundaries and path traversal safety.
pub struct AmbraPiPrivacyHooks {
    pub db: DbHandle,
}

#[async_trait]
impl PiAgentHooks for AmbraPiPrivacyHooks {
    async fn before_tool_call(&self, ctx: &BeforeToolCallContext) -> Option<BeforeToolCallResult> {
        match ctx.tool_call.name.as_str() {
            "vault_read" | "vault_write_note" => {
                let raw_path = extract_string_arg(&ctx.tool_call.arguments, "path")?;
                if raw_path.contains("..") {
                    return Some(BeforeToolCallResult {
                        block: true,
                        reason: Some(
                            "Path traversal ('..') is forbidden by Ambra Vault sandbox."
                                .to_string(),
                        ),
                    });
                }
                let norm = normalize_rel_path(&raw_path);
                if let Ok(Some(doc)) = self.db.vault().get_document_detail(norm).await {
                    if doc.ai_excluded {
                        return Some(BeforeToolCallResult {
                            block: true,
                            reason: Some(
                                "This document is marked private (ai_excluded) and cannot be read or modified by AI."
                                    .to_string(),
                            ),
                        });
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// 1. `vault_search` — Search non-excluded Markdown chunks in the local Vault.
pub struct VaultSearchTool {
    pub db: DbHandle,
    pub effects: AmbraPiToolSideEffects,
}

#[async_trait]
impl PiTool for VaultSearchTool {
    fn name(&self) -> &str {
        "vault_search"
    }
    fn label(&self) -> &str {
        "检索本地笔记"
    }
    fn description(&self) -> &str {
        "Search non-private Markdown notes in the user's local Ambra Vault by keyword or topic."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Keywords or question to search in vault notes" },
                "limit": { "type": "integer", "description": "Max snippets to return (1-10, default 5)" }
            },
            "required": ["query"]
        })
    }
    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        _on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError> {
        let query = extract_string_arg(&args, "query")
            .ok_or_else(|| AmbraError::Validation("Missing 'query' argument".to_string()))?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).clamp(1, 10))
            .unwrap_or(5);

        let hits = self
            .db
            .vault()
            .search_chunks(query.clone(), None, limit, SearchMode::Fts, true)
            .await?;

        if hits.is_empty() {
            return Ok(PiToolResult::ok(
                format!("No matching non-private notes found for '{query}'."),
                json!({ "count": 0, "paths": [] }),
            ));
        }

        let mut lines = Vec::with_capacity(hits.len());
        let mut paths = Vec::new();
        for hit in hits {
            self.effects.record_verified_ref(hit.doc_path.clone());
            if !paths.contains(&hit.doc_path) {
                paths.push(hit.doc_path.clone());
            }
            let heading = if hit.heading.trim().is_empty() {
                String::new()
            } else {
                format!(" > {}", hit.heading)
            };
            lines.push(format!(
                "- [{}] {}{}: {}",
                hit.doc_path, hit.title, heading, hit.snippet
            ));
        }

        Ok(PiToolResult::ok(
            lines.join("\n"),
            json!({ "count": lines.len(), "paths": paths }),
        ))
    }
}

/// 2. `vault_read` — Read full content (up to 4000 chars) of a non-private Vault Markdown note.
pub struct VaultReadTool {
    pub db: DbHandle,
    pub vault: Option<VaultEngine>,
    pub effects: AmbraPiToolSideEffects,
}

#[async_trait]
impl PiTool for VaultReadTool {
    fn name(&self) -> &str {
        "vault_read"
    }
    fn label(&self) -> &str {
        "读取笔记正文"
    }
    fn description(&self) -> &str {
        "Read the Markdown body of a specific non-private note in the user's Vault by relative path."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Relative Markdown path, e.g. 'Welcome.md' or 'Daily/2026-12-12.md'" }
            },
            "required": ["path"]
        })
    }
    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        _on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError> {
        let raw_path = extract_string_arg(&args, "path")
            .ok_or_else(|| AmbraError::Validation("Missing 'path' argument".to_string()))?;
        let norm_path = normalize_rel_path(&raw_path);

        if let Some(doc) = self
            .db
            .vault()
            .get_document_detail(norm_path.clone())
            .await?
        {
            if doc.ai_excluded {
                return Ok(PiToolResult::error(
                    "Access denied: document is marked private (ai_excluded).",
                ));
            }
        }

        if let Some(ref vault) = self.vault {
            let (raw_md, mtime_ms) = vault.read_raw(&norm_path)?;
            let parsed = parse_document(&norm_path, &raw_md, mtime_ms, &[]);
            if parsed.ai_excluded {
                return Ok(PiToolResult::error(
                    "Access denied: document frontmatter/tags mark it private (ai_excluded).",
                ));
            }
            self.effects.record_verified_ref(norm_path.clone());
            let excerpt: String = raw_md.chars().take(4000).collect();
            return Ok(PiToolResult::ok(
                format!("# {}\nPath: {}\n\n{}", parsed.title, norm_path, excerpt),
                json!({ "path": norm_path, "wordCount": parsed.word_count }),
            ));
        }

        // DB fallback when running in-memory tests without a filesystem VaultEngine
        let hits = self
            .db
            .vault()
            .search_chunks(norm_path.clone(), None, 6, SearchMode::Fts, true)
            .await?;
        let matched: Vec<String> = hits
            .into_iter()
            .filter(|h| h.doc_path == norm_path)
            .map(|h| h.snippet)
            .collect();
        if matched.is_empty() {
            return Ok(PiToolResult::error(format!(
                "Note '{norm_path}' not found in Vault."
            )));
        }
        self.effects.record_verified_ref(norm_path.clone());
        Ok(PiToolResult::ok(
            matched.join("\n\n"),
            json!({ "path": norm_path }),
        ))
    }
}

/// 3. `vault_write_note` — Append or create a Markdown note in `Inbox/` or `Daily/` (or safe relative path).
pub struct VaultWriteNoteTool {
    pub db: DbHandle,
    pub vault: Option<VaultEngine>,
    pub effects: AmbraPiToolSideEffects,
}

#[async_trait]
impl PiTool for VaultWriteNoteTool {
    fn name(&self) -> &str {
        "vault_write_note"
    }
    fn label(&self) -> &str {
        "写入闪念或日记"
    }
    fn description(&self) -> &str {
        "Create or append a Markdown note in the user's Vault (e.g. 'Daily/YYYY-MM-DD.md' or 'Inbox/Idea.md') when the user asks to record, save, or draft a note."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Target relative Markdown path, e.g. 'Inbox/QuickNote.md' or 'Daily/2026-12-12.md'" },
                "content": { "type": "string", "description": "Markdown content to write or append" },
                "mode": { "type": "string", "enum": ["append", "overwrite"], "description": "Default 'append' adds to existing note safely" }
            },
            "required": ["content"]
        })
    }
    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        _on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError> {
        let Some(ref vault) = self.vault else {
            return Ok(PiToolResult::error(
                "No filesystem Vault is mounted for writing.",
            ));
        };
        let content = extract_string_arg(&args, "content")
            .ok_or_else(|| AmbraError::Validation("Missing 'content' argument".to_string()))?;
        let today = Local::now().format("%Y-%m-%d").to_string();
        let rel_path = extract_string_arg(&args, "path")
            .map(|p| normalize_rel_path(&p))
            .unwrap_or_else(|| format!("Inbox/PiNote-{today}.md"));
        let overwrite =
            extract_string_arg(&args, "mode").is_some_and(|m| m.eq_ignore_ascii_case("overwrite"));

        let next_md = if overwrite {
            // Prevent accidental destructive overwrite of existing user notes outside Inbox/ and Ambra/.
            let safe_overwrite_zone =
                rel_path.starts_with("Inbox/") || rel_path.starts_with("Ambra/");
            match vault.read_raw(&rel_path) {
                Ok((existing, mtime)) if !existing.trim().is_empty() && !safe_overwrite_zone => {
                    let check = parse_document(&rel_path, &existing, mtime, &[]);
                    if check.ai_excluded {
                        return Ok(PiToolResult::error(
                            "Cannot modify a private (ai_excluded) note.",
                        ));
                    }
                    // Safely append instead of silently wiping an existing user note.
                    format!("{}\n\n{}\n", existing.trim_end(), content.trim())
                }
                Ok((existing, mtime)) => {
                    let check = parse_document(&rel_path, &existing, mtime, &[]);
                    if check.ai_excluded {
                        return Ok(PiToolResult::error(
                            "Cannot modify a private (ai_excluded) note.",
                        ));
                    }
                    content
                }
                Err(_) => content,
            }
        } else {
            match vault.read_raw(&rel_path) {
                Ok((existing, mtime)) => {
                    let check = parse_document(&rel_path, &existing, mtime, &[]);
                    if check.ai_excluded {
                        return Ok(PiToolResult::error(
                            "Cannot modify a private (ai_excluded) note.",
                        ));
                    }
                    format!("{}\n\n{}\n", existing.trim_end(), content.trim())
                }
                Err(_) => content,
            }
        };

        let receipt = vault.write_atomic(&rel_path, &next_md)?;
        let all_paths = vault.list_markdown_paths()?;
        let parsed = parse_document(&receipt.path, &next_md, receipt.mtime_ms, &all_paths);
        let saved_path = parsed.path.clone();
        self.db
            .vault()
            .upsert_document(parsed_doc_to_upsert(parsed))
            .await?;
        self.effects.record_written_path(saved_path.clone());

        Ok(PiToolResult::ok(
            format!(
                "Saved Markdown note to '{saved_path}' ({} words).",
                receipt.word_count
            ),
            json!({ "path": saved_path, "wordCount": receipt.word_count }),
        ))
    }
}

/// 4. `memory_recall` — Query Ambra's 5D Persona Memory Palace.
pub struct MemoryRecallTool {
    pub db: DbHandle,
    pub effects: AmbraPiToolSideEffects,
}

fn parse_dimension_opt(raw: Option<&str>) -> Option<PersonaDimension> {
    match raw.map(str::trim) {
        Some("01-profile-relations") => Some(PersonaDimension::ProfileRelations),
        Some("02-life-episodes") => Some(PersonaDimension::LifeEpisodes),
        Some("03-principles-lessons") => Some(PersonaDimension::PrinciplesLessons),
        Some("04-ideas-questions") => Some(PersonaDimension::IdeasQuestions),
        Some("05-psychology-patterns") => Some(PersonaDimension::PsychologyPatterns),
        _ => None,
    }
}

#[async_trait]
impl PiTool for MemoryRecallTool {
    fn name(&self) -> &str {
        "memory_recall"
    }
    fn label(&self) -> &str {
        "召回五维长期记忆"
    }
    fn description(&self) -> &str {
        "Search the user's 5D Persona Memory Palace (profile, life episodes, principles, ideas, psychology patterns)."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Topic, person, principle, or memory keyword to recall" },
                "dimension": {
                    "type": "string",
                    "enum": [
                        "01-profile-relations",
                        "02-life-episodes",
                        "03-principles-lessons",
                        "04-ideas-questions",
                        "05-psychology-patterns"
                    ]
                }
            },
            "required": ["query"]
        })
    }
    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        _on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError> {
        let query = extract_string_arg(&args, "query")
            .ok_or_else(|| AmbraError::Validation("Missing 'query' argument".to_string()))?;
        let dim = parse_dimension_opt(args.get("dimension").and_then(Value::as_str));

        let mut recalled =
            recall_hybrid_with_client(&self.db, None, &query, 10, None, None).await?;
        if let Some(target_dim) = dim {
            recalled.retain(|item| item.memory.dimension == target_dim);
        }
        recalled.truncate(6);
        if recalled.is_empty() {
            return Ok(PiToolResult::ok(
                format!("No active persona memories matched '{query}'."),
                json!({ "count": 0 }),
            ));
        }

        let mut lines = Vec::with_capacity(recalled.len());
        for item in &recalled {
            let ref_id = format!("mem:{}", item.memory.title);
            self.effects.record_verified_ref(ref_id.clone());
            lines.push(format!(
                "- [{}] {}",
                ref_id,
                format_recalled_memory_annotation(item)
            ));
        }
        Ok(PiToolResult::ok(
            lines.join("\n"),
            json!({ "count": lines.len() }),
        ))
    }
}

/// 5. `memory_stage_candidate` — Stage a new L2 memory candidate for user confirmation.
pub struct MemoryStageCandidateTool {
    pub db: DbHandle,
    pub session_id: String,
    pub effects: AmbraPiToolSideEffects,
}

#[async_trait]
impl PiTool for MemoryStageCandidateTool {
    fn name(&self) -> &str {
        "memory_stage_candidate"
    }
    fn label(&self) -> &str {
        "沉淀记忆候选 (L2)"
    }
    fn description(&self) -> &str {
        "Stage an important durable fact, boundary, promise, or life episode into L2 Memory Candidates for user review."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "Concise memory title" },
                "content": { "type": "string", "description": "Self-contained factual description" },
                "dimension": {
                    "type": "string",
                    "enum": [
                        "01-profile-relations",
                        "02-life-episodes",
                        "03-principles-lessons",
                        "04-ideas-questions",
                        "05-psychology-patterns"
                    ]
                },
                "role": {
                    "type": "string",
                    "enum": ["self", "shared-bond", "promise", "boundary"]
                }
            },
            "required": ["title", "content"]
        })
    }
    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        _on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError> {
        let title = extract_string_arg(&args, "title")
            .ok_or_else(|| AmbraError::Validation("Missing 'title'".to_string()))?;
        let content = extract_string_arg(&args, "content")
            .ok_or_else(|| AmbraError::Validation("Missing 'content'".to_string()))?;
        let dimension = parse_dimension_opt(args.get("dimension").and_then(Value::as_str))
            .unwrap_or(PersonaDimension::LifeEpisodes);
        let memory_role = match args.get("role").and_then(Value::as_str) {
            Some("shared-bond") => MemoryRole::SharedBond,
            Some("promise") => MemoryRole::Promise,
            Some("boundary") => MemoryRole::Boundary,
            _ => MemoryRole::SelfRole,
        };

        let norm_hash = ambra_memory::normalized_content_hash(&content);
        let supp_hash = ambra_memory::compute_suppression_hash(dimension, &title, &content);
        let fp = ambra_memory::compute_fingerprint(dimension, &title, &content);

        if self
            .db
            .memory()
            .is_tombstoned(Some(fp), Some(supp_hash.clone()), norm_hash)
            .await?
        {
            return Ok(PiToolResult::ok(
                format!(
                    "Skipped staging '{}' because the user previously rejected or forgot it (tombstone protected).",
                    title
                ),
                json!({ "skipped": true, "reason": "tombstoned" }),
            ));
        }

        if let Some(existing) = self
            .db
            .memory()
            .list_candidates(Some(ambra_core::dto::CandidateStatus::Pending))
            .await?
            .into_iter()
            .find(|c| {
                ambra_memory::compute_suppression_hash(c.dimension, &c.title, &c.content)
                    == supp_hash
            })
        {
            return Ok(PiToolResult::ok(
                format!(
                    "Memory candidate '{}' is already pending review ({}).",
                    existing.title, existing.id
                ),
                json!({ "candidateId": existing.id, "title": existing.title, "deduplicated": true }),
            ));
        }

        let created = self
            .db
            .memory()
            .insert_candidate(NewMemoryCandidate {
                id: None,
                dimension,
                memory_role,
                title: title.clone(),
                content,
                horizon: MemoryHorizon::LongTerm,
                confidence: 0.86,
                salience: 0.80,
                source_refs: vec![format!("chat:{}", self.session_id)],
                suppression_hash: supp_hash,
            })
            .await?;
        self.effects.increment_staged_candidates();

        Ok(PiToolResult::ok(
            format!(
                "Staged L2 memory candidate '{}' ({})",
                created.title, created.id
            ),
            json!({ "candidateId": created.id, "title": created.title }),
        ))
    }
}

/// 6. `open_loop_create` — Track an unresolved commitment or check-in topic.
pub struct OpenLoopCreateTool {
    pub db: DbHandle,
    pub session_id: String,
    pub effects: AmbraPiToolSideEffects,
}

#[async_trait]
impl PiTool for OpenLoopCreateTool {
    fn name(&self) -> &str {
        "open_loop_create"
    }
    fn label(&self) -> &str {
        "登记待跟进事项"
    }
    fn description(&self) -> &str {
        "Register an Open Loop follow-up item when the user mentions an upcoming deadline, promise, or unresolved task."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "topic": { "type": "string", "description": "Short follow-up topic" },
                "detail": { "type": "string", "description": "Context or check-in detail" },
                "dueAfterHours": { "type": "number", "description": "Hours before gentle follow-up (default 12)" }
            },
            "required": ["topic"]
        })
    }
    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        _on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError> {
        let topic = extract_string_arg(&args, "topic")
            .ok_or_else(|| AmbraError::Validation("Missing 'topic'".to_string()))?;
        let detail = extract_string_arg(&args, "detail").unwrap_or_default();
        let due_after_hours = args.get("dueAfterHours").and_then(Value::as_f64);

        let draft = OpenLoopDraft {
            topic: topic.clone(),
            detail,
            emotional_weight: Some(0.65),
            due_after_hours,
            expires_in_hours: None,
            due_after: None,
            expires_at: None,
            source_ref: Some(self.session_id.clone()),
        };
        let created = create_loops_from_drafts(
            &self.db.companion(),
            &[draft],
            Some(&self.session_id),
            Utc::now(),
        )
        .await?;
        let count = created.len();
        self.effects.record_open_loops(created);

        Ok(PiToolResult::ok(
            format!("Registered Open Loop '{topic}' (created={count})."),
            json!({ "topic": topic, "created": count }),
        ))
    }
}

/// 7. `pet_express` — Animate and speak through the interactive desktop pet (built-in or custom character).
pub struct PetExpressTool {
    pub turn_id: String,
    pub pet_tx: Option<mpsc::UnboundedSender<PetExpressPayload>>,
}

#[async_trait]
impl PiTool for PetExpressTool {
    fn name(&self) -> &str {
        "pet_express"
    }
    fn label(&self) -> &str {
        "联动桌宠"
    }
    fn description(&self) -> &str {
        "Trigger an expression, motion, and short speech bubble on the user's desktop pet (built-in or user-installed character)."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "emotion": {
                    "type": "string",
                    "enum": ["idle", "happy", "thinking", "working", "shy", "focus", "sleepy"],
                    "description": "Pet expression / emotion state"
                },
                "bubble": { "type": "string", "description": "Short cute speech bubble text (<= 60 chars)" },
                "action": {
                    "type": "string",
                    "enum": ["bounce", "wave", "sparkle", "nod"],
                    "description": "Motion cue"
                }
            },
            "required": ["emotion", "bubble"]
        })
    }
    async fn execute(
        &self,
        _tool_call_id: &str,
        args: Value,
        _on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError> {
        let emotion = extract_string_arg(&args, "emotion").unwrap_or_else(|| "happy".to_string());
        let bubble = extract_string_arg(&args, "bubble").unwrap_or_else(|| "收到啦~".to_string());
        let action = extract_string_arg(&args, "action").unwrap_or_else(|| "sparkle".to_string());

        let payload = PetExpressPayload {
            turn_id: self.turn_id.clone(),
            emotion: emotion.clone(),
            bubble: bubble.clone(),
            action: action.clone(),
        };
        if let Some(ref tx) = self.pet_tx {
            let _ = tx.send(payload.clone());
        }

        Ok(PiToolResult::ok(
            format!("Desktop pet expressed [{emotion}/{action}]: {bubble}"),
            json!(payload),
        ))
    }
}

/// Builds the full 7-tool Ambra Pi Agent toolkit for a dialogue turn.
pub fn build_ambra_pi_tools(
    db: DbHandle,
    vault: Option<VaultEngine>,
    session_id: String,
    turn_id: String,
    effects: AmbraPiToolSideEffects,
    pet_tx: Option<mpsc::UnboundedSender<PetExpressPayload>>,
) -> Vec<Arc<dyn PiTool>> {
    vec![
        Arc::new(VaultSearchTool {
            db: db.clone(),
            effects: effects.clone(),
        }),
        Arc::new(VaultReadTool {
            db: db.clone(),
            vault: vault.clone(),
            effects: effects.clone(),
        }),
        Arc::new(VaultWriteNoteTool {
            db: db.clone(),
            vault,
            effects: effects.clone(),
        }),
        Arc::new(MemoryRecallTool {
            db: db.clone(),
            effects: effects.clone(),
        }),
        Arc::new(MemoryStageCandidateTool {
            db: db.clone(),
            session_id: session_id.clone(),
            effects: effects.clone(),
        }),
        Arc::new(OpenLoopCreateTool {
            db,
            session_id,
            effects,
        }),
        Arc::new(PetExpressTool { turn_id, pet_tx }),
    ]
}
