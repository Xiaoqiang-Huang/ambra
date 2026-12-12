use std::collections::{HashMap, HashSet};

use ambra_core::dto::{ScreenActivityBlockDto, ScreenAnalysisMode};
use ambra_core::{new_prefixed_id, AmbraError};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::fts::{build_fts5_match_query, build_fts5_or_query};
use crate::repos::{parse_json_vec, screen_analysis_mode_to_str, str_to_screen_analysis_mode};
use crate::vec::{
    query_vec_screen_activities, upsert_vec_screen_activity, vector_table_exists,
    VEC_SCREEN_ACTIVITIES,
};
use crate::DbHandle;

#[derive(Debug, Clone)]
pub struct NewScreenActivityBlock {
    pub id: Option<String>,
    pub date: String,
    pub start_at: String,
    pub end_at: String,
    pub duration_sec: u32,
    pub category: String,
    pub topic: String,
    pub summary: String,
    pub matched_doc_path: Option<String>,
    pub focus_score: u8,
    pub stuck_signal: bool,
    pub stuck_hint: Option<String>,
    pub apps: Vec<String>,
    pub keywords: Vec<String>,
    pub analysis_mode: ScreenAnalysisMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecentFocusStats {
    pub avg_focus_score: u8,
    pub any_stuck_signal: bool,
    pub total_duration_sec: u32,
    pub block_count: usize,
    pub latest_category: Option<String>,
    pub latest_topic: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingScreenBlock {
    pub rowid_key: i64,
    pub id: String,
    pub topic: String,
    pub summary: String,
}

#[derive(Clone, Debug)]
pub struct ScreenRepo {
    db: DbHandle,
}

impl ScreenRepo {
    pub fn new(db: DbHandle) -> Self {
        Self { db }
    }

    pub async fn insert_block(
        &self,
        input: NewScreenActivityBlock,
    ) -> Result<ScreenActivityBlockDto, AmbraError> {
        self.db
            .write(move |conn| insert_block_tx(conn, &input))
            .await
    }

    pub async fn merge_or_insert_block(
        &self,
        input: NewScreenActivityBlock,
        merge_window_sec: i64,
    ) -> Result<ScreenActivityBlockDto, AmbraError> {
        self.db
            .write(move |conn| merge_or_insert_block_tx(conn, &input, merge_window_sec))
            .await
    }

    pub async fn list_by_date(
        &self,
        date: String,
    ) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
        self.db
            .read(move |conn| list_by_date_read(conn, &date))
            .await
    }

    pub async fn delete_block(&self, id: String) -> Result<bool, AmbraError> {
        self.db.write(move |conn| delete_block_tx(conn, &id)).await
    }

    pub async fn purge_date(&self, date: String) -> Result<usize, AmbraError> {
        self.db.write(move |conn| purge_date_tx(conn, &date)).await
    }

    pub async fn recent_focus_stats(
        &self,
        since_utc: String,
    ) -> Result<RecentFocusStats, AmbraError> {
        self.db
            .read(move |conn| recent_focus_stats_read(conn, &since_utc))
            .await
    }

    pub async fn search_blocks_fts(
        &self,
        query: String,
        limit: usize,
    ) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
        self.db
            .read(move |conn| search_blocks_fts_read(conn, &query, limit))
            .await
    }

    pub async fn search_blocks_hybrid(
        &self,
        query: String,
        query_vec: Option<Vec<f32>>,
        limit: usize,
    ) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
        self.db
            .read(move |conn| search_blocks_hybrid_read(conn, &query, query_vec.as_deref(), limit))
            .await
    }

    pub async fn fetch_pending_blocks(
        &self,
        limit: usize,
    ) -> Result<Vec<PendingScreenBlock>, AmbraError> {
        self.db
            .read(move |conn| fetch_pending_blocks_read(conn, limit))
            .await
    }

    pub async fn mark_blocks_embedded(
        &self,
        items: Vec<(i64, Vec<f32>)>,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| mark_blocks_embedded_tx(conn, &items))
            .await
    }
}

pub fn insert_block_tx(
    conn: &mut Connection,
    input: &NewScreenActivityBlock,
) -> Result<ScreenActivityBlockDto, AmbraError> {
    let now = Utc::now().to_rfc3339();
    let id = input.id.clone().unwrap_or_else(|| new_prefixed_id("scr"));
    let apps_json = serde_json::to_string(&input.apps)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize apps: {e}")))?;
    let keywords_json = serde_json::to_string(&input.keywords)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize keywords: {e}")))?;

    conn.execute(
        "INSERT INTO screen_activity_blocks (
            id, date, start_at, end_at, duration_sec, category, topic, summary,
            matched_doc_path, focus_score, stuck_signal, stuck_hint,
            apps_json, keywords_json, analysis_mode, merged_batches,
            embedding_status, created_at, updated_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, ?12,
            ?13, ?14, ?15, 1,
            'pending', ?16, ?16
         )",
        params![
            id,
            input.date,
            input.start_at,
            input.end_at,
            i64::from(input.duration_sec),
            input.category,
            input.topic,
            input.summary,
            input.matched_doc_path,
            i64::from(input.focus_score.min(100)),
            i64::from(input.stuck_signal),
            input.stuck_hint,
            apps_json,
            keywords_json,
            screen_analysis_mode_to_str(input.analysis_mode),
            now
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert screen_activity_block: {e}")))?;

    get_block_read(conn, &id)?.ok_or_else(|| {
        AmbraError::Database(format!(
            "Inserted screen block '{id}' could not be read back"
        ))
    })
}

pub fn merge_or_insert_block_tx(
    conn: &mut Connection,
    input: &NewScreenActivityBlock,
    merge_window_sec: i64,
) -> Result<ScreenActivityBlockDto, AmbraError> {
    let latest: Option<(i64, ScreenActivityBlockDto)> = conn
        .query_row(
            "SELECT rowid_key, id, date, start_at, end_at, duration_sec, category, topic, summary,
                    matched_doc_path, focus_score, stuck_signal, stuck_hint,
                    apps_json, keywords_json, analysis_mode, merged_batches
             FROM screen_activity_blocks
             WHERE date = ?1
             ORDER BY end_at DESC, rowid_key DESC
             LIMIT 1",
            params![input.date],
            |r| {
                let rowid_key: i64 = r.get(0)?;
                let dto = map_block_row_offset(r, 1)?;
                Ok((rowid_key, dto))
            },
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to check latest screen block: {e}")))?;

    if let Some((prev_rowid, prev)) = latest {
        let within_window = gap_seconds(&prev.end_at, &input.start_at)
            .map(|gap| gap <= merge_window_sec)
            .unwrap_or(false);

        if within_window
            && prev.category.eq_ignore_ascii_case(&input.category)
            && has_topic_overlap(&prev, input)
        {
            let total_dur = prev.duration_sec.saturating_add(input.duration_sec).max(1);
            let weighted_focus = ((u64::from(prev.focus_score) * u64::from(prev.duration_sec)
                + u64::from(input.focus_score.min(100)) * u64::from(input.duration_sec))
                / u64::from(total_dur)) as u8;

            let mut merged_apps = prev.apps.clone();
            for app in &input.apps {
                if !merged_apps.contains(app) {
                    merged_apps.push(app.clone());
                }
            }
            let mut merged_keywords = prev.keywords.clone();
            for kw in &input.keywords {
                if !merged_keywords.contains(kw) {
                    merged_keywords.push(kw.clone());
                }
            }

            let merged_summary = if prev.summary == input.summary {
                prev.summary.clone()
            } else if prev.summary.is_empty() {
                input.summary.clone()
            } else if input.summary.is_empty() {
                prev.summary.clone()
            } else {
                format!("{}; {}", prev.summary, input.summary)
            };

            let apps_json = serde_json::to_string(&merged_apps)
                .map_err(|e| AmbraError::Validation(format!("Failed to serialize apps: {e}")))?;
            let keywords_json = serde_json::to_string(&merged_keywords).map_err(|e| {
                AmbraError::Validation(format!("Failed to serialize keywords: {e}"))
            })?;
            let now = Utc::now().to_rfc3339();
            let stuck_signal = prev.stuck_signal || input.stuck_signal;
            let stuck_hint = input.stuck_hint.clone().or(prev.stuck_hint);
            let matched_doc_path = input.matched_doc_path.clone().or(prev.matched_doc_path);

            if vector_table_exists(conn, VEC_SCREEN_ACTIVITIES)? {
                conn.execute(
                    "DELETE FROM vec_screen_activities WHERE activity_rowid = ?1",
                    params![prev_rowid],
                )
                .map_err(|e| {
                    AmbraError::Database(format!("Failed to invalidate vec_screen_activities: {e}"))
                })?;
            }

            conn.execute(
                "UPDATE screen_activity_blocks SET
                    end_at = ?1,
                    duration_sec = ?2,
                    summary = ?3,
                    matched_doc_path = ?4,
                    focus_score = ?5,
                    stuck_signal = ?6,
                    stuck_hint = ?7,
                    apps_json = ?8,
                    keywords_json = ?9,
                    analysis_mode = ?10,
                    merged_batches = merged_batches + 1,
                    embedding_status = 'pending',
                    updated_at = ?11
                 WHERE id = ?12",
                params![
                    input.end_at,
                    i64::from(total_dur),
                    merged_summary,
                    matched_doc_path,
                    i64::from(weighted_focus),
                    i64::from(stuck_signal),
                    stuck_hint,
                    apps_json,
                    keywords_json,
                    screen_analysis_mode_to_str(input.analysis_mode),
                    now,
                    prev.id
                ],
            )
            .map_err(|e| {
                AmbraError::Database(format!("Failed to merge screen_activity_block: {e}"))
            })?;

            return get_block_read(conn, &prev.id)?.ok_or_else(|| {
                AmbraError::Database(format!("Merged block '{}' could not be read back", prev.id))
            });
        }
    }

    insert_block_tx(conn, input)
}

fn gap_seconds(prev_end: &str, next_start: &str) -> Option<i64> {
    let a = DateTime::parse_from_rfc3339(prev_end).ok()?;
    let b = DateTime::parse_from_rfc3339(next_start).ok()?;
    Some((b.with_timezone(&Utc) - a.with_timezone(&Utc)).num_seconds())
}

fn has_topic_overlap(prev: &ScreenActivityBlockDto, next: &NewScreenActivityBlock) -> bool {
    if prev.topic.eq_ignore_ascii_case(&next.topic) {
        return true;
    }
    let prev_kw: HashSet<String> = prev.keywords.iter().map(|s| s.to_lowercase()).collect();
    if next
        .keywords
        .iter()
        .any(|k| prev_kw.contains(&k.to_lowercase()))
    {
        return true;
    }
    let prev_tokens: HashSet<String> = prev
        .topic
        .split_whitespace()
        .map(|s| s.to_lowercase())
        .collect();
    next.topic
        .split_whitespace()
        .any(|t| prev_tokens.contains(&t.to_lowercase()))
}

fn map_block_row_offset(
    r: &rusqlite::Row<'_>,
    offset: usize,
) -> rusqlite::Result<ScreenActivityBlockDto> {
    let dur: i64 = r.get(offset + 4)?;
    let focus: i64 = r.get(offset + 9)?;
    let stuck: i64 = r.get(offset + 10)?;
    let apps_raw: String = r.get(offset + 12)?;
    let kw_raw: String = r.get(offset + 13)?;
    let mode_s: String = r.get(offset + 14)?;
    let merged: i64 = r.get(offset + 15)?;

    let analysis_mode = str_to_screen_analysis_mode(&mode_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            offset + 14,
            rusqlite::types::Type::Text,
            Box::new(e),
        )
    })?;

    Ok(ScreenActivityBlockDto {
        id: r.get(offset)?,
        date: r.get(offset + 1)?,
        start_at: r.get(offset + 2)?,
        end_at: r.get(offset + 3)?,
        duration_sec: dur.max(0) as u32,
        category: r.get(offset + 5)?,
        topic: r.get(offset + 6)?,
        summary: r.get(offset + 7)?,
        matched_doc_path: r.get(offset + 8)?,
        focus_score: focus.clamp(0, 100) as u8,
        stuck_signal: stuck != 0,
        stuck_hint: r.get(offset + 11)?,
        apps: parse_json_vec(&apps_raw),
        keywords: parse_json_vec(&kw_raw),
        analysis_mode,
        merged_batches: merged.max(1) as u32,
    })
}

fn get_block_read(
    conn: &Connection,
    id: &str,
) -> Result<Option<ScreenActivityBlockDto>, AmbraError> {
    conn.query_row(
        "SELECT id, date, start_at, end_at, duration_sec, category, topic, summary,
                matched_doc_path, focus_score, stuck_signal, stuck_hint,
                apps_json, keywords_json, analysis_mode, merged_batches
         FROM screen_activity_blocks WHERE id = ?1",
        params![id],
        |r| map_block_row_offset(r, 0),
    )
    .optional()
    .map_err(|e| AmbraError::Database(format!("Failed to query screen block '{id}': {e}")))
}

pub fn list_by_date_read(
    conn: &Connection,
    date: &str,
) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, date, start_at, end_at, duration_sec, category, topic, summary,
                    matched_doc_path, focus_score, stuck_signal, stuck_hint,
                    apps_json, keywords_json, analysis_mode, merged_batches
             FROM screen_activity_blocks
             WHERE date = ?1
             ORDER BY start_at ASC, rowid_key ASC",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare list_by_date: {e}")))?;

    let rows = stmt
        .query_map(params![date], |r| map_block_row_offset(r, 0))
        .map_err(|e| AmbraError::Database(format!("Failed to query list_by_date: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading screen block: {e}")))?);
    }
    Ok(out)
}

pub fn delete_block_tx(conn: &mut Connection, id: &str) -> Result<bool, AmbraError> {
    let rowid: Option<i64> = conn
        .query_row(
            "SELECT rowid_key FROM screen_activity_blocks WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to lookup screen block '{id}': {e}")))?;

    let Some(rowid_key) = rowid else {
        return Ok(false);
    };

    if vector_table_exists(conn, VEC_SCREEN_ACTIVITIES)? {
        conn.execute(
            "DELETE FROM vec_screen_activities WHERE activity_rowid = ?1",
            params![rowid_key],
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to delete vec_screen_activities row: {e}"))
        })?;
    }

    let deleted = conn
        .execute(
            "DELETE FROM screen_activity_blocks WHERE id = ?1",
            params![id],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to delete screen block '{id}': {e}")))?;

    Ok(deleted > 0)
}

pub fn purge_date_tx(conn: &mut Connection, date: &str) -> Result<usize, AmbraError> {
    if vector_table_exists(conn, VEC_SCREEN_ACTIVITIES)? {
        conn.execute(
            "DELETE FROM vec_screen_activities
             WHERE activity_rowid IN (
                SELECT rowid_key FROM screen_activity_blocks WHERE date = ?1
             )",
            params![date],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to purge vec_screen_activities: {e}")))?;
    }

    let deleted = conn
        .execute(
            "DELETE FROM screen_activity_blocks WHERE date = ?1",
            params![date],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to purge screen blocks: {e}")))?;

    Ok(deleted)
}

pub fn recent_focus_stats_read(
    conn: &Connection,
    since_utc: &str,
) -> Result<RecentFocusStats, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT duration_sec, focus_score, stuck_signal, category, topic
             FROM screen_activity_blocks
             WHERE end_at >= ?1
             ORDER BY end_at DESC, rowid_key DESC",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare recent_focus_stats: {e}")))?;

    let rows = stmt
        .query_map(params![since_utc], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query recent_focus_stats: {e}")))?;

    let mut weighted_sum: u64 = 0;
    let mut total_dur: u64 = 0;
    let mut any_stuck = false;
    let mut count = 0usize;
    let mut latest_category = None;
    let mut latest_topic = None;

    for row in rows {
        let (dur, focus, stuck, cat, topic) =
            row.map_err(|e| AmbraError::Database(format!("Failed reading focus stat row: {e}")))?;
        let d = dur.max(1) as u64;
        let f = focus.clamp(0, 100) as u64;
        if count == 0 {
            latest_category = Some(cat);
            latest_topic = Some(topic);
        }
        weighted_sum += d * f;
        total_dur += d;
        if stuck != 0 {
            any_stuck = true;
        }
        count += 1;
    }

    if count == 0 || total_dur == 0 {
        return Ok(RecentFocusStats::default());
    }

    Ok(RecentFocusStats {
        avg_focus_score: (weighted_sum / total_dur).min(100) as u8,
        any_stuck_signal: any_stuck,
        total_duration_sec: total_dur.min(u64::from(u32::MAX)) as u32,
        block_count: count,
        latest_category,
        latest_topic,
    })
}

pub fn search_blocks_fts_read(
    conn: &Connection,
    raw_query: &str,
    limit: usize,
) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let Some(strict) = build_fts5_match_query(raw_query) else {
        return Ok(Vec::new());
    };
    let mut hits = run_fts_screen_query(conn, &strict, limit)?;
    if hits.is_empty() {
        if let Some(or_expr) = build_fts5_or_query(raw_query) {
            if or_expr != strict {
                hits = run_fts_screen_query(conn, &or_expr, limit)?;
            }
        }
    }
    Ok(hits)
}

fn run_fts_screen_query(
    conn: &Connection,
    fts_expr: &str,
    limit: usize,
) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT b.id, b.date, b.start_at, b.end_at, b.duration_sec, b.category,
                    b.topic, b.summary, b.matched_doc_path, b.focus_score, b.stuck_signal,
                    b.stuck_hint, b.apps_json, b.keywords_json, b.analysis_mode, b.merged_batches
             FROM fts_screen_activities f
             JOIN screen_activity_blocks b ON b.rowid_key = f.rowid
             WHERE fts_screen_activities MATCH ?1
             ORDER BY bm25(fts_screen_activities)
             LIMIT ?2",
        )
        .map_err(|e| {
            AmbraError::Database(format!(
                "Failed to prepare fts_screen_activities query: {e}"
            ))
        })?;
    let rows = stmt
        .query_map(params![fts_expr, limit as i64], |r| {
            map_block_row_offset(r, 0)
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query fts_screen_activities: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(
            r.map_err(|e| AmbraError::Database(format!("Failed reading FTS screen block: {e}")))?,
        );
    }
    Ok(out)
}

pub fn fetch_pending_blocks_read(
    conn: &Connection,
    limit: usize,
) -> Result<Vec<PendingScreenBlock>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT rowid_key, id, topic, summary
             FROM screen_activity_blocks
             WHERE embedding_status = 'pending'
             ORDER BY rowid_key ASC
             LIMIT ?1",
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to prepare pending screen blocks: {e}"))
        })?;
    let rows = stmt
        .query_map(params![limit as i64], |r| {
            Ok(PendingScreenBlock {
                rowid_key: r.get(0)?,
                id: r.get(1)?,
                topic: r.get(2)?,
                summary: r.get(3)?,
            })
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query pending screen blocks: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| {
            AmbraError::Database(format!("Failed reading pending screen block: {e}"))
        })?);
    }
    Ok(out)
}

pub fn mark_blocks_embedded_tx(
    conn: &mut Connection,
    items: &[(i64, Vec<f32>)],
) -> Result<(), AmbraError> {
    if items.is_empty() {
        return Ok(());
    }
    if !vector_table_exists(conn, VEC_SCREEN_ACTIVITIES)? {
        return Err(AmbraError::Database(
            "vec_screen_activities table has not been initialized".to_string(),
        ));
    }
    for (rowid_key, embedding) in items {
        upsert_vec_screen_activity(conn, *rowid_key, embedding)?;
        conn.execute(
            "UPDATE screen_activity_blocks SET embedding_status = 'ready' WHERE rowid_key = ?1",
            params![rowid_key],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to mark screen block embedded: {e}")))?;
    }
    Ok(())
}

pub fn search_blocks_hybrid_read(
    conn: &Connection,
    raw_query: &str,
    query_vec: Option<&[f32]>,
    limit: usize,
) -> Result<Vec<ScreenActivityBlockDto>, AmbraError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let fetch_k = limit.saturating_mul(3).max(10);
    let fts_hits = search_blocks_fts_read(conn, raw_query, fetch_k)?;

    let vec_rows = match query_vec {
        Some(vec) if !vec.is_empty() && vector_table_exists(conn, VEC_SCREEN_ACTIVITIES)? => {
            query_vec_screen_activities(conn, vec, fetch_k).unwrap_or_default()
        }
        _ => Vec::new(),
    };

    if vec_rows.is_empty() {
        return Ok(fts_hits.into_iter().take(limit).collect());
    }

    const RRF_K: f64 = 60.0;
    let mut scores: HashMap<String, f64> = HashMap::new();
    let mut blocks: HashMap<String, ScreenActivityBlockDto> = HashMap::new();

    for (rank, block) in fts_hits.into_iter().enumerate() {
        let add = 1.0 / (RRF_K + (rank as f64) + 1.0);
        *scores.entry(block.id.clone()).or_insert(0.0) += add;
        blocks.entry(block.id.clone()).or_insert(block);
    }

    for (rank, (rowid_key, _distance)) in vec_rows.into_iter().enumerate() {
        if let Some(block) = get_block_by_rowid_read(conn, rowid_key)? {
            let add = 1.0 / (RRF_K + (rank as f64) + 1.0);
            *scores.entry(block.id.clone()).or_insert(0.0) += add;
            blocks.entry(block.id.clone()).or_insert(block);
        }
    }

    let mut ranked: Vec<(String, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut out = Vec::with_capacity(limit.min(ranked.len()));
    for (id, _) in ranked.into_iter().take(limit) {
        if let Some(block) = blocks.remove(&id) {
            out.push(block);
        }
    }
    Ok(out)
}

fn get_block_by_rowid_read(
    conn: &Connection,
    rowid_key: i64,
) -> Result<Option<ScreenActivityBlockDto>, AmbraError> {
    conn.query_row(
        "SELECT id, date, start_at, end_at, duration_sec, category, topic, summary,
                matched_doc_path, focus_score, stuck_signal, stuck_hint,
                apps_json, keywords_json, analysis_mode, merged_batches
         FROM screen_activity_blocks WHERE rowid_key = ?1",
        params![rowid_key],
        |r| map_block_row_offset(r, 0),
    )
    .optional()
    .map_err(|e| {
        AmbraError::Database(format!(
            "Failed to query screen block rowid {rowid_key}: {e}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn search_blocks_hybrid_fuses_vec_and_fts_and_falls_back_cleanly() {
        let db = DbHandle::open_in_memory().unwrap();
        let b1 = db
            .screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: "2026-12-10".to_string(),
                start_at: "2026-12-10T09:00:00Z".to_string(),
                end_at: "2026-12-10T09:30:00Z".to_string(),
                duration_sec: 1800,
                category: "research".to_string(),
                topic: "Vector Database Evaluation".to_string(),
                summary: "Compared sqlite-vec and LanceDB for embedded desktop recall".to_string(),
                matched_doc_path: None,
                focus_score: 88,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["msedge.exe".to_string()],
                keywords: vec!["sqlite-vec".to_string(), "lancedb".to_string()],
                analysis_mode: ScreenAnalysisMode::VlmGrid,
            })
            .await
            .unwrap();
        let b2 = db
            .screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: "2026-12-11".to_string(),
                start_at: "2026-12-11T14:00:00Z".to_string(),
                end_at: "2026-12-11T14:20:00Z".to_string(),
                duration_sec: 1200,
                category: "coding".to_string(),
                topic: "UI Glass Theme".to_string(),
                summary: "Refined CSS blur tokens".to_string(),
                matched_doc_path: None,
                focus_score: 79,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Code.exe".to_string()],
                keywords: vec!["css".to_string()],
                analysis_mode: ScreenAnalysisMode::L0TextFallback,
            })
            .await
            .unwrap();

        // FTS fallback when no vector provided
        let fts_only = db
            .screen()
            .search_blocks_hybrid("sqlite-vec".to_string(), None, 3)
            .await
            .unwrap();
        assert_eq!(fts_only.len(), 1);
        assert_eq!(fts_only[0].id, b1.id);

        // Populate vec_screen_activities and verify semantic vector recall without keyword overlap
        db.ensure_vector_tables(4, "test-emb").await.unwrap();
        let pending = db.screen().fetch_pending_blocks(10).await.unwrap();
        assert_eq!(pending.len(), 2);
        let items: Vec<(i64, Vec<f32>)> = pending
            .into_iter()
            .map(|p| {
                let vec = if p.id == b1.id {
                    vec![1.0, 0.0, 0.0, 0.0]
                } else {
                    vec![0.0, 1.0, 0.0, 0.0]
                };
                (p.rowid_key, vec)
            })
            .collect();
        db.screen().mark_blocks_embedded(items).await.unwrap();
        assert!(db
            .screen()
            .fetch_pending_blocks(10)
            .await
            .unwrap()
            .is_empty());

        let vec_hits = db
            .screen()
            .search_blocks_hybrid(
                "unrelated phrasing".to_string(),
                Some(vec![0.99, 0.01, 0.0, 0.0]),
                2,
            )
            .await
            .unwrap();
        assert_eq!(vec_hits[0].id, b1.id);
        assert_eq!(vec_hits[1].id, b2.id);
    }
}
