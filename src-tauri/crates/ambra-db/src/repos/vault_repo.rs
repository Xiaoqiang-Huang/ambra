use std::collections::{HashMap, HashSet, VecDeque};

use ambra_core::dto::{
    BacklinkHit, GraphEdge, GraphNode, MatchSource, OutlinkRef, SearchHit, SearchMode,
    VaultGraphDto,
};
use ambra_core::AmbraError;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::fts::{build_fts5_match_query, build_fts5_or_query, fuse_rrf, DEFAULT_RRF_K};
use crate::repos::parse_json_vec;
use crate::vec::{query_vec_doc_chunks, upsert_vec_doc_chunk, vector_table_exists, VEC_DOC_CHUNKS};
use crate::DbHandle;

#[derive(Debug, Clone)]
pub struct DocChunkInput {
    pub heading: String,
    pub chunk_index: usize,
    pub content: String,
    pub content_hash: String,
}

#[derive(Debug, Clone)]
pub struct DocLinkInput {
    pub target_raw: String,
    pub target_path: Option<String>,
    pub alias: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpsertDocumentInput {
    pub path: String,
    pub title: String,
    pub frontmatter_json: String,
    pub tags: Vec<String>,
    pub ai_excluded: bool,
    pub word_count: usize,
    pub content_hash: String,
    pub mtime_ms: i64,
    pub chunks: Vec<DocChunkInput>,
    pub links: Vec<DocLinkInput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSummary {
    pub path: String,
    pub title: String,
    pub tags: Vec<String>,
    pub ai_excluded: bool,
    pub word_count: usize,
    pub content_hash: String,
    pub mtime_ms: i64,
    pub indexed_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocumentIndexRecord {
    pub path: String,
    pub title: String,
    pub frontmatter: serde_json::Value,
    pub tags: Vec<String>,
    pub ai_excluded: bool,
    pub word_count: usize,
    pub content_hash: String,
    pub mtime_ms: i64,
    pub indexed_at: String,
    pub backlinks: Vec<BacklinkHit>,
    pub outlinks: Vec<OutlinkRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDocChunk {
    pub chunk_id: i64,
    pub doc_path: String,
    pub heading: String,
    pub content: String,
}

#[derive(Clone, Debug)]
pub struct VaultRepo {
    db: DbHandle,
}

impl VaultRepo {
    pub fn new(db: DbHandle) -> Self {
        Self { db }
    }

    pub async fn upsert_document(&self, input: UpsertDocumentInput) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| upsert_document_tx(conn, &input))
            .await
    }

    pub async fn delete_document(&self, doc_path: String) -> Result<bool, AmbraError> {
        self.db
            .write(move |conn| delete_document_tx(conn, &doc_path))
            .await
    }

    pub async fn rename_document_path(
        &self,
        old_path: String,
        new_path: String,
        new_title: Option<String>,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| {
                rename_document_path_tx(conn, &old_path, &new_path, new_title.as_deref())
            })
            .await
    }

    pub async fn update_doc_links_for_target(
        &self,
        target_raw_stem: String,
        resolved_path: String,
    ) -> Result<usize, AmbraError> {
        self.db
            .write(move |conn| {
                let count = conn
                    .execute(
                        "UPDATE doc_links SET target_path = ?1
                         WHERE target_path IS NULL AND lower(target_raw) = lower(?2)",
                        params![resolved_path, target_raw_stem],
                    )
                    .map_err(|e| {
                        AmbraError::Database(format!("Failed to update unresolved doc_links: {e}"))
                    })?;
                Ok(count)
            })
            .await
    }

    pub async fn get_document_detail(
        &self,
        path: String,
    ) -> Result<Option<DocumentIndexRecord>, AmbraError> {
        self.db
            .read(move |conn| get_document_detail_read(conn, &path))
            .await
    }

    pub async fn list_documents(&self) -> Result<Vec<DocumentSummary>, AmbraError> {
        self.db.read(list_documents_read).await
    }

    pub async fn count_documents(&self) -> Result<usize, AmbraError> {
        self.db
            .read(|conn| {
                let count: i64 = conn
                    .query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))
                    .map_err(|e| AmbraError::Database(format!("Failed to count documents: {e}")))?;
                Ok(count.max(0) as usize)
            })
            .await
    }

    pub async fn get_graph(
        &self,
        center_path: Option<String>,
        depth: u8,
    ) -> Result<VaultGraphDto, AmbraError> {
        self.db
            .read(move |conn| get_graph_read(conn, center_path.as_deref(), depth))
            .await
    }

    pub async fn search_chunks(
        &self,
        query: String,
        query_embedding: Option<Vec<f32>>,
        limit: usize,
        mode: SearchMode,
        exclude_ai_excluded: bool,
    ) -> Result<Vec<SearchHit>, AmbraError> {
        self.db
            .read(move |conn| {
                search_chunks_read(
                    conn,
                    &query,
                    query_embedding.as_deref(),
                    limit,
                    mode,
                    exclude_ai_excluded,
                )
            })
            .await
    }

    pub async fn fetch_pending_chunks(
        &self,
        limit: usize,
    ) -> Result<Vec<PendingDocChunk>, AmbraError> {
        self.db
            .read(move |conn| fetch_pending_chunks_read(conn, limit))
            .await
    }

    pub async fn mark_chunks_embedded(
        &self,
        items: Vec<(i64, Vec<f32>)>,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| mark_chunks_embedded_tx(conn, &items))
            .await
    }
}

pub fn upsert_document_tx(
    conn: &mut Connection,
    input: &UpsertDocumentInput,
) -> Result<(), AmbraError> {
    let now = Utc::now().to_rfc3339();
    let tags_json = serde_json::to_string(&input.tags)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize tags: {e}")))?;

    let has_vec_table = vector_table_exists(conn, VEC_DOC_CHUNKS)?;

    // Snapshot existing ready embeddings by content_hash so unchanged chunks keep
    // their vectors across edits instead of re-embedding the whole document.
    let mut cached_embeddings: std::collections::HashMap<String, Vec<u8>> =
        std::collections::HashMap::new();
    if has_vec_table && !input.ai_excluded {
        let mut snap_stmt = conn
            .prepare(
                "SELECT c.content_hash, v.embedding
                 FROM doc_chunks c
                 INNER JOIN vec_doc_chunks v ON v.chunk_id = c.id
                 WHERE c.doc_path = ?1 AND c.embedding_status = 'ready'",
            )
            .map_err(|e| {
                AmbraError::Database(format!("Failed to snapshot existing chunk vectors: {e}"))
            })?;
        let rows = snap_stmt
            .query_map(params![input.path], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| {
                AmbraError::Database(format!("Failed to read existing chunk vectors: {e}"))
            })?;
        for row in rows.flatten() {
            cached_embeddings.entry(row.0).or_insert(row.1);
        }
    }

    // CRITICAL FTS5 + vec0 invariant: explicitly delete vec_doc_chunks and doc_chunks
    // BEFORE modifying/replacing chunks so AFTER DELETE FTS5 triggers always fire.
    if has_vec_table {
        conn.execute(
            "DELETE FROM vec_doc_chunks
             WHERE chunk_id IN (SELECT id FROM doc_chunks WHERE doc_path = ?1)",
            params![input.path],
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to delete vec_doc_chunks for doc: {e}"))
        })?;
    }

    conn.execute(
        "DELETE FROM doc_chunks WHERE doc_path = ?1",
        params![input.path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to clear old doc_chunks: {e}")))?;

    conn.execute(
        "DELETE FROM doc_links WHERE source_path = ?1",
        params![input.path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to clear old doc_links: {e}")))?;

    conn.execute(
        "INSERT INTO documents (
            path, title, frontmatter_json, tags_json, ai_excluded,
            word_count, content_hash, mtime_ms, indexed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(path) DO UPDATE SET
            title = excluded.title,
            frontmatter_json = excluded.frontmatter_json,
            tags_json = excluded.tags_json,
            ai_excluded = excluded.ai_excluded,
            word_count = excluded.word_count,
            content_hash = excluded.content_hash,
            mtime_ms = excluded.mtime_ms,
            indexed_at = excluded.indexed_at",
        params![
            input.path,
            input.title,
            input.frontmatter_json,
            tags_json,
            i64::from(input.ai_excluded),
            input.word_count as i64,
            input.content_hash,
            input.mtime_ms,
            now
        ],
    )
    .map_err(|e| {
        AmbraError::Database(format!("Failed to upsert document '{}': {e}", input.path))
    })?;

    let initial_emb_status = if input.ai_excluded {
        "skipped"
    } else {
        "pending"
    };
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO doc_chunks (
                    doc_path, heading, chunk_index, content, content_hash, embedding_status
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to prepare chunk insert: {e}")))?;
        let mut restored_vectors: Vec<(i64, Vec<u8>)> = Vec::new();
        for chunk in &input.chunks {
            let cached = if !input.ai_excluded {
                cached_embeddings.get(&chunk.content_hash).cloned()
            } else {
                None
            };
            let status = if cached.is_some() {
                "ready"
            } else {
                initial_emb_status
            };
            stmt.execute(params![
                input.path,
                chunk.heading,
                chunk.chunk_index as i64,
                chunk.content,
                chunk.content_hash,
                status
            ])
            .map_err(|e| AmbraError::Database(format!("Failed to insert doc_chunk: {e}")))?;
            if let Some(vec_bytes) = cached {
                restored_vectors.push((conn.last_insert_rowid(), vec_bytes));
            }
        }
        if has_vec_table && !restored_vectors.is_empty() {
            let mut vec_stmt = conn
                .prepare("INSERT INTO vec_doc_chunks (chunk_id, embedding) VALUES (?1, ?2)")
                .map_err(|e| {
                    AmbraError::Database(format!("Failed to prepare vec_doc_chunks restore: {e}"))
                })?;
            for (chunk_id, vec_bytes) in restored_vectors {
                vec_stmt
                    .execute(params![chunk_id, vec_bytes])
                    .map_err(|e| {
                        AmbraError::Database(format!("Failed to restore cached chunk vector: {e}"))
                    })?;
            }
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO doc_links (source_path, target_raw, target_path, alias)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to prepare link insert: {e}")))?;
        for link in &input.links {
            stmt.execute(params![
                input.path,
                link.target_raw,
                link.target_path,
                link.alias
            ])
            .map_err(|e| AmbraError::Database(format!("Failed to insert doc_link: {e}")))?;
        }
    }

    Ok(())
}

pub fn delete_document_tx(conn: &mut Connection, doc_path: &str) -> Result<bool, AmbraError> {
    if vector_table_exists(conn, VEC_DOC_CHUNKS)? {
        conn.execute(
            "DELETE FROM vec_doc_chunks
             WHERE chunk_id IN (SELECT id FROM doc_chunks WHERE doc_path = ?1)",
            params![doc_path],
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to delete vec_doc_chunks on delete: {e}"))
        })?;
    }

    // Explicitly delete doc_chunks BEFORE documents so AFTER DELETE triggers fire cleanly.
    conn.execute(
        "DELETE FROM doc_chunks WHERE doc_path = ?1",
        params![doc_path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to delete doc_chunks: {e}")))?;

    conn.execute(
        "DELETE FROM doc_links WHERE source_path = ?1",
        params![doc_path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to delete doc_links: {e}")))?;

    conn.execute(
        "UPDATE doc_links SET target_path = NULL WHERE target_path = ?1",
        params![doc_path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to clear incoming doc_links: {e}")))?;

    let deleted = conn
        .execute("DELETE FROM documents WHERE path = ?1", params![doc_path])
        .map_err(|e| {
            AmbraError::Database(format!("Failed to delete document '{doc_path}': {e}"))
        })?;

    Ok(deleted > 0)
}

struct StoredDocumentRow {
    title: String,
    frontmatter_json: String,
    tags_json: String,
    ai_excluded: i64,
    word_count: i64,
    content_hash: String,
    mtime_ms: i64,
    indexed_at: String,
}

pub fn rename_document_path_tx(
    conn: &mut Connection,
    old_path: &str,
    new_path: &str,
    new_title: Option<&str>,
) -> Result<(), AmbraError> {
    if old_path == new_path {
        return Ok(());
    }

    let existing: Option<StoredDocumentRow> = conn
        .query_row(
            "SELECT title, frontmatter_json, tags_json, ai_excluded, word_count,
                    content_hash, mtime_ms, indexed_at
             FROM documents WHERE path = ?1",
            params![old_path],
            |row| {
                Ok(StoredDocumentRow {
                    title: row.get(0)?,
                    frontmatter_json: row.get(1)?,
                    tags_json: row.get(2)?,
                    ai_excluded: row.get(3)?,
                    word_count: row.get(4)?,
                    content_hash: row.get(5)?,
                    mtime_ms: row.get(6)?,
                    indexed_at: row.get(7)?,
                })
            },
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to read document for rename: {e}")))?;

    let Some(doc) = existing else {
        return Err(AmbraError::Validation(format!(
            "Cannot rename missing document '{old_path}'"
        )));
    };

    let chunks: Vec<(i64, String, i64, String, String, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, heading, chunk_index, content, content_hash, embedding_status
                 FROM doc_chunks WHERE doc_path = ?1 ORDER BY chunk_index",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to read doc_chunks: {e}")))?;
        let rows = stmt
            .query_map(params![old_path], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .map_err(|e| AmbraError::Database(format!("Failed to map doc_chunks: {e}")))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(
                r.map_err(|e| AmbraError::Database(format!("Failed reading chunk row: {e}")))?,
            );
        }
        out
    };

    let vec_exists = vector_table_exists(conn, VEC_DOC_CHUNKS)?;
    let saved_vecs: Vec<(i64, Vec<u8>)> = if vec_exists {
        let mut stmt = conn
            .prepare(
                "SELECT v.chunk_id, v.embedding
                 FROM vec_doc_chunks v
                 JOIN doc_chunks c ON c.id = v.chunk_id
                 WHERE c.doc_path = ?1",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to read vec_doc_chunks: {e}")))?;
        let rows = stmt
            .query_map(params![old_path], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| AmbraError::Database(format!("Failed to map vec_doc_chunks: {e}")))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading vec row: {e}")))?);
        }
        out
    } else {
        Vec::new()
    };

    let outlinks: Vec<(String, Option<String>, Option<String>)> = {
        let mut stmt = conn
            .prepare("SELECT target_raw, target_path, alias FROM doc_links WHERE source_path = ?1")
            .map_err(|e| AmbraError::Database(format!("Failed to read doc_links: {e}")))?;
        let rows = stmt
            .query_map(params![old_path], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .map_err(|e| AmbraError::Database(format!("Failed to map doc_links: {e}")))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading link row: {e}")))?);
        }
        out
    };

    if vec_exists {
        conn.execute(
            "DELETE FROM vec_doc_chunks
             WHERE chunk_id IN (SELECT id FROM doc_chunks WHERE doc_path = ?1)",
            params![old_path],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to delete vec_doc_chunks: {e}")))?;
    }
    conn.execute(
        "DELETE FROM doc_chunks WHERE doc_path = ?1",
        params![old_path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to delete old doc_chunks: {e}")))?;
    conn.execute(
        "DELETE FROM doc_links WHERE source_path = ?1",
        params![old_path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to delete old doc_links: {e}")))?;
    conn.execute("DELETE FROM documents WHERE path = ?1", params![old_path])
        .map_err(|e| AmbraError::Database(format!("Failed to delete old document row: {e}")))?;

    let final_title = new_title.unwrap_or(&doc.title);
    conn.execute(
        "INSERT INTO documents (
            path, title, frontmatter_json, tags_json, ai_excluded,
            word_count, content_hash, mtime_ms, indexed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            new_path,
            final_title,
            doc.frontmatter_json,
            doc.tags_json,
            doc.ai_excluded,
            doc.word_count,
            doc.content_hash,
            doc.mtime_ms,
            doc.indexed_at
        ],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to insert renamed document: {e}")))?;

    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO doc_chunks (
                    id, doc_path, heading, chunk_index, content, content_hash, embedding_status
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to prepare chunk restore: {e}")))?;
        for (id, heading, chunk_index, content, c_hash, emb_status) in chunks {
            stmt.execute(params![
                id,
                new_path,
                heading,
                chunk_index,
                content,
                c_hash,
                emb_status
            ])
            .map_err(|e| AmbraError::Database(format!("Failed to restore doc_chunk: {e}")))?;
        }
    }

    if vec_exists && !saved_vecs.is_empty() {
        let mut stmt = conn
            .prepare("INSERT INTO vec_doc_chunks (chunk_id, embedding) VALUES (?1, ?2)")
            .map_err(|e| AmbraError::Database(format!("Failed to prepare vec restore: {e}")))?;
        for (chunk_id, emb_bytes) in saved_vecs {
            stmt.execute(params![chunk_id, emb_bytes])
                .map_err(|e| AmbraError::Database(format!("Failed to restore vec row: {e}")))?;
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO doc_links (source_path, target_raw, target_path, alias)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to prepare link restore: {e}")))?;
        for (target_raw, target_path, alias) in outlinks {
            let updated_target = if target_path.as_deref() == Some(old_path) {
                Some(new_path.to_string())
            } else {
                target_path
            };
            stmt.execute(params![new_path, target_raw, updated_target, alias])
                .map_err(|e| AmbraError::Database(format!("Failed to restore doc_link: {e}")))?;
        }
    }

    conn.execute(
        "UPDATE doc_links SET target_path = ?1 WHERE target_path = ?2",
        params![new_path, old_path],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to update backlink targets: {e}")))?;

    Ok(())
}

pub fn get_document_detail_read(
    conn: &Connection,
    path: &str,
) -> Result<Option<DocumentIndexRecord>, AmbraError> {
    let row: Option<(String, String, String, i64, i64, i64, String)> = conn
        .query_row(
            "SELECT title, frontmatter_json, tags_json, ai_excluded, word_count, mtime_ms, indexed_at
             FROM documents WHERE path = ?1",
            params![path],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to query document '{path}': {e}")))?;

    let Some((title, fm_raw, tags_raw, ai_excluded, word_count, mtime_ms, indexed_at)) = row else {
        return Ok(None);
    };

    let frontmatter = serde_json::from_str(&fm_raw)
        .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
    let tags = parse_json_vec(&tags_raw);

    let backlinks = {
        let mut stmt = conn
            .prepare(
                "SELECT l.source_path, COALESCE(d.title, l.source_path), l.target_raw, l.alias
                 FROM doc_links l
                 LEFT JOIN documents d ON d.path = l.source_path
                 WHERE l.target_path = ?1
                 ORDER BY l.source_path, l.id",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to prepare backlinks query: {e}")))?;
        let rows = stmt
            .query_map(params![path], |r| {
                Ok(BacklinkHit {
                    source_path: r.get(0)?,
                    source_title: r.get(1)?,
                    target_raw: r.get(2)?,
                    alias: r.get(3)?,
                })
            })
            .map_err(|e| AmbraError::Database(format!("Failed to query backlinks: {e}")))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading backlink: {e}")))?);
        }
        out
    };

    let outlinks = {
        let mut stmt = conn
            .prepare(
                "SELECT target_raw, target_path, alias
                 FROM doc_links
                 WHERE source_path = ?1
                 ORDER BY id",
            )
            .map_err(|e| AmbraError::Database(format!("Failed to prepare outlinks query: {e}")))?;
        let rows = stmt
            .query_map(params![path], |r| {
                Ok(OutlinkRef {
                    target_raw: r.get(0)?,
                    target_path: r.get(1)?,
                    alias: r.get(2)?,
                })
            })
            .map_err(|e| AmbraError::Database(format!("Failed to query outlinks: {e}")))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading outlink: {e}")))?);
        }
        out
    };

    Ok(Some(DocumentIndexRecord {
        path: path.to_string(),
        title,
        frontmatter,
        tags,
        ai_excluded: ai_excluded != 0,
        word_count: word_count.max(0) as usize,
        content_hash: String::new(),
        mtime_ms,
        indexed_at,
        backlinks,
        outlinks,
    }))
}

pub fn list_documents_read(conn: &Connection) -> Result<Vec<DocumentSummary>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT path, title, tags_json, ai_excluded, word_count, content_hash, mtime_ms, indexed_at
             FROM documents ORDER BY path ASC",
        )
        .map_err(|e| AmbraError::Database(format!("Failed to prepare list_documents: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            let tags_raw: String = r.get(2)?;
            let ai_excluded: i64 = r.get(3)?;
            let word_count: i64 = r.get(4)?;
            Ok(DocumentSummary {
                path: r.get(0)?,
                title: r.get(1)?,
                tags: parse_json_vec(&tags_raw),
                ai_excluded: ai_excluded != 0,
                word_count: word_count.max(0) as usize,
                content_hash: r.get(5)?,
                mtime_ms: r.get(6)?,
                indexed_at: r.get(7)?,
            })
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query list_documents: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading doc row: {e}")))?);
    }
    Ok(out)
}

pub fn get_graph_read(
    conn: &Connection,
    center_path: Option<&str>,
    depth: u8,
) -> Result<VaultGraphDto, AmbraError> {
    let mut doc_labels: HashMap<String, String> = HashMap::new();
    {
        let mut stmt = conn
            .prepare("SELECT path, title FROM documents ORDER BY path")
            .map_err(|e| AmbraError::Database(format!("Failed to query graph nodes: {e}")))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| AmbraError::Database(format!("Failed to map graph nodes: {e}")))?;
        for r in rows {
            let (path, title) =
                r.map_err(|e| AmbraError::Database(format!("Failed reading graph node: {e}")))?;
            doc_labels.insert(path, title);
        }
    }

    let mut all_edges: Vec<GraphEdge> = Vec::new();
    {
        let mut stmt = conn
            .prepare("SELECT source_path, target_raw, target_path FROM doc_links ORDER BY id")
            .map_err(|e| AmbraError::Database(format!("Failed to query graph edges: {e}")))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|e| AmbraError::Database(format!("Failed to map graph edges: {e}")))?;
        for r in rows {
            let (source, target_raw, target_path) =
                r.map_err(|e| AmbraError::Database(format!("Failed reading graph edge: {e}")))?;
            let resolved = target_path.is_some();
            let target = target_path.unwrap_or(target_raw);
            doc_labels
                .entry(target.clone())
                .or_insert_with(|| target.clone());
            all_edges.push(GraphEdge {
                source,
                target,
                resolved,
            });
        }
    }

    let selected_nodes: HashSet<String> = if let Some(center) = center_path {
        if !doc_labels.contains_key(center) {
            HashSet::new()
        } else {
            let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
            for edge in &all_edges {
                adj.entry(edge.source.as_str())
                    .or_default()
                    .push(edge.target.as_str());
                adj.entry(edge.target.as_str())
                    .or_default()
                    .push(edge.source.as_str());
            }

            let mut visited: HashSet<String> = HashSet::new();
            let mut queue: VecDeque<(String, u8)> = VecDeque::new();
            visited.insert(center.to_string());
            queue.push_back((center.to_string(), 0));

            while let Some((node, d)) = queue.pop_front() {
                if d >= depth {
                    continue;
                }
                if let Some(neighbors) = adj.get(node.as_str()) {
                    for &nbr in neighbors {
                        if visited.insert(nbr.to_string()) {
                            queue.push_back((nbr.to_string(), d + 1));
                        }
                    }
                }
            }
            visited
        }
    } else {
        doc_labels.keys().cloned().collect()
    };

    let edges: Vec<GraphEdge> = all_edges
        .into_iter()
        .filter(|e| selected_nodes.contains(&e.source) && selected_nodes.contains(&e.target))
        .collect();

    let mut degrees: HashMap<String, usize> = HashMap::new();
    for edge in &edges {
        *degrees.entry(edge.source.clone()).or_insert(0) += 1;
        *degrees.entry(edge.target.clone()).or_insert(0) += 1;
    }

    let mut nodes: Vec<GraphNode> = selected_nodes
        .into_iter()
        .map(|id| {
            let label = doc_labels.get(&id).cloned().unwrap_or_else(|| id.clone());
            let degree = degrees.get(&id).copied().unwrap_or(0);
            GraphNode { id, label, degree }
        })
        .collect();
    nodes.sort_by(|a, b| a.id.cmp(&b.id));

    Ok(VaultGraphDto { nodes, edges })
}

struct ChunkRowMeta {
    doc_path: String,
    title: String,
    heading: String,
    content: String,
}

pub fn search_chunks_read(
    conn: &Connection,
    query: &str,
    query_embedding: Option<&[f32]>,
    limit: usize,
    mode: SearchMode,
    exclude_ai_excluded: bool,
) -> Result<Vec<SearchHit>, AmbraError> {
    if limit == 0 {
        return Ok(Vec::new());
    }

    let candidate_k = (limit.saturating_mul(3)).max(20);
    let fts_hits = match mode {
        SearchMode::Vector => Vec::new(),
        SearchMode::Fts | SearchMode::Hybrid => {
            query_fts_doc_chunks(conn, query, candidate_k, exclude_ai_excluded)?
        }
    };

    let vec_raw = match mode {
        SearchMode::Fts => Vec::new(),
        SearchMode::Vector | SearchMode::Hybrid => match query_embedding {
            Some(emb) => query_vec_doc_chunks(conn, emb, candidate_k)?,
            None => Vec::new(),
        },
    };

    let vec_filtered = filter_vec_chunk_ids(conn, &vec_raw, exclude_ai_excluded)?;

    if mode == SearchMode::Fts || (mode == SearchMode::Hybrid && vec_filtered.is_empty()) {
        return Ok(fts_hits
            .into_iter()
            .take(limit)
            .map(|(_id, meta, bm25_score, snippet)| SearchHit {
                doc_path: meta.doc_path,
                title: meta.title,
                heading: meta.heading,
                snippet,
                score: bm25_score,
                match_source: MatchSource::Fts,
            })
            .collect());
    }

    if mode == SearchMode::Vector {
        let mut out = Vec::new();
        for (chunk_id, distance) in vec_filtered.into_iter().take(limit) {
            if let Some(meta) = load_chunk_meta(conn, chunk_id)? {
                out.push(SearchHit {
                    doc_path: meta.doc_path,
                    title: meta.title,
                    heading: meta.heading,
                    snippet: make_snippet(&meta.content, 180),
                    score: (1.0 - distance).max(0.0),
                    match_source: MatchSource::Vector,
                });
            }
        }
        return Ok(out);
    }

    let fts_ids: Vec<i64> = fts_hits.iter().map(|(id, _, _, _)| *id).collect();
    let vec_ids: Vec<i64> = vec_filtered.iter().map(|(id, _)| *id).collect();
    let fused = fuse_rrf(&vec_ids, &fts_ids, DEFAULT_RRF_K);

    let fts_snippets: HashMap<i64, String> = fts_hits
        .into_iter()
        .map(|(id, _, _, snip)| (id, snip))
        .collect();

    let mut out = Vec::new();
    for hit in fused.into_iter().take(limit) {
        if let Some(meta) = load_chunk_meta(conn, hit.id)? {
            let match_source = match (hit.in_vec, hit.in_fts) {
                (true, true) => MatchSource::Hybrid,
                (false, true) => MatchSource::Fts,
                (true, false) => MatchSource::Vector,
                (false, false) => MatchSource::Fts,
            };
            let snippet = fts_snippets
                .get(&hit.id)
                .cloned()
                .unwrap_or_else(|| make_snippet(&meta.content, 180));
            out.push(SearchHit {
                doc_path: meta.doc_path,
                title: meta.title,
                heading: meta.heading,
                snippet,
                score: hit.score,
                match_source,
            });
        }
    }

    Ok(out)
}

fn query_fts_doc_chunks(
    conn: &Connection,
    raw_query: &str,
    limit: usize,
    exclude_ai_excluded: bool,
) -> Result<Vec<(i64, ChunkRowMeta, f64, String)>, AmbraError> {
    let Some(strict_match) = build_fts5_match_query(raw_query) else {
        return Ok(Vec::new());
    };

    let mut rows = run_fts_doc_query(conn, &strict_match, limit, exclude_ai_excluded)?;
    if rows.is_empty() {
        if let Some(or_match) = build_fts5_or_query(raw_query) {
            if or_match != strict_match {
                rows = run_fts_doc_query(conn, &or_match, limit, exclude_ai_excluded)?;
            }
        }
    }

    // Convert into tuple (id, meta, score, snippet)
    Ok(rows)
}

fn run_fts_doc_query(
    conn: &Connection,
    fts_expr: &str,
    limit: usize,
    exclude_ai_excluded: bool,
) -> Result<Vec<(i64, ChunkRowMeta, f64, String)>, AmbraError> {
    let sql = if exclude_ai_excluded {
        "SELECT c.id, c.doc_path, d.title, c.heading, c.content,
                -bm25(fts_doc_chunks) AS score,
                snippet(fts_doc_chunks, 0, '', '', '...', 24) AS snip
         FROM fts_doc_chunks
         JOIN doc_chunks c ON c.id = fts_doc_chunks.rowid
         JOIN documents d ON d.path = c.doc_path
         WHERE fts_doc_chunks MATCH ?1 AND d.ai_excluded = 0
         ORDER BY bm25(fts_doc_chunks)
         LIMIT ?2"
    } else {
        "SELECT c.id, c.doc_path, d.title, c.heading, c.content,
                -bm25(fts_doc_chunks) AS score,
                snippet(fts_doc_chunks, 0, '', '', '...', 24) AS snip
         FROM fts_doc_chunks
         JOIN doc_chunks c ON c.id = fts_doc_chunks.rowid
         JOIN documents d ON d.path = c.doc_path
         WHERE fts_doc_chunks MATCH ?1
         ORDER BY bm25(fts_doc_chunks)
         LIMIT ?2"
    };

    let mut stmt = conn.prepare(sql).map_err(|e| {
        AmbraError::Database(format!("Failed to prepare fts_doc_chunks query: {e}"))
    })?;
    let rows = stmt
        .query_map(params![fts_expr, limit as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                ChunkRowMeta {
                    doc_path: r.get(1)?,
                    title: r.get(2)?,
                    heading: r.get(3)?,
                    content: r.get(4)?,
                },
                r.get::<_, f64>(5)?,
                r.get::<_, String>(6)?,
            ))
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query fts_doc_chunks: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AmbraError::Database(format!("Failed reading FTS chunk: {e}")))?);
    }
    Ok(out)
}

fn filter_vec_chunk_ids(
    conn: &Connection,
    vec_hits: &[(i64, f64)],
    exclude_ai_excluded: bool,
) -> Result<Vec<(i64, f64)>, AmbraError> {
    if !exclude_ai_excluded || vec_hits.is_empty() {
        return Ok(vec_hits.to_vec());
    }
    let mut out = Vec::with_capacity(vec_hits.len());
    for &(chunk_id, dist) in vec_hits {
        let excluded: Option<i64> = conn
            .query_row(
                "SELECT d.ai_excluded
                 FROM doc_chunks c
                 JOIN documents d ON d.path = c.doc_path
                 WHERE c.id = ?1",
                params![chunk_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| {
                AmbraError::Database(format!("Failed to check ai_excluded for chunk: {e}"))
            })?;
        if excluded == Some(0) {
            out.push((chunk_id, dist));
        }
    }
    Ok(out)
}

fn load_chunk_meta(conn: &Connection, chunk_id: i64) -> Result<Option<ChunkRowMeta>, AmbraError> {
    conn.query_row(
        "SELECT c.doc_path, d.title, c.heading, c.content
         FROM doc_chunks c
         JOIN documents d ON d.path = c.doc_path
         WHERE c.id = ?1",
        params![chunk_id],
        |r| {
            Ok(ChunkRowMeta {
                doc_path: r.get(0)?,
                title: r.get(1)?,
                heading: r.get(2)?,
                content: r.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|e| AmbraError::Database(format!("Failed to load doc_chunk {chunk_id}: {e}")))
}

fn make_snippet(content: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in content.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

pub fn fetch_pending_chunks_read(
    conn: &Connection,
    limit: usize,
) -> Result<Vec<PendingDocChunk>, AmbraError> {
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.doc_path, c.heading, c.content
             FROM doc_chunks c
             JOIN documents d ON d.path = c.doc_path
             WHERE c.embedding_status = 'pending' AND d.ai_excluded = 0
             ORDER BY c.id ASC
             LIMIT ?1",
        )
        .map_err(|e| {
            AmbraError::Database(format!("Failed to prepare pending chunks query: {e}"))
        })?;

    let rows = stmt
        .query_map(params![limit as i64], |r| {
            Ok(PendingDocChunk {
                chunk_id: r.get(0)?,
                doc_path: r.get(1)?,
                heading: r.get(2)?,
                content: r.get(3)?,
            })
        })
        .map_err(|e| AmbraError::Database(format!("Failed to query pending chunks: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(
            r.map_err(|e| AmbraError::Database(format!("Failed reading pending chunk: {e}")))?,
        );
    }
    Ok(out)
}

pub fn mark_chunks_embedded_tx(
    conn: &mut Connection,
    items: &[(i64, Vec<f32>)],
) -> Result<(), AmbraError> {
    if items.is_empty() {
        return Ok(());
    }
    if !vector_table_exists(conn, VEC_DOC_CHUNKS)? {
        return Err(AmbraError::Database(
            "vec_doc_chunks table has not been initialized".to_string(),
        ));
    }

    for (chunk_id, embedding) in items {
        upsert_vec_doc_chunk(conn, *chunk_id, embedding)?;
        conn.execute(
            "UPDATE doc_chunks SET embedding_status = 'ready' WHERE id = ?1",
            params![chunk_id],
        )
        .map_err(|e| AmbraError::Database(format!("Failed to mark chunk embedded: {e}")))?;
    }
    Ok(())
}
