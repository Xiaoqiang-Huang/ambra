pub mod consolidation;
pub mod importer;
pub mod overview;
pub mod recall;

pub use consolidation::{
    compute_fingerprint, compute_suppression_hash, extract_facts_deterministic,
    normalize_for_tombstone, normalized_content_hash, ConsolidationInput, ConsolidationOutcome,
    ConsolidationPipeline, ExtractedCandidateFact,
};
pub use importer::import_legacy_vault;
pub use overview::{
    build_mental_model_dto, export_self_overview_md, render_self_overview_markdown,
    DEFAULT_SELF_OVERVIEW_PATH, LIFEOS_SELF_OVERVIEW_PATH, READ_ONLY_MIRROR_MARKER,
};
pub use recall::{
    embed_pending_memories_batch, embed_query_and_sync_memories, format_recalled_memory_annotation,
    has_historical_intent, recall_hybrid_with_client, recall_hybrid_with_vector, MemoryEngine,
};

pub use ambra_db::repos::memory_repo::RecalledMemory;

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::dto::{
        CandidateEdits, MemoryHorizon, MemoryRole, MemoryStatus, PersonaDimension,
    };
    use ambra_core::{AiProviderKind, AiSlotConfig};
    use ambra_db::repos::memory_repo::NewPersonaMemory;
    use ambra_db::DbHandle;
    use ambra_vault::VaultEngine;
    use tempfile::tempdir;

    fn enabled_embed_slot(model: &str) -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: model.to_string(),
            enabled: true,
        }
    }

    fn enabled_chat_slot(model: &str) -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Openai,
            base_url: "https://api.example.invalid/v1".to_string(),
            model: model.to_string(),
            enabled: true,
        }
    }

    #[test]
    fn memory_engine_exposes_five_canonical_dimensions_and_normalization() {
        assert_eq!(
            MemoryEngine::<MockAiClient>::supported_dimensions().len(),
            5
        );
        assert_eq!(
            MemoryEngine::<MockAiClient>::normalize_for_tombstone("  Hello,   World! "),
            "hello world"
        );
        assert!(has_historical_intent("我以前住在哪个城市？"));
        assert!(has_historical_intent("What did I used to prefer?"));
        assert!(!has_historical_intent("What is my favorite tea?"));
    }

    #[tokio::test]
    async fn hybrid_recall_ranks_boundary_boost_handles_historical_and_fts_fallback() {
        let db = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::with_embedding_dim(32);

        let m_normal = db
            .memory()
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: PersonaDimension::ProfileRelations,
                memory_role: MemoryRole::SelfRole,
                title: "Coffee routine".to_string(),
                content: "Usually drinks coffee during morning architecture review".to_string(),
                horizon: MemoryHorizon::LongTerm,
                confidence: 0.9,
                weight: 0.7,
                salience: 0.6,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec!["notes/morning.md".to_string()],
                tags: vec!["routine".to_string()],
                fingerprint: compute_fingerprint(
                    PersonaDimension::ProfileRelations,
                    "Coffee routine",
                    "Usually drinks coffee during morning architecture review",
                ),
            })
            .await
            .unwrap();

        let m_boundary = db
            .memory()
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: PersonaDimension::PrinciplesLessons,
                memory_role: MemoryRole::Boundary,
                title: "Morning coffee boundary".to_string(),
                content: "Never drink coffee after 16:00 because of sleep red line".to_string(),
                horizon: MemoryHorizon::LongTerm,
                confidence: 0.95,
                weight: 0.9,
                salience: 0.85,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec!["notes/sleep.md".to_string()],
                tags: vec!["boundary".to_string()],
                fingerprint: compute_fingerprint(
                    PersonaDimension::PrinciplesLessons,
                    "Morning coffee boundary",
                    "Never drink coffee after 16:00 because of sleep red line",
                ),
            })
            .await
            .unwrap();

        // Supersede m_normal so we can test historical vs current recall.
        let m_superseded_next = db
            .memory()
            .supersede_memory(
                m_normal.id.clone(),
                NewPersonaMemory {
                    id: None,
                    dimension: PersonaDimension::ProfileRelations,
                    memory_role: MemoryRole::SelfRole,
                    title: "Tea routine".to_string(),
                    content: "Switched from coffee to oolong tea during morning review".to_string(),
                    horizon: MemoryHorizon::LongTerm,
                    confidence: 0.92,
                    weight: 0.8,
                    salience: 0.7,
                    valid_at: None,
                    evolution_prev_id: None,
                    evolution_reason: None,
                    scene_id: None,
                    source_refs: vec!["notes/tea.md".to_string()],
                    tags: vec!["routine".to_string()],
                    fingerprint: compute_fingerprint(
                        PersonaDimension::ProfileRelations,
                        "Tea routine",
                        "Switched from coffee to oolong tea during morning review",
                    ),
                },
                "Switched beverage".to_string(),
            )
            .await
            .unwrap();

        // 1. Offline / unconfigured embedding -> clean FTS5 fallback
        let engine_offline = MemoryEngine::new(db.clone(), mock_ai.clone());
        let fts_hits = engine_offline
            .recall_hybrid("coffee", 5, None)
            .await
            .unwrap();
        assert_eq!(fts_hits.len(), 2);
        // Boundary memory gets +0.35 boost and ranks #1
        assert_eq!(fts_hits[0].memory.id, m_boundary.id);
        assert_eq!(fts_hits[1].memory.id, m_superseded_next.id);
        assert_eq!(mock_ai.call_counts().embed_calls, 0);

        // Verify recall stats incremented via DbWriteActor
        let reloaded_boundary = db
            .memory()
            .get_memory(m_boundary.id.clone())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reloaded_boundary.recall_count, 1);
        assert!(reloaded_boundary.last_recalled_at.is_some());

        // 2. Historical intent keyword relaxes invalid_at filter to include m_normal
        let hist_hits = engine_offline
            .recall_hybrid("以前 coffee", 5, None)
            .await
            .unwrap();
        assert_eq!(hist_hits.len(), 3);
        let hist_old = hist_hits
            .iter()
            .find(|h| h.memory.id == m_normal.id)
            .unwrap();
        assert_eq!(hist_old.memory.status, MemoryStatus::Superseded);
        assert!(hist_old.memory.invalid_at.is_some());
        assert!(format_recalled_memory_annotation(hist_old).contains("superseded"));

        // 3. Enabled embedding triggers pending memory embedding + dimension-mismatch rebuild
        let engine_vec = MemoryEngine::new(db.clone(), mock_ai.clone())
            .with_embedding_slot(enabled_embed_slot("nomic-embed-32"), None)
            .with_daily_embedding_limit(500);

        let vec_hits = engine_vec
            .recall_hybrid("coffee", 5, Some(false))
            .await
            .unwrap();
        assert_eq!(vec_hits.len(), 2);
        assert_eq!(vec_hits[0].memory.id, m_boundary.id);
        assert_eq!(
            db.get_meta("embedding_dim").await.unwrap().as_deref(),
            Some("32")
        );

        // Change embedding dimension -> rebuilds vec_* tables & re-embeds pending memories
        mock_ai.set_embedding_dim(48);
        let engine_vec_48 = MemoryEngine::new(db.clone(), mock_ai.clone())
            .with_embedding_slot(enabled_embed_slot("nomic-embed-48"), None);
        let vec_hits_48 = engine_vec_48
            .recall_hybrid("coffee", 5, Some(false))
            .await
            .unwrap();
        assert_eq!(vec_hits_48.len(), 2);
        assert_eq!(
            db.get_meta("embedding_dim").await.unwrap().as_deref(),
            Some("48")
        );
    }

    #[tokio::test]
    async fn consolidation_enforces_l2_psychology_supersession_and_tombstones() {
        let db = DbHandle::open_in_memory().unwrap();
        let pipeline = ConsolidationPipeline::new(db.clone());
        let mock_ai = MockAiClient::new();
        let chat_slot = enabled_chat_slot("gpt-4o-mini");

        // 1. Mock AI extracts high-confidence fact + 05-psychology-patterns item + low-confidence item
        mock_ai.enqueue_reply(
            serde_json::json!({
                "facts": [
                    {
                        "dimension": "01-profile-relations",
                        "memoryRole": "self",
                        "title": "Primary city",
                        "content": "Lives in Hangzhou and works on local-first Rust tools",
                        "horizon": "long-term",
                        "confidence": 0.94,
                        "salience": 0.85,
                        "tags": ["location"]
                    },
                    {
                        "dimension": "05-psychology-patterns",
                        "memoryRole": "self",
                        "title": "Late-night perfectionism",
                        "content": "Tends to over-polish architecture late at night under stress",
                        "horizon": "long-term",
                        "confidence": 0.98,
                        "salience": 0.80
                    },
                    {
                        "dimension": "04-ideas-questions",
                        "memoryRole": "self",
                        "title": "Tentative weekend plan",
                        "content": "Might explore graph clustering visualization next month",
                        "horizon": "phase",
                        "confidence": 0.72,
                        "salience": 0.50
                    }
                ]
            })
            .to_string(),
        );

        let out1 = pipeline
            .consolidate(
                ConsolidationInput {
                    text: "Session reflection".to_string(),
                    source_ref: "chat_1".to_string(),
                    allow_auto_promote: true,
                },
                Some((&mock_ai, &chat_slot, Some("token"))),
                None,
            )
            .await
            .unwrap();

        assert_eq!(out1.added.len(), 1);
        let initial_scene_id = out1.added[0].scene_id.clone();
        assert!(initial_scene_id.is_some());
        assert_eq!(out1.staged_candidates.len(), 2);
        assert!(out1
            .staged_candidates
            .iter()
            .any(|c| c.dimension == PersonaDimension::PsychologyPatterns));
        assert!(out1.staged_candidates.iter().any(|c| c.confidence < 0.85));

        // 2. Supersession chain via AI SUPERSEDE hint
        mock_ai.enqueue_reply(
            serde_json::json!({
                "facts": [
                    {
                        "dimension": "01-profile-relations",
                        "memoryRole": "self",
                        "title": "Primary city",
                        "content": "Moved to Shanghai and now works on local-first Rust tools",
                        "horizon": "long-term",
                        "confidence": 0.96,
                        "salience": 0.90,
                        "actionHint": "SUPERSEDE",
                        "evolutionReason": "Relocated city"
                    }
                ]
            })
            .to_string(),
        );

        let out2 = pipeline
            .consolidate(
                ConsolidationInput {
                    text: "I moved to Shanghai".to_string(),
                    source_ref: "chat_2".to_string(),
                    allow_auto_promote: true,
                },
                Some((&mock_ai, &chat_slot, Some("token"))),
                None,
            )
            .await
            .unwrap();

        assert_eq!(out2.superseded.len(), 1);
        let chain = db
            .memory()
            .get_evolution_chain(out2.superseded[0].id.clone())
            .await
            .unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].status, MemoryStatus::Superseded);
        assert!(chain[0].invalid_at.is_some());
        assert!(chain[0].expired_at.is_some());
        assert_eq!(
            chain[1].evolution_prev_id.as_deref(),
            Some(chain[0].id.as_str())
        );
        assert_eq!(out2.superseded[0].scene_id, initial_scene_id);
        let scenes = db
            .memory()
            .list_scenes(Some(PersonaDimension::ProfileRelations))
            .await
            .unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[0].member_count, 2);

        // 3. Rejecting a candidate writes tombstone and blocks resurrection even with punctuation changes
        let psych_cand = out1
            .staged_candidates
            .iter()
            .find(|c| c.dimension == PersonaDimension::PsychologyPatterns)
            .unwrap();
        pipeline.reject_candidate(&psych_cand.id).await.unwrap();

        mock_ai.enqueue_reply(
            serde_json::json!({
                "facts": [
                    {
                        "dimension": "05-psychology-patterns",
                        "memoryRole": "self",
                        "title": "Late-night perfectionism",
                        "content": "  tends to OVER-POLISH architecture late at night under stress!! ",
                        "horizon": "long-term",
                        "confidence": 0.98,
                        "salience": 0.80
                    }
                ]
            })
            .to_string(),
        );
        let out3 = pipeline
            .consolidate(
                ConsolidationInput {
                    text: "Repeated reflection".to_string(),
                    source_ref: "chat_3".to_string(),
                    allow_auto_promote: true,
                },
                Some((&mock_ai, &chat_slot, Some("token"))),
                None,
            )
            .await
            .unwrap();
        assert_eq!(out3.dropped_tombstoned, 1);
        assert!(out3.staged_candidates.is_empty());

        // 4. Promoting remaining candidate & forgetting active memory blocks fingerprint + normalized hash
        let idea_cand = out1
            .staged_candidates
            .iter()
            .find(|c| c.dimension == PersonaDimension::IdeasQuestions)
            .unwrap();
        let promoted = pipeline
            .promote_candidate(
                &idea_cand.id,
                Some(CandidateEdits {
                    title: Some("Graph clustering idea".to_string()),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
        assert_eq!(promoted.title, "Graph clustering idea");

        pipeline
            .forget_memory(&out2.superseded[0].id)
            .await
            .unwrap();
        let forgotten_row = db
            .memory()
            .get_memory(out2.superseded[0].id.clone())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(forgotten_row.status, MemoryStatus::Forgotten);

        // Attempting to re-add forgotten memory is dropped by tombstone
        mock_ai.enqueue_reply(
            serde_json::json!({
                "facts": [
                    {
                        "dimension": "01-profile-relations",
                        "memoryRole": "self",
                        "title": "Primary city",
                        "content": "Moved to Shanghai and now works on local-first Rust tools",
                        "horizon": "long-term",
                        "confidence": 0.96,
                        "salience": 0.90
                    }
                ]
            })
            .to_string(),
        );
        let out4 = pipeline
            .consolidate(
                ConsolidationInput {
                    text: "Try re-adding forgotten city".to_string(),
                    source_ref: "chat_4".to_string(),
                    allow_auto_promote: true,
                },
                Some((&mock_ai, &chat_slot, Some("token"))),
                None,
            )
            .await
            .unwrap();
        assert_eq!(out4.dropped_tombstoned, 1);
        assert!(out4.added.is_empty());
    }

    #[tokio::test]
    async fn export_self_overview_md_writes_read_only_mirror_and_respects_lifeos_dir() {
        let tmp = tempdir().unwrap();
        let vault_dir = tmp.path().join("Vault");
        std::fs::create_dir_all(vault_dir.join("LifeOS")).unwrap();

        let vault = VaultEngine::new(vault_dir.clone()).unwrap();
        let db = DbHandle::open_in_memory().unwrap();
        let mem = db.memory();

        mem.upsert_core_block(
            "persona_identity".to_string(),
            "Candid local-first twin".to_string(),
            Some(1500),
        )
        .await
        .unwrap();
        mem.insert_memory(NewPersonaMemory {
            id: None,
            dimension: PersonaDimension::PrinciplesLessons,
            memory_role: MemoryRole::Boundary,
            title: "Never export API keys".to_string(),
            content: "Keep API keys solely in OS credential store".to_string(),
            horizon: MemoryHorizon::LongTerm,
            confidence: 0.99,
            weight: 0.95,
            salience: 0.9,
            valid_at: None,
            evolution_prev_id: None,
            evolution_reason: None,
            scene_id: None,
            source_refs: vec![],
            tags: vec![],
            fingerprint: "fp_overview_1".to_string(),
        })
        .await
        .unwrap();

        let receipt = export_self_overview_md(&vault, &mem, DEFAULT_SELF_OVERVIEW_PATH)
            .await
            .unwrap();
        assert_eq!(receipt.exported_path, LIFEOS_SELF_OVERVIEW_PATH);

        let (written, _) = vault.read_raw(&receipt.exported_path).unwrap();
        assert!(written.contains("ai_processing: false"));
        assert!(written.contains("read_only_mirror: true"));
        assert!(written.contains(READ_ONLY_MIRROR_MARKER));
        assert!(written.contains("Candid local-first twin"));
        assert!(written.contains("Never export API keys"));

        let parsed = ambra_vault::parse_document(&receipt.exported_path, &written, 0, &[]);
        assert!(parsed.ai_excluded);
    }

    #[tokio::test]
    async fn import_legacy_vault_skips_ai_excluded_and_extracts_l2_offline_and_mock_ai() {
        let tmp = tempdir().unwrap();
        let legacy_dir = tmp.path().join("LegacyLifeOS");
        let active_dir = tmp.path().join("ActiveAmbra");
        std::fs::create_dir_all(legacy_dir.join("日记2026")).unwrap();
        std::fs::create_dir_all(legacy_dir.join("Private")).unwrap();
        std::fs::create_dir_all(legacy_dir.join(".obsidian")).unwrap();
        std::fs::create_dir_all(&active_dir).unwrap();

        std::fs::write(legacy_dir.join(".obsidian/app.json"), "{}").unwrap();
        std::fs::write(
            legacy_dir.join("日记2026/2026-12-10.md"),
            "# 2026-12-10\n- 我永远不熬夜超过凌晨一点，这是睡眠红线\n- 今天完成了 SQLite FTS5 的集成测试\n",
        )
        .unwrap();
        std::fs::write(
            legacy_dir.join("Private/SecretDiary.md"),
            "---\nai_processing: false\n---\nTop secret private thought that must never be imported.\n",
        )
        .unwrap();
        std::fs::write(
            legacy_dir.join("Notes.md"),
            "# Idea\n- 如果把知识图谱和时间线结合会很有趣？\n",
        )
        .unwrap();

        let vault = VaultEngine::new(active_dir.clone()).unwrap();
        let db = DbHandle::open_in_memory().unwrap();

        // Offline deterministic extraction
        let receipt = import_legacy_vault(&legacy_dir, &vault, &db, None)
            .await
            .unwrap();
        assert_eq!(receipt.imported_docs, 2);
        assert_eq!(receipt.skipped_count, 1);
        assert!(receipt.extracted_candidates >= 3);

        // Secret note must not exist in active vault or candidates
        assert!(!active_dir.join("Imported/Private/SecretDiary.md").exists());
        let candidates = db
            .memory()
            .list_candidates(Some(ambra_core::dto::CandidateStatus::Pending))
            .await
            .unwrap();
        assert!(!candidates.is_empty());
        assert!(candidates
            .iter()
            .all(|c| !c.content.contains("Top secret private thought")));
        assert!(candidates
            .iter()
            .any(|c| c.memory_role == MemoryRole::Boundary));

        // Mock-AI extraction mode on a second vault
        let active_dir_ai = tmp.path().join("ActiveAmbraAi");
        std::fs::create_dir_all(&active_dir_ai).unwrap();
        let vault_ai = VaultEngine::new(active_dir_ai).unwrap();
        let db_ai = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::new();
        let slot = enabled_chat_slot("qwen2.5:7b");

        mock_ai.enqueue_reply(
            serde_json::json!({
                "facts": [{
                    "dimension": "03-principles-lessons",
                    "memoryRole": "boundary",
                    "title": "Sleep red line",
                    "content": "Never stay up past 1am",
                    "horizon": "long-term",
                    "confidence": 0.95,
                    "salience": 0.9
                }]
            })
            .to_string(),
        );
        mock_ai.enqueue_reply(
            serde_json::json!({
                "facts": [{
                    "dimension": "04-ideas-questions",
                    "memoryRole": "self",
                    "title": "Graph timeline fusion",
                    "content": "Combine knowledge graph with daily timeline",
                    "horizon": "phase",
                    "confidence": 0.88,
                    "salience": 0.7
                }]
            })
            .to_string(),
        );

        let receipt_ai = import_legacy_vault(
            &legacy_dir,
            &vault_ai,
            &db_ai,
            Some((&mock_ai, &slot, None)),
        )
        .await
        .unwrap();
        assert_eq!(receipt_ai.imported_docs, 2);
        assert_eq!(receipt_ai.skipped_count, 1);
        assert_eq!(receipt_ai.extracted_candidates, 2);
    }
}
