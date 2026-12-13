use std::collections::HashSet;

use ambra_core::dto::{
    CandidateEdits, CandidateStatus, CoreMemoryBlockDto, MemoryCandidateDto, MemoryHorizon,
    MemoryRole, MemoryStatus, PersonaDimension, PersonaMemoryDto,
};
use ambra_core::{new_prefixed_id, AmbraError};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::fts::{build_fts5_match_query, build_fts5_or_query, fuse_rrf, DEFAULT_RRF_K};
use crate::repos::{
    candidate_status_to_str, dimension_to_str, horizon_to_str, memory_status_to_str,
    parse_json_vec, role_to_str, str_to_candidate_status, str_to_dimension, str_to_horizon,
    str_to_memory_status, str_to_role,
};
use crate::vec::{
    query_vec_persona_memories, upsert_vec_persona_memory, vector_table_exists,
    VEC_PERSONA_MEMORIES,
};
use crate::DbHandle;

#[derive(Debug, Clone)]
pub struct NewPersonaMemory {
    pub id: Option<String>,
    pub dimension: PersonaDimension,
    pub memory_role: MemoryRole,
    pub title: String,
    pub content: String,
    pub horizon: MemoryHorizon,
    pub confidence: f64,
    pub weight: f64,
    pub salience: f64,
    pub valid_at: Option<String>,
    pub evolution_prev_id: Option<String>,
    pub evolution_reason: Option<String>,
    pub scene_id: Option<String>,
    pub source_refs: Vec<String>,
    pub tags: Vec<String>,
    pub fingerprint: String,
}

#[derive(Debug, Clone)]
pub struct NewMemoryCandidate {
    pub id: Option<String>,
    pub dimension: PersonaDimension,
    pub memory_role: MemoryRole,
    pub title: String,
    pub content: String,
    pub horizon: MemoryHorizon,
    pub confidence: f64,
    pub salience: f64,
    pub source_refs: Vec<String>,
    pub suppression_hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecalledMemory {
    pub memory: PersonaMemoryDto,
    pub score: f64,
    pub rrf_score: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingMemoryRecord {
    pub rowid_key: i64,
    pub id: String,
    pub title: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemorySceneRecord {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub dimension: PersonaDimension,
    pub member_count: usize,
    pub updated_at: String,
}

#[derive(Clone, Debug)]
pub struct MemoryRepo {
    db: DbHandle,
}

impl MemoryRepo {
    pub fn new(db: DbHandle) -> Self {
        Self { db }
    }

    pub async fn insert_memory(
        &self,
        input: NewPersonaMemory,
    ) -> Result<PersonaMemoryDto, AmbraError> {
        self.db
            .write(move |conn| insert_memory_tx(conn, &input))
            .await
    }

    pub async fn reinforce_memory(
        &self,
        id: String,
        weight_delta: f64,
        salience_delta: f64,
        new_source_refs: Vec<String>,
    ) -> Result<PersonaMemoryDto, AmbraError> {
        self.db
            .write(move |conn| {
                reinforce_memory_tx(conn, &id, weight_delta, salience_delta, &new_source_refs)
            })
            .await
    }

    pub async fn supersede_memory(
        &self,
        prev_id: String,
        replacement: NewPersonaMemory,
        reason: String,
    ) -> Result<PersonaMemoryDto, AmbraError> {
        self.db
            .write(move |conn| supersede_memory_tx(conn, &prev_id, &replacement, &reason))
            .await
    }

    pub async fn get_memory(&self, id: String) -> Result<Option<PersonaMemoryDto>, AmbraError> {
        self.db.read(move |conn| get_memory_read(conn, &id)).await
    }

    pub async fn list_memories(
        &self,
        dimension: Option<PersonaDimension>,
        status: Option<MemoryStatus>,
        role: Option<MemoryRole>,
        query: Option<String>,
    ) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
        self.db
            .read(move |conn| list_memories_read(conn, dimension, status, role, query.as_deref()))
            .await
    }

    pub async fn get_evolution_chain(
        &self,
        id: String,
    ) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
        self.db
            .read(move |conn| get_evolution_chain_read(conn, &id))
            .await
    }

    pub async fn insert_candidate(
        &self,
        input: NewMemoryCandidate,
    ) -> Result<MemoryCandidateDto, AmbraError> {
        self.db
            .write(move |conn| insert_candidate_tx(conn, &input))
            .await
    }

    pub async fn list_candidates(
        &self,
        status: Option<CandidateStatus>,
    ) -> Result<Vec<MemoryCandidateDto>, AmbraError> {
        self.db
            .read(move |conn| list_candidates_read(conn, status))
            .await
    }

    pub async fn promote_candidate(
        &self,
        id: String,
        edits: Option<CandidateEdits>,
        fingerprint: String,
    ) -> Result<PersonaMemoryDto, AmbraError> {
        self.db
            .write(move |conn| promote_candidate_tx(conn, &id, edits.as_ref(), &fingerprint))
            .await
    }

    pub async fn reject_candidate(
        &self,
        id: String,
        normalized_content_hash: String,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| reject_candidate_tx(conn, &id, &normalized_content_hash))
            .await
    }

    pub async fn is_tombstoned(
        &self,
        fingerprint: Option<String>,
        suppression_hash: Option<String>,
        normalized_content_hash: String,
    ) -> Result<bool, AmbraError> {
        self.db
            .read(move |conn| {
                is_tombstoned_read(
                    conn,
                    fingerprint.as_deref(),
                    suppression_hash.as_deref(),
                    &normalized_content_hash,
                )
            })
            .await
    }

    pub async fn insert_tombstone(
        &self,
        target_id: Option<String>,
        fingerprint: Option<String>,
        suppression_hash: Option<String>,
        normalized_content_hash: String,
        reason: String,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| {
                insert_tombstone_tx(
                    conn,
                    target_id.as_deref(),
                    fingerprint.as_deref(),
                    suppression_hash.as_deref(),
                    &normalized_content_hash,
                    &reason,
                )
            })
            .await
    }

    pub async fn forget_memory(
        &self,
        id: String,
        normalized_content_hash: String,
        suppression_hash: Option<String>,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| {
                forget_memory_tx(
                    conn,
                    &id,
                    &normalized_content_hash,
                    suppression_hash.as_deref(),
                )
            })
            .await
    }

    pub async fn recall_hybrid(
        &self,
        query: String,
        query_embedding: Option<Vec<f32>>,
        include_historical: bool,
        limit: usize,
    ) -> Result<Vec<RecalledMemory>, AmbraError> {
        self.db
            .read(move |conn| {
                recall_hybrid_read(
                    conn,
                    &query,
                    query_embedding.as_deref(),
                    include_historical,
                    limit,
                )
            })
            .await
    }

    pub async fn increment_recall_stats(&self, ids: Vec<String>) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| increment_recall_stats_tx(conn, &ids))
            .await
    }

    pub async fn fetch_pending_memories(
        &self,
        limit: usize,
    ) -> Result<Vec<PendingMemoryRecord>, AmbraError> {
        self.db
            .read(move |conn| fetch_pending_memories_read(conn, limit))
            .await
    }

    pub async fn mark_memories_embedded(
        &self,
        items: Vec<(i64, Vec<f32>)>,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| mark_memories_embedded_tx(conn, &items))
            .await
    }

    pub async fn get_core_blocks(&self) -> Result<Vec<CoreMemoryBlockDto>, AmbraError> {
        self.db.read(get_core_blocks_read).await
    }

    pub async fn upsert_core_block(
        &self,
        slot: String,
        content: String,
        max_chars: Option<usize>,
    ) -> Result<CoreMemoryBlockDto, AmbraError> {
        self.db
            .write(move |conn| upsert_core_block_tx(conn, &slot, &content, max_chars))
            .await
    }

    pub async fn upsert_scene(&self, scene: MemorySceneRecord) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| {
                conn.execute(
                    "INSERT INTO memory_scenes (id, title, summary, dimension, member_count, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        summary = excluded.summary,
                        dimension = excluded.dimension,
                        member_count = excluded.member_count,
                        updated_at = excluded.updated_at",
                    params![
                        scene.id,
                        scene.title,
                        scene.summary,
                        dimension_to_str(scene.dimension),
                        scene.member_count as i64,
                        scene.updated_at
                    ],
                )
                .map_err(|e| AmbraError::Database(format!("Failed to upsert memory_scene: {e}")))?;
                Ok(())
            })
            .await
    }

    pub async fn list_scenes(
        &self,
        dimension: Option<PersonaDimension>,
    ) -> Result<Vec<MemorySceneRecord>, AmbraError> {
        self.db
            .read(move |conn| {
                let mut sql = String::from(
                    "SELECT id, title, summary, dimension, member_count, updated_at
                     FROM memory_scenes",
                );
                let mut params_vec: Vec<String> = Vec::new();
                if let Some(dim) = dimension {
                    sql.push_str(" WHERE dimension = ?1");
                    params_vec.push(dimension_to_str(dim).to_string());
                }
                sql.push_str(" ORDER BY updated_at DESC, id ASC");

                let mut stmt = conn.prepare(&sql).map_err(|e| {
                    AmbraError::Database(format!("Failed preparing list_scenes: {e}"))
                })?;
                let rows = if let Some(dim_str) = params_vec.first() {
                    stmt.query_map(params![dim_str], map_scene_row)
                } else {
                    stmt.query_map([], map_scene_row)
                }
                .map_err(|e| AmbraError::Database(format!("Failed querying list_scenes: {e}")))?;

                let mut out = Vec::new();
                for r in rows {
                    out.push(r.map_err(|e| {
                        AmbraError::Database(format!("Failed reading memory_scene row: {e}"))
                    })?);
                }
                Ok(out)
            })
            .await
    }
}

fn map_scene_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemorySceneRecord> {
    let dim_s: String = r.get(3)?;
    let dim = str_to_dimension(&dim_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let count: i64 = r.get(4)?;
    Ok(MemorySceneRecord {
        id: r.get(0)?,
        title: r.get(1)?,
        summary: r.get(2)?,
        dimension: dim,
        member_count: count.max(0) as usize,
        updated_at: r.get(5)?,
    })
}

pub fn insert_memory_tx(
    conn: &mut Connection,
    input: &NewPersonaMemory,
) -> Result<PersonaMemoryDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let id = input.id.clone().unwrap_or_else(|| new_prefixed_id("pmem"));
    let valid_at = input.valid_at.clone().unwrap_or_else(|| now.clone());
    let source_refs_json = serde_json::to_string(&input.source_refs)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize source_refs: {e}")))?;
    let tags_json = serde_json::to_string(&input.tags)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize tags: {e}")))?;

    conn.execute(
        "INSERT INTO persona_memories (
            id, dimension, memory_role, title, content, horizon, status,
            confidence, weight, salience, recall_count, last_recalled_at,
            valid_at, invalid_at, created_at, expired_at,
            evolution_prev_id, evolution_reason, scene_id,
            source_refs_json, tags_json, fingerprint, embedding_status, updated_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, 'active',
            ?7, ?8, ?9, 0, NULL,
            ?10, NULL, ?11, NULL,
            ?12, ?13, ?14,
            ?15, ?16, ?17, 'pending', ?11
         )",
        params![
            id,
            dimension_to_str(input.dimension),
            role_to_str(input.memory_role),
            input.title,
            input.content,
            horizon_to_str(input.horizon),
            input.confidence.clamp(0.0, 1.0),
            input.weight.clamp(0.0, 1.0),
            input.salience.clamp(0.0, 1.0),
            valid_at,
            now,
            input.evolution_prev_id,
            input.evolution_reason,
            input.scene_id,
            source_refs_json,
            tags_json,
            input.fingerprint
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert persona_memory: {e}")))?;

    get_memory_read(conn, &id)?.ok_or_else(|| {
        AmbraError::Database(format!("Inserted memory '{id}' could not be read back"))
    })
}

pub fn reinforce_memory_tx(
    conn: &mut Connection,
    id: &str,
    weight_delta: f64,
    salience_delta: f64,
    new_source_refs: &[String],
) -> Result<PersonaMemoryDto, AmbraError> {
    let existing = get_memory_read(conn, id)?
        .ok_or_else(|| AmbraError::Validation(format!("Memory '{id}' not found")))?;

    let mut merged_refs = existing.source_refs;
    for r in new_source_refs {
        if !merged_refs.contains(r) {
            merged_refs.push(r.clone());
        }
    }
    let refs_json = serde_json::to_string(&merged_refs)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize source_refs: {e}")))?;
    let next_weight = (existing.weight + weight_delta).clamp(0.0, 1.0);
    let next_salience = (existing.salience + salience_delta).clamp(0.0, 1.0);
    let now = Utc::now().to_rfc3339();

    conn.execute(
        "UPDATE persona_memories
         SET weight = ?1, salience = ?2, source_refs_json = ?3, updated_at = ?4
         WHERE id = ?5",
        params![next_weight, next_salience, refs_json, now, id],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to reinforce memory '{id}': {e}")))?;

    get_memory_read(conn, id)?.ok_or_else(|| {
        AmbraError::Database(format!("Reinforced memory '{id}' could not be read back"))
    })
}

pub fn supersede_memory_tx(
    conn: &mut Connection,
    prev_id: &str,
    replacement: &NewPersonaMemory,
    reason: &str,
) -> Result<PersonaMemoryDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let updated = conn
        .execute(
            "UPDATE persona_memories
             SET status = 'superseded',
                 invalid_at = COALESCE(invalid_at, ?1),
                 expired_at = COALESCE(expired_at, ?1),
                 updated_at = ?1
             WHERE id = ?2 AND status != 'forgotten'",
            params![now, prev_id],
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to supersede memory '{prev_id}': {e}"))
        })?;

    if updated == 0 {
        return Err(AmbraError::Validation(format!(
            "Cannot supersede missing or forgotten memory '{prev_id}'"
        )));
    }

    let mut next = replacement.clone();
    next.evolution_prev_id = Some(prev_id.to_string());
    next.evolution_reason = Some(reason.to_string());
    insert_memory_tx(conn, &next)
}

fn map_memory_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PersonaMemoryDto> {
    let dim_s: String = r.get(1)?;
    let role_s: String = r.get(2)?;
    let horizon_s: String = r.get(5)?;
    let status_s: String = r.get(6)?;
    let recall_count: i64 = r.get(10)?;
    let source_refs_raw: String = r.get(19)?;
    let tags_raw: String = r.get(20)?;

    let dimension = str_to_dimension(&dim_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let memory_role = str_to_role(&role_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let horizon = str_to_horizon(&horizon_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let status = str_to_memory_status(&status_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(PersonaMemoryDto {
        id: r.get(0)?,
        dimension,
        memory_role,
        title: r.get(3)?,
        content: r.get(4)?,
        horizon,
        status,
        confidence: r.get(7)?,
        weight: r.get(8)?,
        salience: r.get(9)?,
        recall_count: recall_count.max(0) as u32,
        last_recalled_at: r.get(11)?,
        valid_at: r.get(12)?,
        invalid_at: r.get(13)?,
        created_at: r.get(14)?,
        expired_at: r.get(15)?,
        evolution_prev_id: r.get(16)?,
        evolution_reason: r.get(17)?,
        scene_id: r.get(18)?,
        source_refs: parse_json_vec(&source_refs_raw),
        tags: parse_json_vec(&tags_raw),
        updated_at: r.get(21)?,
    })
}

const MEMORY_SELECT_COLS: &str = "
    id, dimension, memory_role, title, content, horizon, status,
    confidence, weight, salience, recall_count, last_recalled_at,
    valid_at, invalid_at, created_at, expired_at,
    evolution_prev_id, evolution_reason, scene_id,
    source_refs_json, tags_json, updated_at
";

pub fn get_memory_read(
    conn: &Connection,
    id: &str,
) -> Result<Option<PersonaMemoryDto>, AmbraError> {
    let sql = format!("SELECT {MEMORY_SELECT_COLS} FROM persona_memories WHERE id = ?1");
    conn.query_row(&sql, params![id], map_memory_row)
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to read persona_memory '{id}': {e}")))
}

pub fn list_memories_read(
    conn: &Connection,
    dimension: Option<PersonaDimension>,
    status: Option<MemoryStatus>,
    role: Option<MemoryRole>,
    query: Option<&str>,
) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
    let fts_expr = query.and_then(build_fts5_match_query);

    let mut sql = if fts_expr.is_some() {
        "SELECT m.id, m.dimension, m.memory_role, m.title, m.content, m.horizon, m.status,
                m.confidence, m.weight, m.salience, m.recall_count, m.last_recalled_at,
                m.valid_at, m.invalid_at, m.created_at, m.expired_at,
                m.evolution_prev_id, m.evolution_reason, m.scene_id,
                m.source_refs_json, m.tags_json, m.updated_at
         FROM fts_persona_memories f
         JOIN persona_memories m ON m.rowid_key = f.rowid
         WHERE fts_persona_memories MATCH ?1"
            .to_string()
    } else {
        format!("SELECT {MEMORY_SELECT_COLS} FROM persona_memories m WHERE 1=1")
    };

    let mut bind_values: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(expr) = fts_expr {
        bind_values.push(rusqlite::types::Value::Text(expr));
    }

    if let Some(dim) = dimension {
        bind_values.push(rusqlite::types::Value::Text(
            dimension_to_str(dim).to_string(),
        ));
        sql.push_str(&format!(" AND m.dimension = ?{}", bind_values.len()));
    }
    if let Some(st) = status {
        bind_values.push(rusqlite::types::Value::Text(
            memory_status_to_str(st).to_string(),
        ));
        sql.push_str(&format!(" AND m.status = ?{}", bind_values.len()));
    } else {
        sql.push_str(" AND m.status != 'forgotten'");
    }
    if let Some(rl) = role {
        bind_values.push(rusqlite::types::Value::Text(role_to_str(rl).to_string()));
        sql.push_str(&format!(" AND m.memory_role = ?{}", bind_values.len()));
    }

    sql.push_str(" ORDER BY m.updated_at DESC, m.rowid_key DESC");

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AmbraError::Database(format!("Failed to prepare list_memories: {e}")))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(bind_values), map_memory_row)
        .map_err(|e| AmbraError::Database(format!("Failed to query list_memories: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading memory row: {e}")))?);
    }
    Ok(out)
}

pub fn get_evolution_chain_read(
    conn: &Connection,
    id: &str,
) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
    let Some(start) = get_memory_read(conn, id)? else {
        return Ok(Vec::new());
    };

    let mut seen: HashSet<String> = HashSet::new();
    let mut ancestors = Vec::new();
    let mut cursor = start.clone();
    seen.insert(cursor.id.clone());

    while let Some(prev_id) = cursor.evolution_prev_id.clone() {
        if !seen.insert(prev_id.clone()) {
            break;
        }
        if let Some(prev) = get_memory_read(conn, &prev_id)? {
            ancestors.push(prev.clone());
            cursor = prev;
        } else {
            break;
        }
    }

    ancestors.reverse();
    ancestors.push(start.clone());

    // Walk forward along descendants (`evolution_prev_id = current.id`).
    let mut forward_id = start.id;
    loop {
        let next_sql = format!(
            "SELECT {MEMORY_SELECT_COLS} FROM persona_memories WHERE evolution_prev_id = ?1 LIMIT 1"
        );
        let next_opt: Option<PersonaMemoryDto> = conn
            .query_row(&next_sql, params![forward_id], map_memory_row)
            .optional()
            .map_err(|e| AmbraError::Database(format!("Failed walking evolution chain: {e}")))?;
        match next_opt {
            Some(next) if seen.insert(next.id.clone()) => {
                forward_id = next.id.clone();
                ancestors.push(next);
            }
            _ => break,
        }
    }

    Ok(ancestors)
}

pub fn insert_candidate_tx(
    conn: &mut Connection,
    input: &NewMemoryCandidate,
) -> Result<MemoryCandidateDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let id = input.id.clone().unwrap_or_else(|| new_prefixed_id("cand"));
    let refs_json = serde_json::to_string(&input.source_refs)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize source_refs: {e}")))?;

    conn.execute(
        "INSERT INTO memory_candidates (
            id, dimension, memory_role, title, content, horizon,
            confidence, salience, source_refs_json, suppression_hash,
            status, promoted_memory_id, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'pending', NULL, ?11, ?11)",
        params![
            id,
            dimension_to_str(input.dimension),
            role_to_str(input.memory_role),
            input.title,
            input.content,
            horizon_to_str(input.horizon),
            input.confidence.clamp(0.0, 1.0),
            input.salience.clamp(0.0, 1.0),
            refs_json,
            input.suppression_hash,
            now
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert memory_candidate: {e}")))?;

    get_candidate_read(conn, &id)?.ok_or_else(|| {
        AmbraError::Database(format!("Inserted candidate '{id}' could not be read back"))
    })
}

fn map_candidate_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryCandidateDto> {
    let dim_s: String = r.get(1)?;
    let role_s: String = r.get(2)?;
    let horizon_s: String = r.get(5)?;
    let refs_raw: String = r.get(8)?;
    let status_s: String = r.get(9)?;

    let dimension = str_to_dimension(&dim_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let memory_role = str_to_role(&role_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let horizon = str_to_horizon(&horizon_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let status = str_to_candidate_status(&status_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(9, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(MemoryCandidateDto {
        id: r.get(0)?,
        dimension,
        memory_role,
        title: r.get(3)?,
        content: r.get(4)?,
        horizon,
        confidence: r.get(6)?,
        salience: r.get(7)?,
        source_refs: parse_json_vec(&refs_raw),
        status,
        promoted_memory_id: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

fn get_candidate_read(
    conn: &Connection,
    id: &str,
) -> Result<Option<MemoryCandidateDto>, AmbraError> {
    conn.query_row(
        "SELECT id, dimension, memory_role, title, content, horizon,
                confidence, salience, source_refs_json, status,
                promoted_memory_id, created_at, updated_at
         FROM memory_candidates WHERE id = ?1",
        params![id],
        map_candidate_row,
    )
    .optional()
    .map_err(|e| AmbraError::Database(format!("Failed to query candidate '{id}': {e}")))
}

pub fn list_candidates_read(
    conn: &Connection,
    status: Option<CandidateStatus>,
) -> Result<Vec<MemoryCandidateDto>, AmbraError> {
    let mut sql = "SELECT id, dimension, memory_role, title, content, horizon,
                          confidence, salience, source_refs_json, status,
                          promoted_memory_id, created_at, updated_at
                   FROM memory_candidates"
        .to_string();

    let mut bind: Vec<String> = Vec::new();
    if let Some(st) = status {
        sql.push_str(" WHERE status = ?1");
        bind.push(candidate_status_to_str(st).to_string());
    }
    sql.push_str(" ORDER BY created_at DESC");

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AmbraError::Database(format!("Failed to prepare list_candidates: {e}")))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(bind), map_candidate_row)
        .map_err(|e| AmbraError::Database(format!("Failed to query list_candidates: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading candidate: {e}")))?);
    }
    Ok(out)
}

pub fn promote_candidate_tx(
    conn: &mut Connection,
    id: &str,
    edits: Option<&CandidateEdits>,
    fingerprint: &str,
) -> Result<PersonaMemoryDto, AmbraError> {
    let cand = get_candidate_read(conn, id)?
        .ok_or_else(|| AmbraError::Validation(format!("Candidate '{id}' not found")))?;

    if cand.status != CandidateStatus::Pending {
        return Err(AmbraError::Validation(format!(
            "Candidate '{id}' is not pending"
        )));
    }

    let dimension = edits.and_then(|e| e.dimension).unwrap_or(cand.dimension);
    let memory_role = edits
        .and_then(|e| e.memory_role)
        .unwrap_or(cand.memory_role);
    let title = edits.and_then(|e| e.title.clone()).unwrap_or(cand.title);
    let content = edits
        .and_then(|e| e.content.clone())
        .unwrap_or(cand.content);
    let horizon = edits.and_then(|e| e.horizon).unwrap_or(cand.horizon);

    let mem = insert_memory_tx(
        conn,
        &NewPersonaMemory {
            id: None,
            dimension,
            memory_role,
            title,
            content,
            horizon,
            confidence: cand.confidence,
            weight: 0.75,
            salience: cand.salience,
            valid_at: None,
            evolution_prev_id: None,
            evolution_reason: None,
            scene_id: None,
            source_refs: cand.source_refs,
            tags: Vec::new(),
            fingerprint: fingerprint.to_string(),
        },
    )?;

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE memory_candidates
         SET status = 'promoted', promoted_memory_id = ?1, updated_at = ?2
         WHERE id = ?3",
        params![mem.id, now, id],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to mark candidate promoted: {e}")))?;

    Ok(mem)
}

pub fn reject_candidate_tx(
    conn: &mut Connection,
    id: &str,
    normalized_content_hash: &str,
) -> Result<(), AmbraError> {
    let suppression_hash: Option<String> = conn
        .query_row(
            "SELECT suppression_hash FROM memory_candidates WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to fetch candidate '{id}': {e}")))?;

    let Some(supp) = suppression_hash else {
        return Err(AmbraError::Validation(format!(
            "Candidate '{id}' not found"
        )));
    };

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE memory_candidates SET status = 'rejected', updated_at = ?1 WHERE id = ?2",
        params![now, id],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to reject candidate '{id}': {e}")))?;

    insert_tombstone_tx(
        conn,
        Some(id),
        None,
        Some(&supp),
        normalized_content_hash,
        "rejected",
    )
}

pub fn is_tombstoned_read(
    conn: &Connection,
    fingerprint: Option<&str>,
    suppression_hash: Option<&str>,
    normalized_content_hash: &str,
) -> Result<bool, AmbraError> {
    let exists: i64 = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM memory_tombstones
                WHERE normalized_content_hash = ?1
                   OR (?2 IS NOT NULL AND fingerprint = ?2)
                   OR (?3 IS NOT NULL AND suppression_hash = ?3)
             )",
            params![normalized_content_hash, fingerprint, suppression_hash],
            |r| r.get(0),
        )
        .map_err(|e| AmbraError::Database(format!("Failed to check memory_tombstones: {e}")))?;
    Ok(exists != 0)
}

pub fn insert_tombstone_tx(
    conn: &mut Connection,
    target_id: Option<&str>,
    fingerprint: Option<&str>,
    suppression_hash: Option<&str>,
    normalized_content_hash: &str,
    reason: &str,
) -> Result<(), AmbraError> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO memory_tombstones (
            target_id, fingerprint, suppression_hash, normalized_content_hash, reason, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            target_id,
            fingerprint,
            suppression_hash,
            normalized_content_hash,
            reason,
            now
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert memory_tombstone: {e}")))?;
    Ok(())
}

pub fn forget_memory_tx(
    conn: &mut Connection,
    id: &str,
    normalized_content_hash: &str,
    suppression_hash: Option<&str>,
) -> Result<(), AmbraError> {
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT rowid_key, fingerprint FROM persona_memories WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to fetch memory '{id}': {e}")))?;

    let Some((rowid_key, fingerprint)) = row else {
        return Err(AmbraError::Validation(format!("Memory '{id}' not found")));
    };

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE persona_memories
         SET status = 'forgotten',
             invalid_at = COALESCE(invalid_at, ?1),
             expired_at = COALESCE(expired_at, ?1),
             updated_at = ?1
         WHERE id = ?2",
        params![now, id],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to forget memory '{id}': {e}")))?;

    if vector_table_exists(conn, VEC_PERSONA_MEMORIES)? {
        conn.execute(
            "DELETE FROM vec_persona_memories WHERE memory_rowid = ?1",
            params![rowid_key],
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to delete vec_persona_memories row: {e}"))
        })?;
    }

    insert_tombstone_tx(
        conn,
        Some(id),
        Some(&fingerprint),
        suppression_hash,
        normalized_content_hash,
        "forgotten",
    )
}

pub fn recall_hybrid_read(
    conn: &Connection,
    query: &str,
    query_embedding: Option<&[f32]>,
    include_historical: bool,
    limit: usize,
) -> Result<Vec<RecalledMemory>, AmbraError> {
    if limit == 0 {
        return Ok(Vec::new());
    }

    let fts_ids = query_fts_memory_rowids(conn, query, 20)?;
    let vec_ids: Vec<i64> = match query_embedding {
        Some(emb) => query_vec_persona_memories(conn, emb, 20)?
            .into_iter()
            .map(|(rowid, _dist)| rowid)
            .collect(),
        None => Vec::new(),
    };

    if fts_ids.is_empty() && vec_ids.is_empty() {
        return Ok(Vec::new());
    }

    let fused = fuse_rrf(&vec_ids, &fts_ids, DEFAULT_RRF_K);
    let now = Utc::now();
    let mut results = Vec::new();
    let sql = format!("SELECT {MEMORY_SELECT_COLS} FROM persona_memories WHERE rowid_key = ?1");

    for hit in fused {
        let Some(mem) = conn
            .query_row(&sql, params![hit.id], map_memory_row)
            .optional()
            .map_err(|e| AmbraError::Database(format!("Failed to load recalled memory: {e}")))?
        else {
            continue;
        };

        if mem.status == MemoryStatus::Forgotten || mem.status == MemoryStatus::Expired {
            continue;
        }
        if !include_historical
            && (mem.status != MemoryStatus::Active
                || mem.invalid_at.is_some()
                || mem.expired_at.is_some())
        {
            continue;
        }

        let final_score = compute_actr_score(&mem, hit.score, now);
        results.push(RecalledMemory {
            memory: mem,
            score: final_score,
            rrf_score: hit.score,
        });
    }

    results.sort_by(|a, b| b.score.total_cmp(&a.score));
    results.truncate(limit);
    Ok(results)
}

fn compute_actr_score(mem: &PersonaMemoryDto, rrf_score: f64, now: DateTime<Utc>) -> f64 {
    let ref_ts = mem
        .last_recalled_at
        .as_deref()
        .unwrap_or(mem.created_at.as_str());
    let delta_days = DateTime::parse_from_rfc3339(ref_ts)
        .map(|dt| {
            let secs = (now - dt.with_timezone(&Utc)).num_seconds().max(0);
            secs as f64 / 86_400.0
        })
        .unwrap_or(0.0);

    let recall_term = ((1.0 + f64::from(mem.recall_count)).ln()) / (1.0 + 0.05 * delta_days);
    let actr_multiplier = 0.50 + 0.25 * mem.weight + 0.15 * mem.salience + 0.10 * recall_term;
    let boundary_boost = if mem.memory_role == MemoryRole::Boundary {
        0.025
    } else {
        0.0
    };

    rrf_score * actr_multiplier + boundary_boost
}

fn query_fts_memory_rowids(
    conn: &Connection,
    raw_query: &str,
    limit: usize,
) -> Result<Vec<i64>, AmbraError> {
    let Some(strict) = build_fts5_match_query(raw_query) else {
        return Ok(Vec::new());
    };
    let mut ids = run_fts_memory_rowids(conn, &strict, limit)?;
    if ids.is_empty() {
        if let Some(or_expr) = build_fts5_or_query(raw_query) {
            if or_expr != strict {
                ids = run_fts_memory_rowids(conn, &or_expr, limit)?;
            }
        }
    }
    Ok(ids)
}

fn run_fts_memory_rowids(
    conn: &Connection,
    fts_expr: &str,
    limit: usize,
) -> Result<Vec<i64>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT rowid
             FROM fts_persona_memories
             WHERE fts_persona_memories MATCH ?1
             ORDER BY bm25(fts_persona_memories)
             LIMIT ?2",
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to prepare fts_persona_memories query: {e}"))
        })?;
    let rows = stmt
        .query_map(params![fts_expr, limit as i64], |r| r.get::<_, i64>(0))
        .map_err(|e| AmbraError::Database(format!("Failed to query fts_persona_memories: {e}")))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading memory rowid: {e}")))?);
    }
    Ok(out)
}

pub fn increment_recall_stats_tx(conn: &mut Connection, ids: &[String]) -> Result<(), AmbraError> {
    if ids.is_empty() {
        return Ok(());
    }
    let now = Utc::now().to_rfc3339();
    let mut stmt = conn
        .prepare(
            "UPDATE persona_memories
             SET recall_count = recall_count + 1, last_recalled_at = ?1, updated_at = ?1
             WHERE id = ?2",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare recall update: {e}")))?;
    for id in ids {
        stmt.execute(params![now, id])
            .map_err(|e| AmbraError::Database(format!("Failed to update recall stats: {e}")))?;
    }
    Ok(())
}

pub fn fetch_pending_memories_read(
    conn: &Connection,
    limit: usize,
) -> Result<Vec<PendingMemoryRecord>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT rowid_key, id, title, content
             FROM persona_memories
             WHERE embedding_status = 'pending' AND status != 'forgotten'
             ORDER BY rowid_key ASC
             LIMIT ?1",
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to prepare pending memories query: {e}"))
        })?;
    let rows = stmt
        .query_map(params![limit as i64], |r| {
            Ok(PendingMemoryRecord {
                rowid_key: r.get(0)?,
                id: r.get(1)?,
                title: r.get(2)?,
                content: r.get(3)?,
            })
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query pending memories: {e}")))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(
            r.map_err(|e| AmbraError::Database(format!("Failed reading pending memory: {e}")))?,
        );
    }
    Ok(out)
}

pub fn mark_memories_embedded_tx(
    conn: &mut Connection,
    items: &[(i64, Vec<f32>)],
) -> Result<(), AmbraError> {
    if items.is_empty() {
        return Ok(());
    }
    if !vector_table_exists(conn, VEC_PERSONA_MEMORIES)? {
        return Err(AmbraError::Database(
            "vec_persona_memories table has not been initialized".to_string(),
        ));
    }
    for (rowid_key, embedding) in items {
        upsert_vec_persona_memory(conn, *rowid_key, embedding)?;
        conn.execute(
            "UPDATE persona_memories SET embedding_status = 'ready' WHERE rowid_key = ?1",
            params![rowid_key],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to mark memory embedded: {e}")))?;
    }
    Ok(())
}

pub fn get_core_blocks_read(conn: &Connection) -> Result<Vec<CoreMemoryBlockDto>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT slot, content, max_chars, updated_at
             FROM core_memory_blocks
             ORDER BY CASE slot
                WHEN 'active_boundaries' THEN 0
                WHEN 'persona_identity' THEN 1
                WHEN 'user_profile' THEN 2
                WHEN 'mental_model_digest' THEN 3
                ELSE 4
             END, slot ASC",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare core_memory_blocks: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            let max_chars: i64 = r.get(2)?;
            Ok(CoreMemoryBlockDto {
                slot: r.get(0)?,
                content: r.get(1)?,
                max_chars: max_chars.max(0) as usize,
                updated_at: r.get(3)?,
            })
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query core_memory_blocks: {e}")))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading core block: {e}")))?);
    }
    Ok(out)
}

pub fn upsert_core_block_tx(
    conn: &mut Connection,
    slot: &str,
    content: &str,
    max_chars: Option<usize>,
) -> Result<CoreMemoryBlockDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let existing_cap: Option<i64> = conn
        .query_row(
            "SELECT max_chars FROM core_memory_blocks WHERE slot = ?1",
            params![slot],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| {
            AmbraError::Database(format!(
                "Failed to read existing max_chars for '{slot}': {e}"
            ))
        })?;
    let effective_cap = max_chars
        .unwrap_or_else(|| existing_cap.unwrap_or(1500).max(1) as usize)
        .max(1);
    let truncated: String = content.chars().take(effective_cap).collect();
    let cap = effective_cap as i64;
    conn.execute(
        "INSERT INTO core_memory_blocks (slot, content, max_chars, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(slot) DO UPDATE SET
            content = excluded.content,
            max_chars = COALESCE(?5, core_memory_blocks.max_chars),
            updated_at = excluded.updated_at",
        params![slot, truncated, cap, now, max_chars.map(|v| v as i64)],
    )
    .map_err(|e| {
        AmbraError::Database(format!("Failed to upsert core_memory_block '{slot}': {e}"))
    })?;

    conn.query_row(
        "SELECT slot, content, max_chars, updated_at FROM core_memory_blocks WHERE slot = ?1",
        params![slot],
        |r| {
            let max_c: i64 = r.get(2)?;
            Ok(CoreMemoryBlockDto {
                slot: r.get(0)?,
                content: r.get(1)?,
                max_chars: max_c.max(0) as usize,
                updated_at: r.get(3)?,
            })
        },
    )
    .map_err(|e| AmbraError::Database(format!("Failed to read core_memory_block '{slot}': {e}")))
}
