use ambra_core::AmbraError;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

pub const VEC_DOC_CHUNKS: &str = "vec_doc_chunks";
pub const VEC_PERSONA_MEMORIES: &str = "vec_persona_memories";
pub const VEC_SCREEN_ACTIVITIES: &str = "vec_screen_activities";

pub fn f32_slice_to_le_bytes(embedding: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(embedding.len() * 4);
    for &val in embedding {
        out.extend_from_slice(&val.to_le_bytes());
    }
    out
}

pub fn vector_table_exists(conn: &Connection, table_name: &str) -> Result<bool, AmbraError> {
    let exists: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table_name],
            |row| row.get(0),
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to check vector table '{table_name}': {e}"))
        })?;
    Ok(exists != 0)
}

pub fn current_embedding_dim(conn: &Connection) -> Result<Option<usize>, AmbraError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM app_meta WHERE key = 'embedding_dim'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to read embedding_dim: {e}")))?;

    match raw {
        Some(v) => v
            .parse::<usize>()
            .map(Some)
            .map_err(|e| AmbraError::Database(format!("Invalid stored embedding_dim '{v}': {e}"))),
        None => Ok(None),
    }
}

/// Ensures `vec_doc_chunks`, `vec_persona_memories`, and `vec_screen_activities`
/// exist with the requested `dim`.
///
/// Returns `Ok(true)` if an existing dimension changed and all vector tables
/// were dropped, source `embedding_status` reset to `'pending'`, and recreated.
pub fn ensure_vector_tables(
    conn: &mut Connection,
    dim: usize,
    model: &str,
) -> Result<bool, AmbraError> {
    if dim == 0 {
        return Err(AmbraError::Validation(
            "Embedding dimension must be > 0".to_string(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let stored_dim = current_embedding_dim(conn)?;

    match stored_dim {
        None => {
            create_all_vec_tables(conn, dim)?;
            upsert_app_meta(conn, "embedding_dim", &dim.to_string(), &now)?;
            upsert_app_meta(conn, "embedding_model", model, &now)?;
            Ok(false)
        }
        Some(existing_dim) if existing_dim == dim => {
            create_all_vec_tables(conn, dim)?;
            upsert_app_meta(conn, "embedding_model", model, &now)?;
            Ok(false)
        }
        Some(_) => {
            conn.execute_batch(
                "DROP TABLE IF EXISTS vec_doc_chunks;
                 DROP TABLE IF EXISTS vec_persona_memories;
                 DROP TABLE IF EXISTS vec_screen_activities;",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to drop old vector tables: {e}")))?;

            conn.execute_batch(
                "UPDATE doc_chunks SET embedding_status = 'pending' WHERE embedding_status != 'skipped';
                 UPDATE persona_memories SET embedding_status = 'pending';
                 UPDATE screen_activity_blocks SET embedding_status = 'pending';",
            )
            .map_err(|e| {
                AmbraError::Database(format!(
                    "Failed to reset embedding_status during vector rebuild: {e}"
                ))
            })?;

            upsert_app_meta(conn, "embedding_dim", &dim.to_string(), &now)?;
            upsert_app_meta(conn, "embedding_model", model, &now)?;
            create_all_vec_tables(conn, dim)?;
            Ok(true)
        }
    }
}

fn create_all_vec_tables(conn: &Connection, dim: usize) -> Result<(), AmbraError> {
    let sql = format!(
        "CREATE VIRTUAL TABLE IF NOT EXISTS {VEC_DOC_CHUNKS} USING vec0(
            chunk_id INTEGER PRIMARY KEY,
            embedding FLOAT[{dim}] distance_metric=cosine
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS {VEC_PERSONA_MEMORIES} USING vec0(
            memory_rowid INTEGER PRIMARY KEY,
            embedding FLOAT[{dim}] distance_metric=cosine
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS {VEC_SCREEN_ACTIVITIES} USING vec0(
            activity_rowid INTEGER PRIMARY KEY,
            embedding FLOAT[{dim}] distance_metric=cosine
        );"
    );
    conn.execute_batch(&sql)
        .map_err(|e| AmbraError::Database(format!("Failed to create vec0 tables: {e}")))
}

pub fn upsert_app_meta(
    conn: &Connection,
    key: &str,
    value: &str,
    updated_at: &str,
) -> Result<(), AmbraError> {
    conn.execute(
        "INSERT INTO app_meta (key, value, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, value, updated_at],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to upsert app_meta '{key}': {e}")))?;
    Ok(())
}

pub fn upsert_vec_doc_chunk(
    conn: &Connection,
    chunk_id: i64,
    embedding: &[f32],
) -> Result<(), AmbraError> {
    let bytes = f32_slice_to_le_bytes(embedding);
    conn.execute(
        "DELETE FROM vec_doc_chunks WHERE chunk_id = ?1",
        params![chunk_id],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to delete vec_doc_chunks row: {e}")))?;
    conn.execute(
        "INSERT INTO vec_doc_chunks (chunk_id, embedding) VALUES (?1, ?2)",
        params![chunk_id, bytes],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert vec_doc_chunks row: {e}")))?;
    Ok(())
}

pub fn upsert_vec_persona_memory(
    conn: &Connection,
    memory_rowid: i64,
    embedding: &[f32],
) -> Result<(), AmbraError> {
    let bytes = f32_slice_to_le_bytes(embedding);
    conn.execute(
        "DELETE FROM vec_persona_memories WHERE memory_rowid = ?1",
        params![memory_rowid],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to delete vec_persona_memories row: {e}")))?;
    conn.execute(
        "INSERT INTO vec_persona_memories (memory_rowid, embedding) VALUES (?1, ?2)",
        params![memory_rowid, bytes],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert vec_persona_memories row: {e}")))?;
    Ok(())
}

pub fn upsert_vec_screen_activity(
    conn: &Connection,
    activity_rowid: i64,
    embedding: &[f32],
) -> Result<(), AmbraError> {
    let bytes = f32_slice_to_le_bytes(embedding);
    conn.execute(
        "DELETE FROM vec_screen_activities WHERE activity_rowid = ?1",
        params![activity_rowid],
    )
    .map_err(|e| {
        AmbraError::Database(format!("Failed to delete vec_screen_activities row: {e}"))
    })?;
    conn.execute(
        "INSERT INTO vec_screen_activities (activity_rowid, embedding) VALUES (?1, ?2)",
        params![activity_rowid, bytes],
    )
    .map_err(|e| {
        AmbraError::Database(format!("Failed to insert vec_screen_activities row: {e}"))
    })?;
    Ok(())
}

pub fn query_vec_doc_chunks(
    conn: &Connection,
    query_embedding: &[f32],
    k: usize,
) -> Result<Vec<(i64, f64)>, AmbraError> {
    if k == 0 || query_embedding.is_empty() || !vector_table_exists(conn, VEC_DOC_CHUNKS)? {
        return Ok(Vec::new());
    }
    let bytes = f32_slice_to_le_bytes(query_embedding);
    let mut stmt = conn
        .prepare(
            "SELECT chunk_id, distance
             FROM vec_doc_chunks
             WHERE embedding MATCH ?1 AND k = ?2
             ORDER BY distance",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare vec_doc_chunks KNN: {e}")))?;
    let rows = stmt
        .query_map(params![bytes, k as i64], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?))
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query vec_doc_chunks KNN: {e}")))?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| {
            AmbraError::Database(format!("Failed to read vec_doc_chunks row: {e}"))
        })?);
    }
    Ok(out)
}

pub fn query_vec_persona_memories(
    conn: &Connection,
    query_embedding: &[f32],
    k: usize,
) -> Result<Vec<(i64, f64)>, AmbraError> {
    if k == 0 || query_embedding.is_empty() || !vector_table_exists(conn, VEC_PERSONA_MEMORIES)? {
        return Ok(Vec::new());
    }
    let bytes = f32_slice_to_le_bytes(query_embedding);
    let mut stmt = conn
        .prepare(
            "SELECT memory_rowid, distance
             FROM vec_persona_memories
             WHERE embedding MATCH ?1 AND k = ?2
             ORDER BY distance",
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to prepare vec_persona_memories KNN: {e}"))
        })?;
    let rows = stmt
        .query_map(params![bytes, k as i64], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?))
        })
        .map_err(|e| {
            AmbraError::Database(format!("Failed to query vec_persona_memories KNN: {e}"))
        })?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| {
            AmbraError::Database(format!("Failed to read vec_persona_memories row: {e}"))
        })?);
    }
    Ok(out)
}

pub fn query_vec_screen_activities(
    conn: &Connection,
    query_embedding: &[f32],
    k: usize,
) -> Result<Vec<(i64, f64)>, AmbraError> {
    if k == 0 || query_embedding.is_empty() || !vector_table_exists(conn, VEC_SCREEN_ACTIVITIES)? {
        return Ok(Vec::new());
    }
    let bytes = f32_slice_to_le_bytes(query_embedding);
    let mut stmt = conn
        .prepare(
            "SELECT activity_rowid, distance
             FROM vec_screen_activities
             WHERE embedding MATCH ?1 AND k = ?2
             ORDER BY distance",
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to prepare vec_screen_activities KNN: {e}"))
        })?;
    let rows = stmt
        .query_map(params![bytes, k as i64], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?))
        })
        .map_err(|e| {
            AmbraError::Database(format!("Failed to query vec_screen_activities KNN: {e}"))
        })?;

    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| {
            AmbraError::Database(format!("Failed to read vec_screen_activities row: {e}"))
        })?);
    }
    Ok(out)
}
