pub mod actor;
pub mod fts;
pub mod pool;
pub mod repos;
pub mod vec;

use std::path::Path;
use std::sync::Once;

use ambra_core::AmbraError;
use chrono::Utc;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use crate::actor::{execute_write_tx, DbWriteActor};
use crate::pool::{DbReadPool, READ_POOL_SIZE};
use crate::repos::{BudgetRepo, CompanionRepo, MemoryRepo, ScreenRepo, VaultRepo};
use crate::vec::{ensure_vector_tables, upsert_app_meta};

const MIGRATION_0001: &str = include_str!("../migrations/0001_init.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_companion_enhancements.sql");

static INIT_SQLITE_VEC: Once = Once::new();

pub fn register_sqlite_vec() {
    INIT_SQLITE_VEC.call_once(|| unsafe {
        #[allow(clippy::missing_transmute_annotations)]
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
}

pub fn apply_pragmas(conn: &Connection) -> Result<(), AmbraError> {
    let _journal_mode: String = conn
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(|e| AmbraError::Database(format!("Failed to set PRAGMA journal_mode: {e}")))?;

    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -16000;",
    )
    .map_err(|e| AmbraError::Database(format!("Failed to apply SQLite PRAGMAs: {e}")))
}

pub fn run_migrations(conn: &mut Connection) -> Result<(), AmbraError> {
    execute_write_tx(conn, |tx_conn| {
        let has_migrations_table: i64 = tx_conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM sqlite_master
                    WHERE type = 'table' AND name = 'schema_migrations'
                )",
                [],
                |row| row.get(0),
            )
            .map_err(|e| {
                AmbraError::Database(format!("Failed to inspect schema_migrations: {e}"))
            })?;

        let already_applied = if has_migrations_table != 0 {
            let found: Option<i64> = tx_conn
                .query_row(
                    "SELECT version FROM schema_migrations WHERE version = 1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| {
                    AmbraError::Database(format!("Failed to check schema_migrations v1: {e}"))
                })?;
            found.is_some()
        } else {
            false
        };

        if !already_applied {
            tx_conn.execute_batch(MIGRATION_0001).map_err(|e| {
                AmbraError::Database(format!("Failed to execute migration 0001_init.sql: {e}"))
            })?;
            let now = Utc::now().to_rfc3339();
            tx_conn
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (1, ?1)",
                    params![now],
                )
                .map_err(|e| {
                    AmbraError::Database(format!("Failed to record schema_migrations v1: {e}"))
                })?;
            upsert_app_meta(tx_conn, "schema_version", "1", &now)?;
        }

        let v2_applied: Option<i64> = tx_conn
            .query_row(
                "SELECT version FROM schema_migrations WHERE version = 2",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| {
                AmbraError::Database(format!("Failed to check schema_migrations v2: {e}"))
            })?;

        if v2_applied.is_none() {
            tx_conn.execute_batch(MIGRATION_0002).map_err(|e| {
                AmbraError::Database(format!(
                    "Failed to execute migration 0002_companion_enhancements.sql: {e}"
                ))
            })?;
            let now = Utc::now().to_rfc3339();
            tx_conn
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (2, ?1)",
                    params![now],
                )
                .map_err(|e| {
                    AmbraError::Database(format!("Failed to record schema_migrations v2: {e}"))
                })?;
            upsert_app_meta(tx_conn, "schema_version", "2", &now)?;
        }

        Ok(())
    })
}

#[derive(Clone, Debug)]
pub struct DbHandle {
    pub path: String,
    writer: DbWriteActor,
    readers: DbReadPool,
}

impl DbHandle {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AmbraError> {
        register_sqlite_vec();
        let db_path = path.as_ref();
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    AmbraError::Database(format!(
                        "Failed to create database directory '{}': {e}",
                        parent.display()
                    ))
                })?;
            }
        }

        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut write_conn = Connection::open_with_flags(db_path, flags).map_err(|e| {
            AmbraError::Database(format!(
                "Failed to open database '{}': {e}",
                db_path.display()
            ))
        })?;
        apply_pragmas(&write_conn)?;
        run_migrations(&mut write_conn)?;

        let writer = DbWriteActor::spawn(write_conn);
        let readers = DbReadPool::open_file(db_path, READ_POOL_SIZE)?;

        Ok(Self {
            path: db_path.to_string_lossy().into_owned(),
            writer,
            readers,
        })
    }

    pub fn open_in_memory() -> Result<Self, AmbraError> {
        let mut conn = Self::open_raw_in_memory()?;
        run_migrations(&mut conn)?;
        let writer = DbWriteActor::spawn(conn);
        let readers = DbReadPool::from_in_memory(writer.clone());
        Ok(Self {
            path: ":memory:".to_string(),
            writer,
            readers,
        })
    }

    pub fn open_raw_in_memory() -> Result<Connection, AmbraError> {
        register_sqlite_vec();
        let conn = Connection::open_in_memory()
            .map_err(|e| AmbraError::Database(format!("Failed to open in-memory DB: {e}")))?;
        apply_pragmas(&conn)?;
        Ok(conn)
    }

    pub fn read_pool_size(&self) -> usize {
        self.readers.pool_size()
    }

    pub async fn write<F, T>(&self, f: F) -> Result<T, AmbraError>
    where
        F: FnOnce(&mut Connection) -> Result<T, AmbraError> + Send + 'static,
        T: Send + 'static,
    {
        self.writer.write(f).await
    }

    pub async fn read<F, T>(&self, f: F) -> Result<T, AmbraError>
    where
        F: FnOnce(&Connection) -> Result<T, AmbraError> + Send + 'static,
        T: Send + 'static,
    {
        self.readers.read(f).await
    }

    pub async fn flush(&self) -> Result<(), AmbraError> {
        self.writer.flush().await
    }

    pub async fn ensure_vector_tables(&self, dim: usize, model: &str) -> Result<bool, AmbraError> {
        let model_owned = model.to_string();
        self.write(move |conn| ensure_vector_tables(conn, dim, &model_owned))
            .await
    }

    pub async fn get_meta(&self, key: &str) -> Result<Option<String>, AmbraError> {
        let key_owned = key.to_string();
        self.read(move |conn| {
            conn.query_row(
                "SELECT value FROM app_meta WHERE key = ?1",
                params![key_owned],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| AmbraError::Database(format!("Failed to read app_meta: {e}")))
        })
        .await
    }

    pub async fn set_meta(&self, key: &str, value: &str) -> Result<(), AmbraError> {
        let key_owned = key.to_string();
        let value_owned = value.to_string();
        self.write(move |conn| {
            let now = Utc::now().to_rfc3339();
            upsert_app_meta(conn, &key_owned, &value_owned, &now)
        })
        .await
    }

    pub fn vault(&self) -> VaultRepo {
        VaultRepo::new(self.clone())
    }

    pub fn memory(&self) -> MemoryRepo {
        MemoryRepo::new(self.clone())
    }

    pub fn companion(&self) -> CompanionRepo {
        CompanionRepo::new(self.clone())
    }

    pub fn screen(&self) -> ScreenRepo {
        ScreenRepo::new(self.clone())
    }

    pub fn budget(&self) -> BudgetRepo {
        BudgetRepo::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::companion_repo::{CompanionStateUpdate, NewChatMessage, NewOpenLoop};
    use crate::repos::memory_repo::{NewMemoryCandidate, NewPersonaMemory};
    use crate::repos::screen_repo::NewScreenActivityBlock;
    use crate::repos::vault_repo::{DocChunkInput, DocLinkInput, UpsertDocumentInput};
    use crate::repos::{normalized_content_hash, sha256_hex};
    use ambra_core::config::RelationMode;
    use ambra_core::dto::{
        BudgetBucket, CandidateEdits, CandidateStatus, ChatSessionMode, MatchSource, MemoryHorizon,
        MemoryRole, MemoryStatus, MessageOrigin, OpenLoopStatus, PersonaDimension,
        ScreenAnalysisMode, SearchMode,
    };
    use tempfile::tempdir;

    #[tokio::test]
    async fn opens_in_memory_db_with_sqlite_vec_fts5_and_seeds() {
        let db = DbHandle::open_in_memory().unwrap();
        let vec_ver: String = db
            .read(|conn| {
                conn.query_row("SELECT vec_version()", [], |row| row.get(0))
                    .map_err(|e| AmbraError::Database(e.to_string()))
            })
            .await
            .unwrap();
        assert!(!vec_ver.is_empty());

        // Seeded 4 core memory blocks
        let blocks = db.memory().get_core_blocks().await.unwrap();
        let slots: Vec<&str> = blocks.iter().map(|b| b.slot.as_str()).collect();
        assert_eq!(
            slots,
            vec![
                "active_boundaries",
                "persona_identity",
                "user_profile",
                "mental_model_digest"
            ]
        );

        // Seeded singleton companion_state
        let state = db.companion().get_state().await.unwrap();
        assert_eq!(state.relation_mode, RelationMode::Twin);
        assert!((state.mood_valence - 0.15).abs() < 1e-6);
        assert!((state.mood_arousal - 0.25).abs() < 1e-6);
        assert!((state.familiarity_score - 10.0).abs() < 1e-6);
        assert!((state.trust_score - 10.0).abs() < 1e-6);
        assert_eq!(state.pet_affinity, 14);
        assert_eq!(state.relationship_stage, "初识");

        // Migration idempotency check
        assert_eq!(
            db.get_meta("schema_version").await.unwrap().as_deref(),
            Some("2")
        );
    }

    #[tokio::test]
    async fn concurrent_write_actor_and_4_reader_wal_pool_stress_test() {
        let tmp = tempdir().unwrap();
        let db_path = tmp.path().join("stress.db");
        let db = DbHandle::open(&db_path).unwrap();
        assert_eq!(db.read_pool_size(), 4);

        let journal_mode: String = db
            .read(|conn| {
                conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))
                    .map_err(|e| AmbraError::Database(e.to_string()))
            })
            .await
            .unwrap();
        assert_eq!(journal_mode.to_lowercase(), "wal");

        let mut handles = Vec::new();
        for w in 0..16usize {
            let db_clone = db.clone();
            handles.push(tokio::spawn(async move {
                let vault = db_clone.vault();
                for i in 0..5usize {
                    let path = format!("notes/worker_{w}_doc_{i}.md");
                    vault
                        .upsert_document(UpsertDocumentInput {
                            path: path.clone(),
                            title: format!("Doc {w}-{i}"),
                            frontmatter_json: "{}".to_string(),
                            tags: vec!["stress".to_string()],
                            ai_excluded: false,
                            word_count: 10,
                            content_hash: sha256_hex(&path),
                            mtime_ms: 1000,
                            chunks: vec![DocChunkInput {
                                heading: "Intro".to_string(),
                                chunk_index: 0,
                                content: format!("Concurrent WAL test content {w} {i}"),
                                content_hash: sha256_hex("chunk"),
                            }],
                            links: vec![],
                        })
                        .await
                        .unwrap();
                }
            }));
        }

        for _r in 0..16usize {
            let db_clone = db.clone();
            handles.push(tokio::spawn(async move {
                let vault = db_clone.vault();
                for _ in 0..10usize {
                    let _ = vault.count_documents().await.unwrap();
                    let _ = vault
                        .search_chunks("Concurrent".to_string(), None, 5, SearchMode::Fts, false)
                        .await
                        .unwrap();
                }
            }));
        }

        for h in handles {
            h.await.unwrap();
        }

        assert_eq!(db.vault().count_documents().await.unwrap(), 80);
    }

    #[tokio::test]
    async fn fts5_triggers_stay_in_sync_across_upsert_rechunk_rename_and_delete() {
        let db = DbHandle::open_in_memory().unwrap();
        db.ensure_vector_tables(4, "test-model").await.unwrap();
        let vault = db.vault();

        vault
            .upsert_document(UpsertDocumentInput {
                path: "arch/storage.md".to_string(),
                title: "Storage Design".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec!["arch".to_string()],
                ai_excluded: false,
                word_count: 50,
                content_hash: "h1".to_string(),
                mtime_ms: 100,
                chunks: vec![DocChunkInput {
                    heading: "SQLite".to_string(),
                    chunk_index: 0,
                    content: "WAL concurrency and C++ foo:bar 中文检索".to_string(),
                    content_hash: "c1".to_string(),
                }],
                links: vec![DocLinkInput {
                    target_raw: "TargetNote".to_string(),
                    target_path: Some("notes/target.md".to_string()),
                    alias: Some("Target".to_string()),
                }],
            })
            .await
            .unwrap();

        vault
            .upsert_document(UpsertDocumentInput {
                path: "notes/target.md".to_string(),
                title: "Target Note".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec![],
                ai_excluded: false,
                word_count: 20,
                content_hash: "h2".to_string(),
                mtime_ms: 100,
                chunks: vec![DocChunkInput {
                    heading: "Main".to_string(),
                    chunk_index: 0,
                    content: "Referenced target content".to_string(),
                    content_hash: "c2".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        // Embed chunk 1
        let pending = vault.fetch_pending_chunks(10).await.unwrap();
        assert_eq!(pending.len(), 2);
        vault
            .mark_chunks_embedded(vec![(pending[0].chunk_id, vec![1.0, 0.0, 0.0, 0.0])])
            .await
            .unwrap();

        // Dangerous FTS5 queries should never error
        let hits_cpp = vault
            .search_chunks(
                "C++ foo:bar NOT (AND)".to_string(),
                None,
                5,
                SearchMode::Fts,
                false,
            )
            .await
            .unwrap();
        assert!(!hits_cpp.is_empty());

        let hits_zh = vault
            .search_chunks("中文检索".to_string(), None, 5, SearchMode::Fts, false)
            .await
            .unwrap();
        assert_eq!(hits_zh.len(), 1);

        // Re-chunk existing document
        vault
            .upsert_document(UpsertDocumentInput {
                path: "arch/storage.md".to_string(),
                title: "Storage Design v2".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec![],
                ai_excluded: false,
                word_count: 60,
                content_hash: "h1b".to_string(),
                mtime_ms: 200,
                chunks: vec![DocChunkInput {
                    heading: "FTS5".to_string(),
                    chunk_index: 0,
                    content: "Replaced chunk content about indexing".to_string(),
                    content_hash: "c1b".to_string(),
                }],
                links: vec![DocLinkInput {
                    target_raw: "TargetNote".to_string(),
                    target_path: Some("notes/target.md".to_string()),
                    alias: None,
                }],
            })
            .await
            .unwrap();

        assert!(vault
            .search_chunks("WAL".to_string(), None, 5, SearchMode::Fts, false)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            vault
                .search_chunks("indexing".to_string(), None, 5, SearchMode::Fts, false)
                .await
                .unwrap()
                .len(),
            1
        );

        // Rename preserves chunks, backlinks, and FTS5 integrity
        vault
            .rename_document_path(
                "notes/target.md".to_string(),
                "notes/renamed.md".to_string(),
                Some("Renamed Target".to_string()),
            )
            .await
            .unwrap();

        let renamed_detail = vault
            .get_document_detail("notes/renamed.md".to_string())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(renamed_detail.backlinks.len(), 1);
        assert_eq!(renamed_detail.backlinks[0].source_path, "arch/storage.md");

        let graph = vault
            .get_graph(Some("notes/renamed.md".to_string()), 1)
            .await
            .unwrap();
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);

        // Delete document cleans vec_doc_chunks + doc_chunks + FTS5
        assert!(vault
            .delete_document("arch/storage.md".to_string())
            .await
            .unwrap());
        assert!(vault
            .search_chunks("indexing".to_string(), None, 5, SearchMode::Fts, false)
            .await
            .unwrap()
            .is_empty());

        // Verify FTS5 integrity-check passes on all 3 FTS5 tables
        db.write(|conn| {
            conn.execute_batch(
                "INSERT INTO fts_doc_chunks(fts_doc_chunks) VALUES('integrity-check');
                 INSERT INTO fts_persona_memories(fts_persona_memories) VALUES('integrity-check');
                 INSERT INTO fts_screen_activities(fts_screen_activities) VALUES('integrity-check');",
            )
            .map_err(|e| AmbraError::Database(format!("FTS5 integrity check failed: {e}")))
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn hybrid_search_and_dimension_mismatch_rebuild_preserve_text() {
        let db = DbHandle::open_in_memory().unwrap();
        let vault = db.vault();

        vault
            .upsert_document(UpsertDocumentInput {
                path: "notes/rust.md".to_string(),
                title: "Rust Async".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec![],
                ai_excluded: false,
                word_count: 30,
                content_hash: "hr1".to_string(),
                mtime_ms: 100,
                chunks: vec![DocChunkInput {
                    heading: "Tokio".to_string(),
                    chunk_index: 0,
                    content: "Tokio channels power the single DB write actor".to_string(),
                    content_hash: "cr1".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        // Before vec_* tables exist, Hybrid mode gracefully falls back to FTS5
        let fallback_hits = vault
            .search_chunks(
                "Tokio".to_string(),
                Some(vec![1.0, 0.0, 0.0]),
                5,
                SearchMode::Hybrid,
                false,
            )
            .await
            .unwrap();
        assert_eq!(fallback_hits.len(), 1);
        assert_eq!(fallback_hits[0].match_source, MatchSource::Fts);

        // Initialize 3D vectors
        assert!(!db.ensure_vector_tables(3, "model-3d").await.unwrap());
        let pending = vault.fetch_pending_chunks(10).await.unwrap();
        assert_eq!(pending.len(), 1);
        vault
            .mark_chunks_embedded(vec![(pending[0].chunk_id, vec![1.0, 0.0, 0.0])])
            .await
            .unwrap();

        let hybrid_hits = vault
            .search_chunks(
                "Tokio".to_string(),
                Some(vec![0.99, 0.01, 0.0]),
                5,
                SearchMode::Hybrid,
                false,
            )
            .await
            .unwrap();
        assert_eq!(hybrid_hits.len(), 1);
        assert_eq!(hybrid_hits[0].match_source, MatchSource::Hybrid);

        // Dimension mismatch -> drops vec_* tables, resets embedding_status='pending', recreates 4D
        let rebuilt = db.ensure_vector_tables(4, "model-4d").await.unwrap();
        assert!(rebuilt);
        assert_eq!(
            db.get_meta("embedding_dim").await.unwrap().as_deref(),
            Some("4")
        );
        assert_eq!(
            db.get_meta("embedding_model").await.unwrap().as_deref(),
            Some("model-4d")
        );

        // Text chunk preserved & reset to pending
        let pending_after = vault.fetch_pending_chunks(10).await.unwrap();
        assert_eq!(pending_after.len(), 1);
        assert_eq!(pending_after[0].doc_path, "notes/rust.md");
    }

    #[tokio::test]
    async fn memory_tombstones_supersession_and_hybrid_recall() {
        let db = DbHandle::open_in_memory().unwrap();
        db.ensure_vector_tables(3, "embed-v1").await.unwrap();
        let mem = db.memory();

        let m1 = mem
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: PersonaDimension::PrinciplesLessons,
                memory_role: MemoryRole::Boundary,
                title: "Never share private API keys".to_string(),
                content: "Always keep API keys in the OS keyring and redact secrets".to_string(),
                horizon: MemoryHorizon::LongTerm,
                confidence: 0.95,
                weight: 0.9,
                salience: 0.8,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec!["notes/security.md".to_string()],
                tags: vec!["security".to_string()],
                fingerprint: "fp_m1".to_string(),
            })
            .await
            .unwrap();

        let m2 = mem
            .supersede_memory(
                m1.id.clone(),
                NewPersonaMemory {
                    id: None,
                    dimension: PersonaDimension::PrinciplesLessons,
                    memory_role: MemoryRole::Boundary,
                    title: "Keep secrets in keyring and never export".to_string(),
                    content:
                        "API keys and bridge tokens live exclusively in Windows Credential Manager"
                            .to_string(),
                    horizon: MemoryHorizon::LongTerm,
                    confidence: 0.98,
                    weight: 0.95,
                    salience: 0.9,
                    valid_at: None,
                    evolution_prev_id: None,
                    evolution_reason: None,
                    scene_id: None,
                    source_refs: vec!["SPEC.md".to_string()],
                    tags: vec!["security".to_string()],
                    fingerprint: "fp_m2".to_string(),
                },
                "Refined storage location".to_string(),
            )
            .await
            .unwrap();

        let chain = mem.get_evolution_chain(m2.id.clone()).await.unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].id, m1.id);
        assert_eq!(chain[0].status, MemoryStatus::Superseded);
        assert!(chain[0].invalid_at.is_some());
        assert_eq!(chain[1].id, m2.id);

        // Embed m2
        let pending = mem.fetch_pending_memories(10).await.unwrap();
        let m2_pending = pending.iter().find(|p| p.id == m2.id).unwrap();
        mem.mark_memories_embedded(vec![(m2_pending.rowid_key, vec![0.8, 0.2, 0.0])])
            .await
            .unwrap();

        // Active-only recall excludes superseded m1
        let active_recall = mem
            .recall_hybrid("API keys".to_string(), Some(vec![0.8, 0.2, 0.0]), false, 5)
            .await
            .unwrap();
        assert_eq!(active_recall.len(), 1);
        assert_eq!(active_recall[0].memory.id, m2.id);

        // Historical recall includes superseded m1
        let hist_recall = mem
            .recall_hybrid("API keys".to_string(), Some(vec![0.8, 0.2, 0.0]), true, 5)
            .await
            .unwrap();
        assert_eq!(hist_recall.len(), 2);

        // Candidate promotion & rejection + tombstones
        let cand = mem
            .insert_candidate(NewMemoryCandidate {
                id: None,
                dimension: PersonaDimension::IdeasQuestions,
                memory_role: MemoryRole::SelfRole,
                title: "Explore local Ollama".to_string(),
                content: "Try nomic-embed-text locally".to_string(),
                horizon: MemoryHorizon::Phase,
                confidence: 0.78,
                salience: 0.6,
                source_refs: vec!["chat_1".to_string()],
                suppression_hash: "supp_ollama".to_string(),
            })
            .await
            .unwrap();
        let promoted = mem
            .promote_candidate(
                cand.id.clone(),
                Some(CandidateEdits {
                    title: Some("Use local Ollama embeddings".to_string()),
                    ..Default::default()
                }),
                "fp_ollama".to_string(),
            )
            .await
            .unwrap();
        assert_eq!(promoted.title, "Use local Ollama embeddings");

        let cand2 = mem
            .insert_candidate(NewMemoryCandidate {
                id: None,
                dimension: PersonaDimension::PsychologyPatterns,
                memory_role: MemoryRole::SelfRole,
                title: "Reject me".to_string(),
                content: "Noise observation!".to_string(),
                horizon: MemoryHorizon::Session,
                confidence: 0.65,
                salience: 0.3,
                source_refs: vec![],
                suppression_hash: "supp_noise".to_string(),
            })
            .await
            .unwrap();
        mem.reject_candidate(
            cand2.id.clone(),
            normalized_content_hash("Noise observation!"),
        )
        .await
        .unwrap();
        assert_eq!(
            mem.list_candidates(Some(CandidateStatus::Rejected))
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(mem
            .is_tombstoned(
                None,
                Some("supp_noise".to_string()),
                normalized_content_hash("different text")
            )
            .await
            .unwrap());
        assert!(mem
            .is_tombstoned(
                None,
                None,
                normalized_content_hash("  noise   observation ")
            )
            .await
            .unwrap());

        // Forget m2 removes vector row & inserts tombstone
        mem.forget_memory(m2.id.clone(), normalized_content_hash(&m2.content), None)
            .await
            .unwrap();
        assert!(mem
            .is_tombstoned(
                Some("fp_m2".to_string()),
                None,
                normalized_content_hash("other")
            )
            .await
            .unwrap());
        let after_forget = mem
            .recall_hybrid("API keys".to_string(), Some(vec![0.8, 0.2, 0.0]), false, 5)
            .await
            .unwrap();
        assert!(after_forget.is_empty());
    }

    #[tokio::test]
    async fn budget_cap_companion_and_screen_repos_work_cleanly() {
        let db = DbHandle::open_in_memory().unwrap();
        let budget = db.budget();
        let date = "2026-12-12".to_string();

        let s1 = budget
            .try_consume(date.clone(), BudgetBucket::ScreenVlm, 2, 100, 50)
            .await
            .unwrap();
        assert_eq!(s1.calls_used, 1);
        let s2 = budget
            .try_consume(date.clone(), BudgetBucket::ScreenVlm, 2, 120, 60)
            .await
            .unwrap();
        assert_eq!(s2.calls_used, 2);
        assert_eq!(s2.tokens_in, 220);

        let err = budget
            .try_consume(date.clone(), BudgetBucket::ScreenVlm, 2, 10, 10)
            .await
            .unwrap_err();
        assert_eq!(err, AmbraError::BudgetExceeded("screen_vlm".to_string()));

        // Companion state, open loops, sessions, messages
        let comp = db.companion();
        let updated = comp
            .update_state(CompanionStateUpdate {
                relation_mode: Some(RelationMode::Companion),
                mood_valence: Some(0.55),
                mood_label: Some("warm".to_string()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(updated.relation_mode, RelationMode::Companion);

        let ol = comp
            .create_open_loop(NewOpenLoop {
                id: None,
                topic: "Release prep".to_string(),
                detail: "Check NSIS build".to_string(),
                emotional_weight: 0.7,
                due_after: "2026-12-12T10:00:00Z".to_string(),
                expires_at: "2026-12-15T10:00:00Z".to_string(),
                source_ref: None,
            })
            .await
            .unwrap();
        assert!(comp
            .update_open_loop_status(ol.id.clone(), OpenLoopStatus::Resolved)
            .await
            .unwrap());

        let sess = comp
            .create_session("Daily Reflection".to_string(), ChatSessionMode::Companion)
            .await
            .unwrap();
        let msg = comp
            .append_message(NewChatMessage {
                id: None,
                session_id: sess.id.clone(),
                role: "assistant".to_string(),
                bubbles: vec![
                    "Take a breath.".to_string(),
                    "Ready when you are.".to_string(),
                ],
                inner_thought: Some("Checking pacing".to_string()),
                citations: vec!["notes/rust.md".to_string()],
                origin: MessageOrigin::Dialogue,
            })
            .await
            .unwrap();
        assert_eq!(msg.bubbles.len(), 2);
        assert_eq!(comp.list_messages(sess.id.clone()).await.unwrap().len(), 1);

        // Screen repo merge + focus stats + purge
        let screen = db.screen();
        let b1 = screen
            .merge_or_insert_block(
                NewScreenActivityBlock {
                    id: None,
                    date: date.clone(),
                    start_at: "2026-12-12T09:00:00Z".to_string(),
                    end_at: "2026-12-12T09:15:00Z".to_string(),
                    duration_sec: 900,
                    category: "coding".to_string(),
                    topic: "ambra-db SQLite layer".to_string(),
                    summary: "Implementing DbWriteActor".to_string(),
                    matched_doc_path: Some("arch/storage.md".to_string()),
                    focus_score: 88,
                    stuck_signal: false,
                    stuck_hint: None,
                    apps: vec!["Code.exe".to_string()],
                    keywords: vec!["sqlite".to_string(), "rust".to_string()],
                    analysis_mode: ScreenAnalysisMode::VlmGrid,
                },
                1200,
            )
            .await
            .unwrap();
        let b2 = screen
            .merge_or_insert_block(
                NewScreenActivityBlock {
                    id: None,
                    date: date.clone(),
                    start_at: "2026-12-12T09:16:00Z".to_string(),
                    end_at: "2026-12-12T09:30:00Z".to_string(),
                    duration_sec: 840,
                    category: "coding".to_string(),
                    topic: "ambra-db SQLite tests".to_string(),
                    summary: "Writing concurrency tests".to_string(),
                    matched_doc_path: None,
                    focus_score: 92,
                    stuck_signal: false,
                    stuck_hint: None,
                    apps: vec!["Code.exe".to_string()],
                    keywords: vec!["sqlite".to_string()],
                    analysis_mode: ScreenAnalysisMode::L0TextFallback,
                },
                1200,
            )
            .await
            .unwrap();
        assert_eq!(b1.id, b2.id);
        assert_eq!(b2.merged_batches, 2);
        assert_eq!(b2.duration_sec, 1740);

        let stats = screen
            .recent_focus_stats("2026-12-12T09:10:00Z".to_string())
            .await
            .unwrap();
        assert_eq!(stats.block_count, 1);
        assert!(stats.avg_focus_score >= 88);
        assert!(!stats.any_stuck_signal);

        assert_eq!(screen.purge_date(date.clone()).await.unwrap(), 1);
        assert!(screen.list_by_date(date).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn ai_excluded_docs_and_additional_repo_paths_are_enforced() {
        let db = DbHandle::open_in_memory().unwrap();
        db.ensure_vector_tables(3, "test-3d").await.unwrap();
        let vault = db.vault();
        let mem = db.memory();
        let screen = db.screen();
        let comp = db.companion();

        // ai_excluded document should never enter fetch_pending_chunks and should be hidden when exclude_ai_excluded = true
        vault
            .upsert_document(UpsertDocumentInput {
                path: "private/secret.md".to_string(),
                title: "Secret Note".to_string(),
                frontmatter_json: r#"{"ai_processing":false}"#.to_string(),
                tags: vec!["private".to_string()],
                ai_excluded: true,
                word_count: 15,
                content_hash: "sec1".to_string(),
                mtime_ms: 100,
                chunks: vec![DocChunkInput {
                    heading: "Private".to_string(),
                    chunk_index: 0,
                    content: "Confidential journal entry alpha".to_string(),
                    content_hash: "sec_c1".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        assert!(vault.fetch_pending_chunks(10).await.unwrap().is_empty());
        assert!(vault
            .search_chunks("Confidential".to_string(), None, 5, SearchMode::Fts, true)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            vault
                .search_chunks("Confidential".to_string(), None, 5, SearchMode::Fts, false)
                .await
                .unwrap()
                .len(),
            1
        );

        // Reinforce memory & list_memories filters
        let m = mem
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: PersonaDimension::ProfileRelations,
                memory_role: MemoryRole::SharedBond,
                title: "Morning coffee ritual".to_string(),
                content: "Enjoys pour-over coffee before deep coding".to_string(),
                horizon: MemoryHorizon::LongTerm,
                confidence: 0.9,
                weight: 0.7,
                salience: 0.5,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec!["daily/1.md".to_string()],
                tags: vec!["habit".to_string()],
                fingerprint: "fp_coffee".to_string(),
            })
            .await
            .unwrap();
        let reinforced = mem
            .reinforce_memory(m.id.clone(), 0.15, 0.2, vec!["daily/2.md".to_string()])
            .await
            .unwrap();
        assert!((reinforced.weight - 0.85).abs() < 1e-6);
        assert_eq!(reinforced.source_refs.len(), 2);

        let listed = mem
            .list_memories(
                Some(PersonaDimension::ProfileRelations),
                Some(MemoryStatus::Active),
                Some(MemoryRole::SharedBond),
                Some("coffee".to_string()),
            )
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);

        mem.upsert_core_block(
            "user_profile".to_string(),
            "Systems engineer building Ambra".to_string(),
            Some(2000),
        )
        .await
        .unwrap();
        let blocks = mem.get_core_blocks().await.unwrap();
        let profile = blocks.iter().find(|b| b.slot == "user_profile").unwrap();
        assert_eq!(profile.max_chars, 2000);
        assert_eq!(profile.content, "Systems engineer building Ambra");

        // Screen block embedding + FTS + delete_block cleans vec_screen_activities
        let blk = screen
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T10:00:00Z".to_string(),
                end_at: "2026-12-12T10:15:00Z".to_string(),
                duration_sec: 900,
                category: "research".to_string(),
                topic: "sqlite-vec cosine".to_string(),
                summary: "Reading vec0 documentation".to_string(),
                matched_doc_path: None,
                focus_score: 80,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["msedge.exe".to_string()],
                keywords: vec!["vec0".to_string()],
                analysis_mode: ScreenAnalysisMode::VlmGrid,
            })
            .await
            .unwrap();

        let pending_scr = screen.fetch_pending_blocks(10).await.unwrap();
        assert_eq!(pending_scr.len(), 1);
        screen
            .mark_blocks_embedded(vec![(pending_scr[0].rowid_key, vec![0.0, 1.0, 0.0])])
            .await
            .unwrap();
        assert_eq!(
            screen
                .search_blocks_fts("sqlite-vec".to_string(), 5)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(screen.delete_block(blk.id.clone()).await.unwrap());
        assert!(screen
            .search_blocks_fts("sqlite-vec".to_string(), 5)
            .await
            .unwrap()
            .is_empty());

        // Companion session rename/delete
        let sess = comp
            .create_session("Temp".to_string(), ChatSessionMode::Roundtable)
            .await
            .unwrap();
        assert!(comp
            .rename_session(sess.id.clone(), "Inner Council".to_string())
            .await
            .unwrap());
        assert_eq!(
            comp.get_session(sess.id.clone())
                .await
                .unwrap()
                .unwrap()
                .title,
            "Inner Council"
        );
        assert!(comp.delete_session(sess.id).await.unwrap());
    }

    #[tokio::test]
    async fn fts5_quotes_cjk_and_vec0_dimension_switch_across_all_tables() {
        let db = DbHandle::open_in_memory().unwrap();
        let vault = db.vault();
        let mem = db.memory();
        let screen = db.screen();

        vault
            .upsert_document(UpsertDocumentInput {
                path: "notes/quotes.md".to_string(),
                title: "Quoted CJK".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec![],
                ai_excluded: false,
                word_count: 10,
                content_hash: "hq1".to_string(),
                mtime_ms: 10,
                chunks: vec![DocChunkInput {
                    heading: "Syntax".to_string(),
                    chunk_index: 0,
                    content: "C++ foo:bar \"quoted\" 中文测试".to_string(),
                    content_hash: "cq1".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        let m = mem
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: PersonaDimension::IdeasQuestions,
                memory_role: MemoryRole::SelfRole,
                title: "Vector switch".to_string(),
                content: "Switch vec0 from 3D to 5D cleanly".to_string(),
                horizon: MemoryHorizon::Phase,
                confidence: 0.9,
                weight: 0.8,
                salience: 0.7,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec![],
                tags: vec![],
                fingerprint: "fp_vec_switch".to_string(),
            })
            .await
            .unwrap();

        let _blk = screen
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T10:00:00Z".to_string(),
                end_at: "2026-12-12T10:15:00Z".to_string(),
                duration_sec: 900,
                category: "coding".to_string(),
                topic: "Vector table".to_string(),
                summary: "Testing vec0 dimension switch".to_string(),
                matched_doc_path: None,
                focus_score: 80,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Code.exe".to_string()],
                keywords: vec!["vec0".to_string()],
                analysis_mode: ScreenAnalysisMode::L0TextFallback,
            })
            .await
            .unwrap();

        // Populate 3D across all 3 vec0 tables
        assert!(!db.ensure_vector_tables(3, "m-3d").await.unwrap());
        let dc = vault.fetch_pending_chunks(10).await.unwrap();
        let pm = mem.fetch_pending_memories(10).await.unwrap();
        let sb = screen.fetch_pending_blocks(10).await.unwrap();
        vault
            .mark_chunks_embedded(vec![(dc[0].chunk_id, vec![1.0, 0.0, 0.0])])
            .await
            .unwrap();
        mem.mark_memories_embedded(vec![(pm[0].rowid_key, vec![1.0, 0.0, 0.0])])
            .await
            .unwrap();
        screen
            .mark_blocks_embedded(vec![(sb[0].rowid_key, vec![1.0, 0.0, 0.0])])
            .await
            .unwrap();

        // Switch to 5D -> resets all 3 tables to pending
        assert!(db.ensure_vector_tables(5, "m-5d").await.unwrap());
        assert_eq!(vault.fetch_pending_chunks(10).await.unwrap().len(), 1);
        assert_eq!(mem.fetch_pending_memories(10).await.unwrap().len(), 1);
        assert_eq!(screen.fetch_pending_blocks(10).await.unwrap().len(), 1);

        // Quotes + C++ + foo:bar + CJK query works cleanly
        let hits = vault
            .search_chunks(
                "C++ foo:bar \"quoted\" 中文测试".to_string(),
                None,
                5,
                SearchMode::Fts,
                false,
            )
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);

        let _ = m;
    }
}
