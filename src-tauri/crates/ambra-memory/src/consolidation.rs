use std::collections::HashSet;

use ambra_ai::{AiClient, AiSlotKind, ChatCompletionRequest, ChatMessageInput};
use ambra_core::dto::{
    CandidateEdits, MemoryCandidateDto, MemoryHorizon, MemoryRole, MemoryStatus, PersonaDimension,
    PersonaMemoryDto,
};
use ambra_core::{new_prefixed_id, AiSlotConfig, AmbraError};
use ambra_db::repos::memory_repo::{MemorySceneRecord, NewMemoryCandidate, NewPersonaMemory};
use ambra_db::DbHandle;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::recall::slot_is_usable;

const MAX_DETERMINISTIC_FACTS: usize = 16;
const AUTO_PROMOTE_CONFIDENCE_THRESHOLD: f64 = 0.85;
const COSINE_SUPERSEDE_THRESHOLD: f64 = 0.82;
const LEXICAL_SUPERSEDE_THRESHOLD: f64 = 0.55;

/// Normalizes text for tombstone & deduplication matching:
/// lowercase, collapse whitespace, strip punctuation (identical to `ambra_db`).
pub fn normalize_for_tombstone(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut prev_space = true;

    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                normalized.push(lower);
            }
            prev_space = false;
        } else if !prev_space {
            normalized.push(' ');
            prev_space = true;
        }
    }

    normalized.trim().to_string()
}

pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    hex::encode(digest)
}

pub fn normalized_content_hash(text: &str) -> String {
    sha256_hex(&normalize_for_tombstone(text))
}

pub fn dimension_code(dim: PersonaDimension) -> &'static str {
    match dim {
        PersonaDimension::ProfileRelations => "01-profile-relations",
        PersonaDimension::LifeEpisodes => "02-life-episodes",
        PersonaDimension::PrinciplesLessons => "03-principles-lessons",
        PersonaDimension::IdeasQuestions => "04-ideas-questions",
        PersonaDimension::PsychologyPatterns => "05-psychology-patterns",
    }
}

pub fn compute_suppression_hash(dimension: PersonaDimension, title: &str, content: &str) -> String {
    let payload = format!(
        "{}|{}|{}",
        dimension_code(dimension),
        normalize_for_tombstone(title),
        normalize_for_tombstone(content)
    );
    sha256_hex(&payload)
}

pub fn compute_fingerprint(dimension: PersonaDimension, title: &str, content: &str) -> String {
    let payload = format!(
        "fp|{}|{}|{}",
        dimension_code(dimension),
        normalize_for_tombstone(title),
        normalize_for_tombstone(content)
    );
    sha256_hex(&payload)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsolidationInput {
    pub text: String,
    pub source_ref: String,
    pub allow_auto_promote: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedCandidateFact {
    pub dimension: PersonaDimension,
    pub memory_role: MemoryRole,
    pub title: String,
    pub content: String,
    pub horizon: MemoryHorizon,
    pub confidence: f64,
    pub salience: f64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub action_hint: Option<String>,
    #[serde(default)]
    pub evolution_reason: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ConsolidationOutcome {
    pub dropped_tombstoned: usize,
    pub reinforced: Vec<PersonaMemoryDto>,
    pub superseded: Vec<PersonaMemoryDto>,
    pub added: Vec<PersonaMemoryDto>,
    pub staged_candidates: Vec<MemoryCandidateDto>,
}

#[derive(Clone, Debug)]
pub struct ConsolidationPipeline {
    db: DbHandle,
}

impl ConsolidationPipeline {
    pub fn new(db: DbHandle) -> Self {
        Self { db }
    }

    pub async fn consolidate_offline(
        &self,
        input: ConsolidationInput,
    ) -> Result<ConsolidationOutcome, AmbraError> {
        self.consolidate(input, None, None).await
    }

    pub async fn consolidate(
        &self,
        input: ConsolidationInput,
        extraction_ai: Option<(&dyn AiClient, &AiSlotConfig, Option<&str>)>,
        embedding_ai: Option<(&dyn AiClient, &AiSlotConfig, Option<&str>)>,
    ) -> Result<ConsolidationOutcome, AmbraError> {
        let mut outcome = ConsolidationOutcome::default();
        if input.text.trim().is_empty() {
            return Ok(outcome);
        }

        // Input-level tombstone check before any extraction work.
        let input_hash = normalized_content_hash(&input.text);
        if self
            .db
            .memory()
            .is_tombstoned(None, None, input_hash)
            .await?
        {
            outcome.dropped_tombstoned += 1;
            return Ok(outcome);
        }

        let facts = match extraction_ai {
            Some((client, slot, api_key)) if slot_is_usable(slot) => {
                match extract_facts_with_ai(client, slot, api_key, &input.text).await {
                    Ok(ai_facts) if !ai_facts.is_empty() => ai_facts,
                    _ => extract_facts_deterministic(&input.text),
                }
            }
            _ => extract_facts_deterministic(&input.text),
        };

        for fact in facts {
            self.process_fact(fact, &input, embedding_ai, &mut outcome)
                .await?;
        }

        Ok(outcome)
    }

    async fn process_fact(
        &self,
        fact: ExtractedCandidateFact,
        input: &ConsolidationInput,
        embedding_ai: Option<(&dyn AiClient, &AiSlotConfig, Option<&str>)>,
        outcome: &mut ConsolidationOutcome,
    ) -> Result<(), AmbraError> {
        let content_trimmed = fact.content.trim();
        if content_trimmed.is_empty() {
            return Ok(());
        }
        let title_trimmed = if fact.title.trim().is_empty() {
            summarize_title(content_trimmed)
        } else {
            fact.title.trim().to_string()
        };

        let norm_hash = normalized_content_hash(content_trimmed);
        let supp_hash = compute_suppression_hash(fact.dimension, &title_trimmed, content_trimmed);
        let fp = compute_fingerprint(fact.dimension, &title_trimmed, content_trimmed);

        // Tombstone guard across fingerprint, suppression_hash, and normalized_content_hash.
        if self
            .db
            .memory()
            .is_tombstoned(Some(fp.clone()), Some(supp_hash.clone()), norm_hash)
            .await?
        {
            outcome.dropped_tombstoned += 1;
            return Ok(());
        }

        let confidence = fact.confidence.clamp(0.0, 1.0);
        let salience = fact.salience.clamp(0.0, 1.0);

        // Hard Rule: ALL 05-psychology-patterns items and ALL items with confidence < 0.85
        // (or allow_auto_promote == false) MUST go to memory_candidates (STAGE_L2).
        let must_stage_l2 = fact.dimension == PersonaDimension::PsychologyPatterns
            || confidence < AUTO_PROMOTE_CONFIDENCE_THRESHOLD
            || !input.allow_auto_promote;

        // Probe Top-5 existing active memories in the same dimension.
        let existing_in_dim = self
            .db
            .memory()
            .list_memories(Some(fact.dimension), Some(MemoryStatus::Active), None, None)
            .await?;

        let ranked_top5 = rank_top5_same_dimension(
            &title_trimmed,
            content_trimmed,
            &existing_in_dim,
            embedding_ai,
        )
        .await;

        let fact_norm = normalize_for_tombstone(content_trimmed);

        if let Some((top_mem, top_sim, used_cosine)) = ranked_top5.first() {
            let existing_norm = normalize_for_tombstone(&top_mem.content);
            let is_exact_same = existing_norm == fact_norm
                || compute_fingerprint(top_mem.dimension, &top_mem.title, &top_mem.content) == fp;

            if is_exact_same {
                let reinforced = self
                    .db
                    .memory()
                    .reinforce_memory(
                        top_mem.id.clone(),
                        0.05,
                        0.05,
                        non_empty_source_vec(&input.source_ref),
                    )
                    .await?;
                outcome.reinforced.push(reinforced);
                return Ok(());
            }

            if must_stage_l2 {
                return self
                    .stage_candidate_if_new(
                        fact.dimension,
                        fact.memory_role,
                        title_trimmed,
                        content_trimmed.to_string(),
                        fact.horizon,
                        confidence,
                        salience,
                        non_empty_source_vec(&input.source_ref),
                        supp_hash,
                        outcome,
                    )
                    .await;
            }

            let explicit_supersede = fact
                .action_hint
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case("SUPERSEDE"));
            let explicit_reinforce = fact.action_hint.as_deref().is_some_and(|a| {
                a.eq_ignore_ascii_case("REINFORCE") || a.eq_ignore_ascii_case("NOOP")
            });

            if explicit_reinforce
                || (!explicit_supersede
                    && *top_sim >= 0.90
                    && !has_conflict_or_update(&top_mem.content, content_trimmed))
            {
                let reinforced = self
                    .db
                    .memory()
                    .reinforce_memory(
                        top_mem.id.clone(),
                        0.05,
                        0.05,
                        non_empty_source_vec(&input.source_ref),
                    )
                    .await?;
                outcome.reinforced.push(reinforced);
                return Ok(());
            }

            let sim_threshold = if *used_cosine {
                COSINE_SUPERSEDE_THRESHOLD
            } else {
                LEXICAL_SUPERSEDE_THRESHOLD
            };

            let should_supersede = explicit_supersede
                || (*top_sim >= sim_threshold
                    && has_conflict_or_update(&top_mem.content, content_trimmed))
                || (*top_sim >= 0.30
                    && shares_subject_with_shift(top_mem, &title_trimmed, content_trimmed));

            if should_supersede {
                let reason = fact
                    .evolution_reason
                    .clone()
                    .unwrap_or_else(|| "Superseded by newer observation".to_string());
                let scene_id = self
                    .assign_or_create_scene(
                        fact.dimension,
                        &title_trimmed,
                        content_trimmed,
                        top_mem.scene_id.as_deref(),
                    )
                    .await?;
                let superseded = self
                    .db
                    .memory()
                    .supersede_memory(
                        top_mem.id.clone(),
                        NewPersonaMemory {
                            id: None,
                            dimension: fact.dimension,
                            memory_role: fact.memory_role,
                            title: title_trimmed,
                            content: content_trimmed.to_string(),
                            horizon: fact.horizon,
                            confidence,
                            weight: 0.80,
                            salience,
                            valid_at: None,
                            evolution_prev_id: None,
                            evolution_reason: None,
                            scene_id,
                            source_refs: non_empty_source_vec(&input.source_ref),
                            tags: fact.tags,
                            fingerprint: fp,
                        },
                        reason,
                    )
                    .await?;
                outcome.superseded.push(superseded);
                return Ok(());
            }
        } else if must_stage_l2 {
            return self
                .stage_candidate_if_new(
                    fact.dimension,
                    fact.memory_role,
                    title_trimmed,
                    content_trimmed.to_string(),
                    fact.horizon,
                    confidence,
                    salience,
                    non_empty_source_vec(&input.source_ref),
                    supp_hash,
                    outcome,
                )
                .await;
        }

        // ADD new active memory with MemScene thematic clustering
        let scene_id = self
            .assign_or_create_scene(fact.dimension, &title_trimmed, content_trimmed, None)
            .await?;
        let added = self
            .db
            .memory()
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: fact.dimension,
                memory_role: fact.memory_role,
                title: title_trimmed,
                content: content_trimmed.to_string(),
                horizon: fact.horizon,
                confidence,
                weight: 0.75,
                salience,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id,
                source_refs: non_empty_source_vec(&input.source_ref),
                tags: fact.tags,
                fingerprint: fp,
            })
            .await?;
        outcome.added.push(added);
        Ok(())
    }

    async fn assign_or_create_scene(
        &self,
        dimension: PersonaDimension,
        title: &str,
        content: &str,
        preferred_scene_id: Option<&str>,
    ) -> Result<Option<String>, AmbraError> {
        let existing_scenes = self.db.memory().list_scenes(Some(dimension)).await?;
        let now = Utc::now().to_rfc3339();
        let combined = format!("{title} {content}");

        if let Some(pref_id) = preferred_scene_id {
            if let Some(mut scene) = existing_scenes.iter().find(|s| s.id == pref_id).cloned() {
                scene.member_count = scene.member_count.saturating_add(1);
                scene.updated_at = now;
                let id = scene.id.clone();
                self.db.memory().upsert_scene(scene).await?;
                return Ok(Some(id));
            }
        }

        let mut best: Option<(MemorySceneRecord, f64)> = None;
        for scene in existing_scenes {
            let scene_text = format!("{} {}", scene.title, scene.summary);
            let sim = lexical_similarity(&combined, &scene_text);
            if sim >= 0.35 && best.as_ref().is_none_or(|(_, best_sim)| sim > *best_sim) {
                best = Some((scene, sim));
            }
        }

        if let Some((mut matched, _)) = best {
            matched.member_count = matched.member_count.saturating_add(1);
            matched.updated_at = now;
            let id = matched.id.clone();
            self.db.memory().upsert_scene(matched).await?;
            return Ok(Some(id));
        }

        let new_id = new_prefixed_id("scene");
        let summary: String = content.chars().take(160).collect();
        self.db
            .memory()
            .upsert_scene(MemorySceneRecord {
                id: new_id.clone(),
                title: title.to_string(),
                summary,
                dimension,
                member_count: 1,
                updated_at: now,
            })
            .await?;
        Ok(Some(new_id))
    }

    #[allow(clippy::too_many_arguments)]
    async fn stage_candidate_if_new(
        &self,
        dimension: PersonaDimension,
        memory_role: MemoryRole,
        title: String,
        content: String,
        horizon: MemoryHorizon,
        confidence: f64,
        salience: f64,
        source_refs: Vec<String>,
        suppression_hash: String,
        outcome: &mut ConsolidationOutcome,
    ) -> Result<(), AmbraError> {
        let pending = self
            .db
            .memory()
            .list_candidates(Some(ambra_core::dto::CandidateStatus::Pending))
            .await?;
        let norm_new = normalize_for_tombstone(&content);
        if pending
            .iter()
            .any(|c| c.dimension == dimension && normalize_for_tombstone(&c.content) == norm_new)
        {
            return Ok(());
        }

        let cand = self
            .db
            .memory()
            .insert_candidate(NewMemoryCandidate {
                id: None,
                dimension,
                memory_role,
                title,
                content,
                horizon,
                confidence,
                salience,
                source_refs,
                suppression_hash,
            })
            .await?;
        outcome.staged_candidates.push(cand);
        Ok(())
    }

    pub async fn promote_candidate(
        &self,
        id: &str,
        edits: Option<CandidateEdits>,
    ) -> Result<PersonaMemoryDto, AmbraError> {
        let all = self.db.memory().list_candidates(None).await?;
        let cand = all
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| AmbraError::Validation(format!("Candidate '{id}' not found")))?;

        let dim = edits
            .as_ref()
            .and_then(|e| e.dimension)
            .unwrap_or(cand.dimension);
        let title = edits
            .as_ref()
            .and_then(|e| e.title.clone())
            .unwrap_or(cand.title);
        let content = edits
            .as_ref()
            .and_then(|e| e.content.clone())
            .unwrap_or(cand.content);
        let fp = compute_fingerprint(dim, &title, &content);

        self.db
            .memory()
            .promote_candidate(id.to_string(), edits, fp)
            .await
    }

    pub async fn reject_candidate(&self, id: &str) -> Result<(), AmbraError> {
        let all = self.db.memory().list_candidates(None).await?;
        let cand = all
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| AmbraError::Validation(format!("Candidate '{id}' not found")))?;

        let norm_hash = normalized_content_hash(&cand.content);
        self.db
            .memory()
            .reject_candidate(id.to_string(), norm_hash)
            .await
    }

    pub async fn forget_memory(&self, id: &str) -> Result<(), AmbraError> {
        let mem = self
            .db
            .memory()
            .get_memory(id.to_string())
            .await?
            .ok_or_else(|| AmbraError::Validation(format!("Memory '{id}' not found")))?;

        let norm_hash = normalized_content_hash(&mem.content);
        let supp_hash = compute_suppression_hash(mem.dimension, &mem.title, &mem.content);
        self.db
            .memory()
            .forget_memory(id.to_string(), norm_hash, Some(supp_hash))
            .await
    }
}

fn non_empty_source_vec(source_ref: &str) -> Vec<String> {
    let trimmed = source_ref.trim();
    if trimmed.is_empty() {
        Vec::new()
    } else {
        vec![trimmed.to_string()]
    }
}

async fn rank_top5_same_dimension(
    title: &str,
    content: &str,
    existing: &[PersonaMemoryDto],
    embedding_ai: Option<(&dyn AiClient, &AiSlotConfig, Option<&str>)>,
) -> Vec<(PersonaMemoryDto, f64, bool)> {
    if existing.is_empty() {
        return Vec::new();
    }

    let query_text = format!("{title}\n{content}");
    let mut cosine_scores: Option<Vec<f64>> = None;

    if let Some((client, slot, api_key)) = embedding_ai {
        if slot_is_usable(slot) && existing.len() <= 32 {
            let mut inputs = Vec::with_capacity(existing.len() + 1);
            inputs.push(query_text.clone());
            for mem in existing {
                inputs.push(format!("{}\n{}", mem.title, mem.content));
            }
            if let Ok(vecs) = client.embed(slot, api_key, inputs).await {
                if vecs.len() == existing.len() + 1 {
                    let q_vec = &vecs[0];
                    let scores: Vec<f64> = vecs[1..]
                        .iter()
                        .map(|v| cosine_similarity(q_vec, v))
                        .collect();
                    cosine_scores = Some(scores);
                }
            }
        }
    }

    let mut scored: Vec<(PersonaMemoryDto, f64, bool)> = existing
        .iter()
        .enumerate()
        .map(|(idx, mem)| {
            let mem_text = format!("{} {}", mem.title, mem.content);
            let lex = lexical_similarity(&query_text, &mem_text);
            let (sim, used_cos) = match &cosine_scores {
                Some(scores) => (scores[idx].max(lex), true),
                None => (lex, false),
            };
            (mem.clone(), sim, used_cos)
        })
        .collect();

    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.truncate(5);
    scored
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= f64::EPSILON {
        0.0
    } else {
        (dot / denom).clamp(-1.0, 1.0)
    }
}

pub(crate) fn lexical_similarity(a: &str, b: &str) -> f64 {
    let norm_a = normalize_for_tombstone(a);
    let norm_b = normalize_for_tombstone(b);
    if norm_a.is_empty() || norm_b.is_empty() {
        return 0.0;
    }
    if norm_a == norm_b {
        return 1.0;
    }

    let tokens_a: HashSet<&str> = norm_a.split_whitespace().collect();
    let tokens_b: HashSet<&str> = norm_b.split_whitespace().collect();
    let token_jaccard = if tokens_a.is_empty() || tokens_b.is_empty() {
        0.0
    } else {
        let inter = tokens_a.intersection(&tokens_b).count() as f64;
        let union = tokens_a.union(&tokens_b).count() as f64;
        inter / union
    };

    let bigrams_a = char_bigrams(&norm_a);
    let bigrams_b = char_bigrams(&norm_b);
    let dice = if bigrams_a.is_empty() || bigrams_b.is_empty() {
        0.0
    } else {
        let inter = bigrams_a.intersection(&bigrams_b).count() as f64;
        (2.0 * inter) / ((bigrams_a.len() + bigrams_b.len()) as f64)
    };

    token_jaccard.max(dice)
}

fn char_bigrams(s: &str) -> HashSet<(char, char)> {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

fn has_conflict_or_update(old_content: &str, new_content: &str) -> bool {
    let old_norm = normalize_for_tombstone(old_content);
    let new_norm = normalize_for_tombstone(new_content);
    if old_norm == new_norm {
        return false;
    }
    // Negation / shift markers or distinct factual values
    let shift_markers = [
        "不再",
        "改用",
        "换成",
        "改为",
        "搬到",
        "目前",
        "现在",
        "instead",
        "moved to",
        "switched to",
        "no longer",
        "stopped",
        "changed",
        "now ",
        "not ",
        "never ",
    ];
    let old_lower = old_content.to_lowercase();
    let new_lower = new_content.to_lowercase();
    if shift_markers
        .iter()
        .any(|m| new_lower.contains(m) || old_lower.contains(m))
    {
        return true;
    }

    // Distinct concrete numeric values (e.g. "睡 7 小时" vs "睡 9 小时", years, targets) indicate a factual update.
    let old_nums = extract_numeric_tokens(&old_lower);
    let new_nums = extract_numeric_tokens(&new_lower);
    !old_nums.is_empty() && !new_nums.is_empty() && old_nums != new_nums
}

fn extract_numeric_tokens(s: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut current = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() || (ch == '.' && !current.is_empty()) {
            current.push(ch);
        } else if !current.is_empty() {
            out.insert(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.insert(current);
    }
    out
}

fn shares_subject_with_shift(
    existing: &PersonaMemoryDto,
    new_title: &str,
    new_content: &str,
) -> bool {
    let title_sim = lexical_similarity(&existing.title, new_title);
    let shift_markers = [
        "不再",
        "改用",
        "换成",
        "改为",
        "搬到",
        "目前",
        "现在",
        "instead",
        "moved to",
        "switched to",
        "no longer",
        "stopped",
        "changed",
        "now ",
    ];
    let lower = new_content.to_lowercase();
    let has_shift = shift_markers.iter().any(|m| lower.contains(m));
    has_shift && (title_sim >= 0.45 || lexical_similarity(&existing.content, new_content) >= 0.35)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAiFactEnvelope {
    #[serde(default)]
    facts: Vec<RawAiFact>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAiFact {
    dimension: Option<String>,
    #[serde(alias = "memory_role")]
    memory_role: Option<String>,
    title: Option<String>,
    content: Option<String>,
    horizon: Option<String>,
    confidence: Option<f64>,
    salience: Option<f64>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(alias = "action_hint", alias = "action")]
    action_hint: Option<String>,
    #[serde(alias = "evolution_reason")]
    evolution_reason: Option<String>,
}

async fn extract_facts_with_ai(
    client: &dyn AiClient,
    slot: &AiSlotConfig,
    api_key: Option<&str>,
    text: &str,
) -> Result<Vec<ExtractedCandidateFact>, AmbraError> {
    let system_prompt = concat!(
        "You extract structured long-term persona memory facts from user notes or conversations.\n",
        "Return ONLY JSON matching {\"facts\": [{\"dimension\": \"01-profile-relations\"|\"02-life-episodes\"|\"03-principles-lessons\"|\"04-ideas-questions\"|\"05-psychology-patterns\", ",
        "\"memoryRole\": \"self\"|\"shared-bond\"|\"promise\"|\"boundary\", ",
        "\"title\": \"short title\", \"content\": \"concise self-contained fact\", ",
        "\"horizon\": \"session\"|\"phase\"|\"long-term\", \"confidence\": 0.0..1.0, \"salience\": 0.0..1.0, ",
        "\"tags\": [\"...\"], \"actionHint\": \"ADD\"|\"SUPERSEDE\"|\"REINFORCE\", \"evolutionReason\": \"optional\"}]}.\n",
        "Keep facts grounded strictly in the provided text. Do not invent facts."
    );

    let req = ChatCompletionRequest {
        slot: AiSlotKind::Background,
        messages: vec![
            ChatMessageInput::text("system", system_prompt),
            ChatMessageInput::text("user", text),
        ],
        temperature: Some(0.1),
        max_tokens: Some(1600),
        json_mode: true,
        tools: Vec::new(),
    };

    let resp = client.complete_chat(slot, api_key, req).await?;
    parse_ai_facts_json(&resp.content)
}

pub(crate) fn parse_ai_facts_json(raw: &str) -> Result<Vec<ExtractedCandidateFact>, AmbraError> {
    let cleaned = strip_markdown_json_fence(raw);
    let raw_facts: Vec<RawAiFact> = if cleaned.trim_start().starts_with('[') {
        serde_json::from_str::<Vec<RawAiFact>>(cleaned)
            .map_err(|e| AmbraError::AiProvider(format!("Failed to parse AI facts array: {e}")))?
    } else {
        let env = serde_json::from_str::<RawAiFactEnvelope>(cleaned).map_err(|e| {
            AmbraError::AiProvider(format!("Failed to parse AI facts JSON object: {e}"))
        })?;
        env.facts
    };

    let mut out = Vec::new();
    for item in raw_facts {
        let Some(content) = item
            .content
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        let dimension = item
            .dimension
            .as_deref()
            .and_then(parse_dimension_lenient)
            .unwrap_or_else(|| classify_dimension_rule(&content));
        let memory_role = item
            .memory_role
            .as_deref()
            .and_then(parse_role_lenient)
            .unwrap_or_else(|| classify_role_rule(&content));
        let horizon = item
            .horizon
            .as_deref()
            .and_then(parse_horizon_lenient)
            .unwrap_or(MemoryHorizon::LongTerm);
        let title = item
            .title
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| summarize_title(&content));

        out.push(ExtractedCandidateFact {
            dimension,
            memory_role,
            title,
            content,
            horizon,
            confidence: item.confidence.unwrap_or(0.8).clamp(0.0, 1.0),
            salience: item.salience.unwrap_or(0.6).clamp(0.0, 1.0),
            tags: item.tags,
            action_hint: item.action_hint,
            evolution_reason: item.evolution_reason,
        });
    }

    Ok(out)
}

fn strip_markdown_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix("```") {
        let without_lang = after_open
            .strip_prefix("json")
            .or_else(|| after_open.strip_prefix("JSON"))
            .unwrap_or(after_open)
            .trim_start_matches(['\r', '\n']);
        if let Some(idx) = without_lang.rfind("```") {
            return without_lang[..idx].trim();
        }
        return without_lang.trim();
    }
    trimmed
}

fn parse_dimension_lenient(s: &str) -> Option<PersonaDimension> {
    let norm = s.trim().to_lowercase();
    match norm.as_str() {
        "01-profile-relations" | "profile-relations" | "profile" | "relations" => {
            Some(PersonaDimension::ProfileRelations)
        }
        "02-life-episodes" | "life-episodes" | "episodes" | "life" => {
            Some(PersonaDimension::LifeEpisodes)
        }
        "03-principles-lessons" | "principles-lessons" | "principles" | "lessons" => {
            Some(PersonaDimension::PrinciplesLessons)
        }
        "04-ideas-questions" | "ideas-questions" | "ideas" | "questions" => {
            Some(PersonaDimension::IdeasQuestions)
        }
        "05-psychology-patterns" | "psychology-patterns" | "psychology" | "patterns" => {
            Some(PersonaDimension::PsychologyPatterns)
        }
        _ => None,
    }
}

fn parse_role_lenient(s: &str) -> Option<MemoryRole> {
    match s.trim().to_lowercase().as_str() {
        "self" | "selfrole" => Some(MemoryRole::SelfRole),
        "shared-bond" | "shared_bond" | "sharedbond" => Some(MemoryRole::SharedBond),
        "promise" => Some(MemoryRole::Promise),
        "boundary" => Some(MemoryRole::Boundary),
        _ => None,
    }
}

fn parse_horizon_lenient(s: &str) -> Option<MemoryHorizon> {
    match s.trim().to_lowercase().as_str() {
        "session" => Some(MemoryHorizon::Session),
        "phase" => Some(MemoryHorizon::Phase),
        "long-term" | "long_term" | "longterm" => Some(MemoryHorizon::LongTerm),
        _ => None,
    }
}

/// Deterministic offline Markdown / plain-text candidate fact extractor used when AI
/// is disabled, unconfigured, or offline.
pub fn extract_facts_deterministic(text: &str) -> Vec<ExtractedCandidateFact> {
    let body = strip_frontmatter_for_extraction(text);
    let mut seen_norm: HashSet<String> = HashSet::new();
    let mut facts = Vec::new();
    let mut in_code_fence = false;
    let mut current_heading: Option<String> = None;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence || trimmed.is_empty() || trimmed.starts_with("<!--") {
            continue;
        }

        if let Some(heading_text) = parse_heading_text(trimmed) {
            current_heading = Some(heading_text);
            continue;
        }

        let cleaned_line = strip_markdown_list_prefix(trimmed);
        if cleaned_line.chars().count() < 6 || !cleaned_line.chars().any(char::is_alphanumeric) {
            continue;
        }

        let norm = normalize_for_tombstone(cleaned_line);
        if norm.is_empty() || !seen_norm.insert(norm) {
            continue;
        }

        let dimension = classify_dimension_rule(cleaned_line);
        let memory_role = classify_role_rule(cleaned_line);
        let horizon = if dimension == PersonaDimension::LifeEpisodes {
            MemoryHorizon::Phase
        } else {
            MemoryHorizon::LongTerm
        };
        let title = if let Some(ref h) = current_heading {
            if cleaned_line.chars().count() <= 36 {
                cleaned_line.to_string()
            } else {
                format!(
                    "{}: {}",
                    summarize_title_len(h, 16),
                    summarize_title(cleaned_line)
                )
            }
        } else {
            summarize_title(cleaned_line)
        };

        let confidence = if memory_role == MemoryRole::Boundary
            || dimension == PersonaDimension::PrinciplesLessons
        {
            0.88
        } else {
            0.78
        };

        facts.push(ExtractedCandidateFact {
            dimension,
            memory_role,
            title,
            content: cleaned_line.to_string(),
            horizon,
            confidence,
            salience: if memory_role == MemoryRole::Boundary {
                0.85
            } else {
                0.60
            },
            tags: Vec::new(),
            action_hint: None,
            evolution_reason: None,
        });

        if facts.len() >= MAX_DETERMINISTIC_FACTS {
            break;
        }
    }

    facts
}

fn strip_frontmatter_for_extraction(raw: &str) -> &str {
    let trimmed = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let after_open = if let Some(rest) = trimmed.strip_prefix("---\r\n") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("---\n") {
        rest
    } else {
        return raw;
    };

    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        let stripped = line.trim_end_matches(['\r', '\n']);
        offset += line.len();
        if stripped == "---" || stripped == "..." {
            return &after_open[offset..];
        }
    }
    raw
}

fn parse_heading_text(line: &str) -> Option<String> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = line[hashes..].trim();
        if !rest.is_empty() {
            return Some(rest.trim_end_matches('#').trim().to_string());
        }
    }
    None
}

fn strip_markdown_list_prefix(line: &str) -> &str {
    let mut s = line.trim();
    if let Some(rest) = s
        .strip_prefix("- [ ] ")
        .or_else(|| s.strip_prefix("- [x] "))
        .or_else(|| s.strip_prefix("- [X] "))
        .or_else(|| s.strip_prefix("* [ ] "))
        .or_else(|| s.strip_prefix("* [x] "))
    {
        s = rest.trim();
    } else if let Some(rest) = s
        .strip_prefix("- ")
        .or_else(|| s.strip_prefix("* "))
        .or_else(|| s.strip_prefix("+ "))
        .or_else(|| s.strip_prefix("> "))
    {
        s = rest.trim();
    } else if let Some((num, rest)) = s.split_once(". ") {
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
            s = rest.trim();
        }
    }
    s
}

fn summarize_title(content: &str) -> String {
    summarize_title_len(content, 48)
}

fn summarize_title_len(content: &str, max_chars: usize) -> String {
    let clean: String = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn classify_role_rule(text: &str) -> MemoryRole {
    let lower = text.to_lowercase();
    if [
        "不要", "禁止", "红线", "绝不", "边界", "never", "do not", "must not", "boundary",
        "red line",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        MemoryRole::Boundary
    } else if ["承诺", "答应", "约定", "保证", "promise", "commit"]
        .iter()
        .any(|kw| lower.contains(kw))
    {
        MemoryRole::Promise
    } else if [
        "我们", "一起", "纪念", "朋友", "家人", "伴侣", "partner", "together", "shared",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        MemoryRole::SharedBond
    } else {
        MemoryRole::SelfRole
    }
}

fn classify_dimension_rule(text: &str) -> PersonaDimension {
    let lower = text.to_lowercase();
    if [
        "焦虑",
        "内耗",
        "拖延",
        "逃避",
        "心理",
        "情绪",
        "模式",
        "习惯性",
        "anxiety",
        "pattern",
        "procrastinat",
        "trigger",
        "burnout",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        PersonaDimension::PsychologyPatterns
    } else if [
        "不要",
        "禁止",
        "红线",
        "绝不",
        "边界",
        "原则",
        "教训",
        "规律",
        "应该",
        "never",
        "must not",
        "principle",
        "lesson",
        "rule",
        "boundary",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        PersonaDimension::PrinciplesLessons
    } else if [
        "想法",
        "如果",
        "问题",
        "为什么",
        "计划",
        "打算",
        "探索",
        "思考",
        "idea",
        "question",
        "wonder",
        "explore",
        "?",
        "？",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        PersonaDimension::IdeasQuestions
    } else if [
        "我叫",
        "我是",
        "住在",
        "居住",
        "职业",
        "喜欢",
        "讨厌",
        "偏好",
        "朋友",
        "家人",
        "关系",
        "live in",
        "work as",
        "prefer",
        "allergic",
        "switched to",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        PersonaDimension::ProfileRelations
    } else {
        PersonaDimension::LifeEpisodes
    }
}

#[cfg(test)]
mod conflict_tests {
    use super::*;

    #[test]
    fn has_conflict_or_update_distinguishes_paraphrase_from_real_factual_shift() {
        assert!(!has_conflict_or_update(
            "喜欢纯本地优先的 Markdown 笔记工具",
            "偏好纯本地优先的 Markdown 笔记应用"
        ));
        assert!(has_conflict_or_update(
            "平时在早上喝美式咖啡",
            "现在改用乌龙茶，不再喝咖啡"
        ));
        assert!(has_conflict_or_update(
            "每天计划睡 7 小时",
            "每天计划睡 8 小时"
        ));
    }
}
