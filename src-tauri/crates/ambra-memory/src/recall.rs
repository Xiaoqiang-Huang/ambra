use ambra_ai::AiClient;
use ambra_core::dto::{BudgetBucket, MemoryStatus, PersonaDimension};
use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError};
use ambra_db::repos::memory_repo::RecalledMemory;
use ambra_db::DbHandle;
use chrono::Local;

use crate::consolidation::normalize_for_tombstone;

const HISTORICAL_INTENT_KEYWORDS: &[&str] = &[
    "以前",
    "曾经",
    "去年",
    "过去",
    "之前",
    "formerly",
    "used to",
    "back then",
    "previously",
    "in the past",
];

const DEFAULT_MEMORY_EMBEDDING_BATCH_SIZE: usize = 32;
const MAX_REBUILD_EMBEDDING_BATCHES: usize = 8;

/// Returns `true` when the query expresses historical / bitemporal intent
/// (e.g. asking how things used to be rather than only current active truths).
pub fn has_historical_intent(query: &str) -> bool {
    let lower = query.to_lowercase();
    HISTORICAL_INTENT_KEYWORDS
        .iter()
        .any(|kw| lower.contains(kw))
}

/// Formats a recalled memory with `[valid_at .. invalid_at]` annotation when it
/// represents a superseded/historical state.
pub fn format_recalled_memory_annotation(item: &RecalledMemory) -> String {
    let mem = &item.memory;
    if mem.status == MemoryStatus::Superseded || mem.invalid_at.is_some() {
        let end = mem.invalid_at.as_deref().unwrap_or("present");
        format!(
            "[{} | {} .. {}] {}: {}",
            mem.title,
            mem.valid_at,
            end,
            mem.status_label(),
            mem.content
        )
    } else {
        format!("[{}] {}", mem.title, mem.content)
    }
}

trait MemoryStatusLabel {
    fn status_label(&self) -> &'static str;
}

impl MemoryStatusLabel for ambra_core::dto::PersonaMemoryDto {
    fn status_label(&self) -> &'static str {
        match self.status {
            MemoryStatus::Active => "active",
            MemoryStatus::Superseded => "superseded",
            MemoryStatus::Expired => "expired",
            MemoryStatus::Forgotten => "forgotten",
        }
    }
}

pub fn slot_is_usable(slot: &AiSlotConfig) -> bool {
    slot.enabled && slot.provider != AiProviderKind::Disabled && !slot.model.trim().is_empty()
}

/// Embeds a batch of pending `persona_memories` rows and ensures `vec_*` tables
/// match the embedding dimension (rebuilding all vector tables cleanly on mismatch).
pub async fn embed_pending_memories_batch(
    db: &DbHandle,
    ai: &dyn AiClient,
    slot: &AiSlotConfig,
    api_key: Option<&str>,
    batch_size: usize,
    daily_embedding_limit: Option<u32>,
) -> Result<usize, AmbraError> {
    if !slot_is_usable(slot) || batch_size == 0 {
        return Ok(0);
    }

    let pending = db.memory().fetch_pending_memories(batch_size).await?;
    if pending.is_empty() {
        return Ok(0);
    }

    if let Some(limit) = daily_embedding_limit {
        let today = Local::now().format("%Y-%m-%d").to_string();
        db.budget()
            .try_consume(today, BudgetBucket::Embedding, limit, 0, 0)
            .await?;
    }

    let inputs: Vec<String> = pending
        .iter()
        .map(|m| {
            if m.title.trim().is_empty() {
                m.content.clone()
            } else {
                format!("{}\n{}", m.title, m.content)
            }
        })
        .collect();

    let vectors = ai.embed(slot, api_key, inputs).await?;
    if vectors.len() != pending.len() {
        return Err(AmbraError::AiProvider(format!(
            "Embedding vector count mismatch: expected {}, got {}",
            pending.len(),
            vectors.len()
        )));
    }

    let dim = vectors.first().map(Vec::len).unwrap_or(0);
    if dim == 0 {
        return Err(AmbraError::AiProvider(
            "Embedding provider returned empty vector".to_string(),
        ));
    }

    db.ensure_vector_tables(dim, &slot.model).await?;

    let count = pending.len();
    let items: Vec<(i64, Vec<f32>)> = pending
        .into_iter()
        .zip(vectors)
        .map(|(m, v)| (m.rowid_key, v))
        .collect();
    db.memory().mark_memories_embedded(items).await?;

    Ok(count)
}

/// Computes a single query embedding (if embedding slot is enabled), ensures vector tables
/// match the model dimension, and embeds pending memories — returning the reusable vector
/// so callers (memory recall, vault search, screen search) avoid duplicate embedding calls.
pub async fn embed_query_and_sync_memories(
    db: &DbHandle,
    ai: Option<(&dyn AiClient, &AiSlotConfig, Option<&str>)>,
    query: &str,
    daily_embedding_limit: Option<u32>,
) -> Result<Option<Vec<f32>>, AmbraError> {
    if query.trim().is_empty() {
        return Ok(None);
    }
    let Some((client, slot, api_key)) = ai else {
        return Ok(None);
    };
    if !slot_is_usable(slot) {
        return Ok(None);
    }
    if let Ok(mut vecs) = client.embed(slot, api_key, vec![query.to_string()]).await {
        if let Some(q_vec) = vecs.pop().filter(|v| !v.is_empty()) {
            let dim = q_vec.len();
            let rebuilt = db.ensure_vector_tables(dim, &slot.model).await?;
            let max_batches = if rebuilt {
                MAX_REBUILD_EMBEDDING_BATCHES
            } else {
                1
            };
            for _ in 0..max_batches {
                match embed_pending_memories_batch(
                    db,
                    client,
                    slot,
                    api_key,
                    DEFAULT_MEMORY_EMBEDDING_BATCH_SIZE,
                    daily_embedding_limit,
                )
                .await
                {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return Ok(Some(q_vec));
        }
    }
    Ok(None)
}

/// Executes hybrid memory recall using an already-computed optional query embedding vector
/// (reused across memory, vault, and screen search in the same turn).
pub async fn recall_hybrid_with_vector(
    db: &DbHandle,
    query: &str,
    query_embedding: Option<Vec<f32>>,
    limit: usize,
    include_historical_override: Option<bool>,
) -> Result<Vec<RecalledMemory>, AmbraError> {
    if limit == 0 || query.trim().is_empty() {
        return Ok(Vec::new());
    }

    let include_historical =
        include_historical_override.unwrap_or_else(|| has_historical_intent(query));

    let results = db
        .memory()
        .recall_hybrid(
            query.to_string(),
            query_embedding,
            include_historical,
            limit,
        )
        .await?;

    let ids: Vec<String> = results.iter().map(|r| r.memory.id.clone()).collect();
    if !ids.is_empty() {
        db.memory().increment_recall_stats(ids).await?;
    }

    Ok(results)
}

/// Executes hybrid memory recall (vector KNN + FTS5 BM25 + RRF + ACT-R + boundary boost),
/// gracefully degrading to FTS5 when embedding is disabled or unavailable, handling
/// dimension mismatches & pending memory embeddings, detecting historical intent,
/// and incrementing recall stats via `DbWriteActor`.
pub async fn recall_hybrid_with_client(
    db: &DbHandle,
    ai: Option<(&dyn AiClient, &AiSlotConfig, Option<&str>)>,
    query: &str,
    limit: usize,
    include_historical_override: Option<bool>,
    daily_embedding_limit: Option<u32>,
) -> Result<Vec<RecalledMemory>, AmbraError> {
    if limit == 0 || query.trim().is_empty() {
        return Ok(Vec::new());
    }

    let query_embedding =
        embed_query_and_sync_memories(db, ai, query, daily_embedding_limit).await?;

    recall_hybrid_with_vector(
        db,
        query,
        query_embedding,
        limit,
        include_historical_override,
    )
    .await
}

#[derive(Clone)]
pub struct MemoryEngine<C: AiClient> {
    pub db: DbHandle,
    pub ai: C,
    embedding_slot: Option<AiSlotConfig>,
    embedding_api_key: Option<String>,
    daily_embedding_limit: Option<u32>,
}

impl<C: AiClient> MemoryEngine<C> {
    pub fn new(db: DbHandle, ai: C) -> Self {
        Self {
            db,
            ai,
            embedding_slot: None,
            embedding_api_key: None,
            daily_embedding_limit: None,
        }
    }

    pub fn with_embedding_slot(mut self, slot: AiSlotConfig, api_key: Option<String>) -> Self {
        self.embedding_slot = Some(slot);
        self.embedding_api_key = api_key;
        self
    }

    pub fn with_daily_embedding_limit(mut self, limit: u32) -> Self {
        self.daily_embedding_limit = Some(limit);
        self
    }

    pub fn set_embedding_slot(&mut self, slot: Option<AiSlotConfig>, api_key: Option<String>) {
        self.embedding_slot = slot;
        self.embedding_api_key = api_key;
    }

    pub fn normalize_for_tombstone(text: &str) -> String {
        normalize_for_tombstone(text)
    }

    pub fn supported_dimensions() -> [PersonaDimension; 5] {
        [
            PersonaDimension::ProfileRelations,
            PersonaDimension::LifeEpisodes,
            PersonaDimension::PrinciplesLessons,
            PersonaDimension::IdeasQuestions,
            PersonaDimension::PsychologyPatterns,
        ]
    }

    pub async fn sync_pending_embeddings(&self, batch_size: usize) -> Result<usize, AmbraError> {
        let Some(slot) = self.embedding_slot.as_ref() else {
            return Ok(0);
        };
        embed_pending_memories_batch(
            &self.db,
            &self.ai,
            slot,
            self.embedding_api_key.as_deref(),
            batch_size,
            self.daily_embedding_limit,
        )
        .await
    }

    pub async fn recall_hybrid(
        &self,
        query: &str,
        limit: usize,
        include_historical_override: Option<bool>,
    ) -> Result<Vec<RecalledMemory>, AmbraError> {
        let ai_ctx = self.embedding_slot.as_ref().map(|slot| {
            (
                &self.ai as &dyn AiClient,
                slot,
                self.embedding_api_key.as_deref(),
            )
        });

        recall_hybrid_with_client(
            &self.db,
            ai_ctx,
            query,
            limit,
            include_historical_override,
            self.daily_embedding_limit,
        )
        .await
    }
}
