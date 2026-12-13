use std::fmt::Write as _;

use ambra_ai::{AiClient, AiSlotKind, ChatCompletionRequest, ChatMessageInput};
use ambra_core::dto::{BudgetBucket, MemoryStatus};
use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError, AppConfig};
use ambra_db::DbHandle;
use ambra_memory::{ConsolidationInput, ConsolidationPipeline};
use chrono::{DateTime, Local, NaiveTime, Timelike, Utc};
use serde::{Deserialize, Serialize};

const MENTAL_MODEL_DIGEST_SLOT: &str = "mental_model_digest";
const DEFAULT_DIGEST_MAX_CHARS: usize = 1500;
pub const IDLE_CONSOLIDATION_MINUTES: i64 = 10;
const LAST_IDLE_CONSOLIDATION_KEY: &str = "last_idle_consolidation_at";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IdleConsolidationOutcome {
    pub ran: bool,
    pub candidates_created: usize,
    pub reason: String,
}

pub struct IdleConsolidationEngine;

impl IdleConsolidationEngine {
    pub async fn run_if_due(
        db: &DbHandle,
        config: &AppConfig,
        ai_client: &dyn AiClient,
        background_api_key: Option<&str>,
        chat_api_key: Option<&str>,
        embedding_api_key: Option<&str>,
    ) -> Result<IdleConsolidationOutcome, AmbraError> {
        Self::run_at(
            db,
            config,
            ai_client,
            background_api_key,
            chat_api_key,
            embedding_api_key,
            Utc::now(),
        )
        .await
    }

    pub async fn run_at(
        db: &DbHandle,
        config: &AppConfig,
        ai_client: &dyn AiClient,
        background_api_key: Option<&str>,
        chat_api_key: Option<&str>,
        embedding_api_key: Option<&str>,
        now_utc: DateTime<Utc>,
    ) -> Result<IdleConsolidationOutcome, AmbraError> {
        let state = db.companion().get_state().await?;
        let Some(last_interaction_raw) = state.last_user_interaction_at.as_deref() else {
            return Ok(IdleConsolidationOutcome {
                ran: false,
                candidates_created: 0,
                reason: "no_interaction".to_string(),
            });
        };
        let Ok(last_interaction) = DateTime::parse_from_rfc3339(last_interaction_raw) else {
            return Ok(IdleConsolidationOutcome {
                ran: false,
                candidates_created: 0,
                reason: "invalid_timestamp".to_string(),
            });
        };
        let idle_secs = (now_utc - last_interaction.with_timezone(&Utc)).num_seconds();
        if idle_secs < IDLE_CONSOLIDATION_MINUTES * 60 {
            return Ok(IdleConsolidationOutcome {
                ran: false,
                candidates_created: 0,
                reason: "active_dialogue".to_string(),
            });
        }

        let last_consolidated = db.get_meta(LAST_IDLE_CONSOLIDATION_KEY).await?;
        if last_consolidated.as_deref() == Some(last_interaction_raw) {
            return Ok(IdleConsolidationOutcome {
                ran: false,
                candidates_created: 0,
                reason: "already_consolidated".to_string(),
            });
        }

        let since = last_consolidated.unwrap_or_default();
        let (snippets, last_processed_ts, hit_limit) = collect_chats_since(db, &since).await?;
        if snippets.is_empty() {
            db.set_meta(LAST_IDLE_CONSOLIDATION_KEY, last_interaction_raw)
                .await?;
            return Ok(IdleConsolidationOutcome {
                ran: false,
                candidates_created: 0,
                reason: "no_new_messages".to_string(),
            });
        }

        let corpus = format_rumination_corpus(&[], &snippets, &[]);
        let extraction_ai = select_extraction_slot(config, background_api_key, chat_api_key)
            .map(|(slot, key)| (ai_client, slot, key));
        let embedding_ai = if slot_is_usable(&config.ai_slots.embedding) {
            Some((ai_client, &config.ai_slots.embedding, embedding_api_key))
        } else {
            None
        };

        let pipeline = ConsolidationPipeline::new(db.clone());
        let outcome = pipeline
            .consolidate(
                ConsolidationInput {
                    text: corpus,
                    source_ref: format!("idle-dialogue:{}", now_utc.format("%Y-%m-%d")),
                    allow_auto_promote: false,
                },
                extraction_ai,
                embedding_ai,
            )
            .await?;

        // Advance cursor only through the processed batch if we hit the per-cycle limit,
        // so large backlogs are never silently skipped.
        let next_cursor = if hit_limit {
            last_processed_ts.as_deref().unwrap_or(last_interaction_raw)
        } else {
            last_interaction_raw
        };
        db.set_meta(LAST_IDLE_CONSOLIDATION_KEY, next_cursor)
            .await?;
        Ok(IdleConsolidationOutcome {
            ran: true,
            candidates_created: outcome.staged_candidates.len(),
            reason: "completed".to_string(),
        })
    }
}

const IDLE_CHAT_BATCH_LIMIT: usize = 100;

async fn collect_chats_since(
    db: &DbHandle,
    since: &str,
) -> Result<(Vec<ChatSnippet>, Option<String>, bool), AmbraError> {
    let since_owned = since.to_string();
    db.read(move |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT role, bubbles_json, created_at
                 FROM chat_messages
                 WHERE origin != 'proactive'
                   AND (?1 = '' OR created_at > ?1)
                 ORDER BY created_at ASC, rowid ASC
                 LIMIT 100",
            )
            .map_err(|e| AmbraError::Database(format!("Failed preparing idle chat query: {e}")))?;
        let rows = stmt
            .query_map([&since_owned], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| AmbraError::Database(format!("Failed querying idle chats: {e}")))?;

        let mut out = Vec::new();
        let mut last_ts: Option<String> = None;
        let mut row_count = 0usize;
        for row in rows {
            let (role, bubbles_json, created_at) =
                row.map_err(|e| AmbraError::Database(format!("Failed reading idle chat: {e}")))?;
            row_count += 1;
            last_ts = Some(created_at);
            let bubbles: Vec<String> = serde_json::from_str(&bubbles_json).unwrap_or_default();
            let text = bubbles.join(" ").trim().to_string();
            if !text.is_empty() {
                out.push(ChatSnippet { role, text });
            }
        }
        Ok((out, last_ts, row_count >= IDLE_CHAT_BATCH_LIMIT))
    })
    .await
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuminationOutcome {
    pub ran: bool,
    pub candidates_created: usize,
    pub digest_updated: bool,
    pub reason: String,
}

pub struct NightRuminationEngine;

impl NightRuminationEngine {
    pub async fn run_if_due(
        db: &DbHandle,
        config: &AppConfig,
        ai_client: &dyn AiClient,
        background_api_key: Option<&str>,
        chat_api_key: Option<&str>,
        embedding_api_key: Option<&str>,
        force: bool,
    ) -> Result<RuminationOutcome, AmbraError> {
        let now_local_dt = Local::now();
        let now_utc = Utc::now();
        let today_local = now_local_dt.format("%Y-%m-%d").to_string();
        Self::run_at(
            db,
            config,
            ai_client,
            background_api_key,
            chat_api_key,
            embedding_api_key,
            now_utc,
            now_local_dt.time(),
            &today_local,
            force,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn run_at(
        db: &DbHandle,
        config: &AppConfig,
        ai_client: &dyn AiClient,
        background_api_key: Option<&str>,
        chat_api_key: Option<&str>,
        embedding_api_key: Option<&str>,
        now_utc: DateTime<Utc>,
        now_local: NaiveTime,
        today_local: &str,
        force: bool,
    ) -> Result<RuminationOutcome, AmbraError> {
        // 1. Idempotency check via app_meta['last_rumination_date']
        let last_rumination_date = db.get_meta("last_rumination_date").await?;
        if last_rumination_date.as_deref() == Some(today_local) {
            return Ok(RuminationOutcome {
                ran: false,
                candidates_created: 0,
                digest_updated: false,
                reason: "already_ran_today".to_string(),
            });
        }

        // 2. Scheduled hour check (allow catch-up if at least 2 calendar days elapsed since last run)
        let missed_previous_day = last_rumination_date
            .as_deref()
            .and_then(|prev| chrono::NaiveDate::parse_from_str(prev, "%Y-%m-%d").ok())
            .zip(chrono::NaiveDate::parse_from_str(today_local, "%Y-%m-%d").ok())
            .is_some_and(|(prev_d, today_d)| (today_d - prev_d).num_days() >= 2);

        if !force
            && !missed_previous_day
            && now_local.hour() < u32::from(config.companion.night_rumination_hour)
        {
            return Ok(RuminationOutcome {
                ran: false,
                candidates_created: 0,
                digest_updated: false,
                reason: "before_scheduled_hour".to_string(),
            });
        }

        // 3. Budget gate
        if config.budgets.daily_rumination_limit == 0 {
            return Ok(RuminationOutcome {
                ran: false,
                candidates_created: 0,
                digest_updated: false,
                reason: "rumination_budget_disabled".to_string(),
            });
        }

        match db
            .budget()
            .try_consume(
                today_local.to_string(),
                BudgetBucket::Rumination,
                config.budgets.daily_rumination_limit,
                0,
                0,
            )
            .await
        {
            Ok(_) => {}
            Err(AmbraError::BudgetExceeded(_)) => {
                return Ok(RuminationOutcome {
                    ran: false,
                    candidates_created: 0,
                    digest_updated: false,
                    reason: "budget_exceeded".to_string(),
                });
            }
            Err(err) => return Err(err),
        }

        // 4. Collect today's safe materials (strictly non-ai_excluded docs, chat messages, screen blocks)
        let today_utc = now_utc.format("%Y-%m-%d").to_string();
        let docs = collect_todays_safe_docs(db, today_local, &today_utc).await?;
        let chats = collect_todays_chat_snippets(db, today_local, &today_utc).await?;
        let screen_blocks = db.screen().list_by_date(today_local.to_string()).await?;

        let reflection_text = format_rumination_corpus(&docs, &chats, &screen_blocks);

        let extraction_ai = select_extraction_slot(config, background_api_key, chat_api_key)
            .map(|(slot, key)| (ai_client, slot, key));
        let embedding_ai = if slot_is_usable(&config.ai_slots.embedding) {
            Some((ai_client, &config.ai_slots.embedding, embedding_api_key))
        } else {
            None
        };

        let mut candidates_created = 0usize;
        if !reflection_text.trim().is_empty() {
            let pipeline = ConsolidationPipeline::new(db.clone());
            let outcome = pipeline
                .consolidate(
                    ConsolidationInput {
                        text: reflection_text.clone(),
                        source_ref: format!("rumination:{today_local}"),
                        allow_auto_promote: false,
                    },
                    extraction_ai,
                    embedding_ai,
                )
                .await?;
            candidates_created = outcome.staged_candidates.len();
        }

        // 5. Update core_memory_blocks['mental_model_digest'] while preserving user life-interview baseline
        let digest = build_mental_model_digest(
            db,
            ai_client,
            config,
            background_api_key,
            chat_api_key,
            today_local,
            &docs,
            &chats,
            &screen_blocks,
            candidates_created,
        )
        .await?;

        let merged_digest = merge_digest_preserving_interview_baseline(db, &digest).await;
        db.memory()
            .upsert_core_block(
                MENTAL_MODEL_DIGEST_SLOT.to_string(),
                merged_digest,
                Some(DEFAULT_DIGEST_MAX_CHARS),
            )
            .await?;

        // 6. Mark today's rumination complete atomically in app_meta
        db.set_meta("last_rumination_date", today_local).await?;

        Ok(RuminationOutcome {
            ran: true,
            candidates_created,
            digest_updated: true,
            reason: "completed".to_string(),
        })
    }
}

const INTERVIEW_BASELINE_MARKER: &str = "[初遇深访基线]";
const RUMINATION_SNAPSHOT_MARKER: &str = "--- 夜间反刍快照 ---";

async fn merge_digest_preserving_interview_baseline(db: &DbHandle, new_digest: &str) -> String {
    let existing = db
        .memory()
        .get_core_blocks()
        .await
        .ok()
        .and_then(|blocks| {
            blocks
                .into_iter()
                .find(|b| b.slot == MENTAL_MODEL_DIGEST_SLOT)
                .map(|b| b.content)
        })
        .unwrap_or_default();

    let baseline = if let Some((head, _)) = existing.split_once(RUMINATION_SNAPSHOT_MARKER) {
        head.trim()
    } else if existing.contains(INTERVIEW_BASELINE_MARKER)
        || existing.starts_with("核心价值：")
        || existing.starts_with("低谷陪伴偏好：")
    {
        existing.trim()
    } else {
        ""
    };

    if baseline.is_empty() {
        new_digest.to_string()
    } else {
        format!("{baseline}\n{RUMINATION_SNAPSHOT_MARKER}\n{new_digest}")
    }
}

#[derive(Debug, Clone)]
struct SafeDocSnippet {
    path: String,
    title: String,
    excerpt: String,
}

#[derive(Debug, Clone)]
struct ChatSnippet {
    role: String,
    text: String,
}

async fn collect_todays_safe_docs(
    db: &DbHandle,
    today_local: &str,
    today_utc: &str,
) -> Result<Vec<SafeDocSnippet>, AmbraError> {
    let local_prefix = format!("{today_local}%");
    let utc_prefix = format!("{today_utc}%");

    db.read(move |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT d.path, d.title,
                        COALESCE((
                            SELECT group_concat(c.content, '\n')
                            FROM (
                                SELECT content
                                FROM doc_chunks
                                WHERE doc_path = d.path
                                ORDER BY chunk_index ASC
                                LIMIT 4
                            ) c
                        ), '') AS excerpt
                 FROM documents d
                 WHERE d.ai_excluded = 0
                   AND (d.indexed_at LIKE ?1 OR d.indexed_at LIKE ?2)
                 ORDER BY d.mtime_ms DESC
                 LIMIT 12",
            )
            .map_err(|e| AmbraError::Database(format!("Failed preparing rumination docs: {e}")))?;

        let rows = stmt
            .query_map([&local_prefix, &utc_prefix], |r| {
                Ok(SafeDocSnippet {
                    path: r.get(0)?,
                    title: r.get(1)?,
                    excerpt: r.get(2)?,
                })
            })
            .map_err(|e| AmbraError::Database(format!("Failed querying rumination docs: {e}")))?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| {
                AmbraError::Database(format!("Failed reading rumination doc: {e}"))
            })?);
        }
        Ok(out)
    })
    .await
}

async fn collect_todays_chat_snippets(
    db: &DbHandle,
    today_local: &str,
    today_utc: &str,
) -> Result<Vec<ChatSnippet>, AmbraError> {
    let local_prefix = format!("{today_local}%");
    let utc_prefix = format!("{today_utc}%");

    db.read(move |conn| {
        let mut stmt = conn
            .prepare(
                "SELECT role, bubbles_json
                 FROM chat_messages
                 WHERE origin != 'proactive'
                   AND (created_at LIKE ?1 OR created_at LIKE ?2)
                 ORDER BY created_at ASC, rowid ASC
                 LIMIT 40",
            )
            .map_err(|e| AmbraError::Database(format!("Failed preparing rumination chats: {e}")))?;

        let rows = stmt
            .query_map([&local_prefix, &utc_prefix], |r| {
                let role: String = r.get(0)?;
                let bubbles_json: String = r.get(1)?;
                Ok((role, bubbles_json))
            })
            .map_err(|e| AmbraError::Database(format!("Failed querying rumination chats: {e}")))?;

        let mut out = Vec::new();
        for row in rows {
            let (role, bubbles_json) = row.map_err(|e| {
                AmbraError::Database(format!("Failed reading rumination chat: {e}"))
            })?;
            let bubbles: Vec<String> = serde_json::from_str(&bubbles_json).unwrap_or_default();
            let text = bubbles.join(" ").trim().to_string();
            if !text.is_empty() {
                out.push(ChatSnippet { role, text });
            }
        }
        Ok(out)
    })
    .await
}

fn format_rumination_corpus(
    docs: &[SafeDocSnippet],
    chats: &[ChatSnippet],
    blocks: &[ambra_core::dto::ScreenActivityBlockDto],
) -> String {
    let mut corpus = String::new();

    if !docs.is_empty() {
        corpus.push_str("# Today's Notes\n");
        for doc in docs {
            let _ = writeln!(corpus, "## {} ({})", doc.title, doc.path);
            let excerpt = doc.excerpt.trim();
            if !excerpt.is_empty() {
                let clipped: String = excerpt.chars().take(600).collect();
                let _ = writeln!(corpus, "{clipped}");
            }
        }
        corpus.push('\n');
    }

    if !chats.is_empty() {
        corpus.push_str("# Today's Conversations\n");
        for chat in chats {
            let clipped: String = chat.text.chars().take(300).collect();
            let _ = writeln!(corpus, "- [{}] {clipped}", chat.role);
        }
        corpus.push('\n');
    }

    if !blocks.is_empty() {
        corpus.push_str("# Today's Screen Activity\n");
        for block in blocks {
            let _ = writeln!(
                corpus,
                "- [{}] {}: {} (focus={}, {}m)",
                block.category,
                block.topic,
                block.summary,
                block.focus_score,
                (block.duration_sec / 60).max(1)
            );
        }
    }

    corpus
}

#[allow(clippy::too_many_arguments)]
async fn build_mental_model_digest(
    db: &DbHandle,
    ai_client: &dyn AiClient,
    config: &AppConfig,
    background_api_key: Option<&str>,
    chat_api_key: Option<&str>,
    today_local: &str,
    docs: &[SafeDocSnippet],
    chats: &[ChatSnippet],
    blocks: &[ambra_core::dto::ScreenActivityBlockDto],
    candidates_created: usize,
) -> Result<String, AmbraError> {
    let active_memories = db
        .memory()
        .list_memories(None, Some(MemoryStatus::Active), None, None)
        .await?;

    if let Some((slot, api_key)) = select_extraction_slot(config, background_api_key, chat_api_key)
    {
        let existing_digest = db
            .memory()
            .get_core_blocks()
            .await?
            .into_iter()
            .find(|b| b.slot == MENTAL_MODEL_DIGEST_SLOT)
            .map(|b| b.content)
            .unwrap_or_default();

        let prompt = format!(
            "Date: {today_local}\nActive memories count: {}\nNew L2 candidates staged today: {candidates_created}\nDocs touched: {}\nChats: {}\nScreen blocks: {}\nPrevious digest:\n{}\n\nWrite a concise (< 900 chars) updated mental model digest summarizing current focus, patterns, and priorities without inventing anything:",
            active_memories.len(),
            docs.iter().map(|d| d.title.as_str()).collect::<Vec<_>>().join(", "),
            chats.len(),
            blocks.iter().map(|b| b.topic.as_str()).collect::<Vec<_>>().join(", "),
            existing_digest.trim()
        );

        let req = ChatCompletionRequest {
            slot: AiSlotKind::Background,
            messages: vec![
                ChatMessageInput::text(
                    "system",
                    "Synthesize a concise, factual mental model digest from today's non-excluded signals.",
                ),
                ChatMessageInput::text("user", prompt),
            ],
            temperature: Some(0.2),
            max_tokens: Some(400),
            json_mode: false,
            tools: Vec::new(),
        };

        if let Ok(resp) = ai_client.complete_chat(slot, api_key, req).await {
            let trimmed = resp.content.trim();
            if !trimmed.is_empty() {
                return Ok(truncate_chars(trimmed, DEFAULT_DIGEST_MAX_CHARS));
            }
        }
    }

    let doc_titles: Vec<&str> = docs.iter().take(5).map(|d| d.title.as_str()).collect();
    let block_topics: Vec<&str> = blocks.iter().take(5).map(|b| b.topic.as_str()).collect();
    let digest = format!(
        "Updated {today_local}: {} active memories, {} new L2 candidates staged; notes=[{}]; chats={}; activity=[{}].",
        active_memories.len(),
        candidates_created,
        doc_titles.join(", "),
        chats.len(),
        block_topics.join(", ")
    );
    Ok(truncate_chars(&digest, DEFAULT_DIGEST_MAX_CHARS))
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn slot_is_usable(slot: &AiSlotConfig) -> bool {
    slot.enabled && slot.provider != AiProviderKind::Disabled && !slot.model.trim().is_empty()
}

fn select_extraction_slot<'a>(
    config: &'a AppConfig,
    background_api_key: Option<&'a str>,
    chat_api_key: Option<&'a str>,
) -> Option<(&'a AiSlotConfig, Option<&'a str>)> {
    if slot_is_usable(&config.ai_slots.background) {
        Some((&config.ai_slots.background, background_api_key))
    } else if slot_is_usable(&config.ai_slots.chat) {
        Some((&config.ai_slots.chat, chat_api_key))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::dto::{
        CandidateStatus, ChatSessionMode, MessageOrigin, PersonaDimension, ScreenAnalysisMode,
    };
    use ambra_db::repos::companion_repo::NewChatMessage;
    use ambra_db::repos::screen_repo::NewScreenActivityBlock;
    use ambra_db::repos::vault_repo::{DocChunkInput, UpsertDocumentInput};
    use chrono::TimeZone;

    #[tokio::test]
    async fn night_rumination_is_idempotent_respects_ai_excluded_and_updates_digest() {
        let db = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::new();
        let cfg = AppConfig::default();

        let now_utc = Utc::now();
        let today_local = Local::now().format("%Y-%m-%d").to_string();

        // Seed 1 safe doc, 1 ai_excluded doc, 1 chat message, and 1 screen block
        db.vault()
            .upsert_document(UpsertDocumentInput {
                path: "daily/2026-12-12.md".to_string(),
                title: "Daily Note".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec!["daily".to_string()],
                ai_excluded: false,
                word_count: 30,
                content_hash: "h_safe".to_string(),
                mtime_ms: 100,
                chunks: vec![DocChunkInput {
                    heading: "Reflection".to_string(),
                    chunk_index: 0,
                    content: "- 我永远不要在凌晨一点之后继续加班写代码，这是睡眠边界".to_string(),
                    content_hash: "c_safe".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        db.vault()
            .upsert_document(UpsertDocumentInput {
                path: "private/Secret.md".to_string(),
                title: "Secret Note".to_string(),
                frontmatter_json: r#"{"ai_processing":false}"#.to_string(),
                tags: vec!["private".to_string()],
                ai_excluded: true,
                word_count: 20,
                content_hash: "h_sec".to_string(),
                mtime_ms: 101,
                chunks: vec![DocChunkInput {
                    heading: "Secret".to_string(),
                    chunk_index: 0,
                    content: "SECRET_RUMINATION_EXCLUDED_TOKEN".to_string(),
                    content_hash: "c_sec".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        let sess = db
            .companion()
            .create_session("Night Chat".to_string(), ChatSessionMode::Companion)
            .await
            .unwrap();
        db.companion()
            .append_message(NewChatMessage {
                id: None,
                session_id: sess.id,
                role: "user".to_string(),
                bubbles: vec!["最近晚上容易因为过度追求完美而焦虑内耗。".to_string()],
                inner_thought: None,
                citations: vec![],
                origin: MessageOrigin::Dialogue,
            })
            .await
            .unwrap();

        db.screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: today_local.clone(),
                start_at: (now_utc - chrono::Duration::minutes(30)).to_rfc3339(),
                end_at: now_utc.to_rfc3339(),
                duration_sec: 1800,
                category: "coding".to_string(),
                topic: "Ambra Companion".to_string(),
                summary: "Implemented proactive pulse and rumination".to_string(),
                matched_doc_path: Some("daily/2026-12-12.md".to_string()),
                focus_score: 82,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Code.exe".to_string()],
                keywords: vec!["rust".to_string()],
                analysis_mode: ScreenAnalysisMode::L0TextFallback,
            })
            .await
            .unwrap();

        // Before scheduled hour (e.g. 15:00 when night_rumination_hour == 23) with force=false skips
        let afternoon = NaiveTime::from_hms_opt(15, 0, 0).unwrap();
        let skipped_early = NightRuminationEngine::run_at(
            &db,
            &cfg,
            &mock_ai,
            None,
            None,
            None,
            now_utc,
            afternoon,
            &today_local,
            false,
        )
        .await
        .unwrap();
        assert!(!skipped_early.ran);
        assert_eq!(skipped_early.reason, "before_scheduled_hour");

        // Configure background AI and run at 23:10
        let mut cfg_ai = cfg.clone();
        cfg_ai.ai_slots.background = AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5:7b".to_string(),
            enabled: true,
        };
        mock_ai.enqueue_reply(
            serde_json::json!({
                "facts": [
                    {
                        "dimension": "05-psychology-patterns",
                        "memoryRole": "self",
                        "title": "Perfectionism loop",
                        "content": "Tends to feel anxious late at night from perfectionism",
                        "horizon": "long-term",
                        "confidence": 0.92,
                        "salience": 0.8
                    }
                ]
            })
            .to_string(),
        );
        mock_ai.enqueue_reply("Mental model digest: focused on Ambra backend and sleep boundary.");

        let night = NaiveTime::from_hms_opt(23, 10, 0).unwrap();
        let first_run = NightRuminationEngine::run_at(
            &db,
            &cfg_ai,
            &mock_ai,
            None,
            None,
            None,
            now_utc,
            night,
            &today_local,
            false,
        )
        .await
        .unwrap();
        assert!(first_run.ran);
        assert_eq!(first_run.candidates_created, 1);
        assert!(first_run.digest_updated);

        // Verify ai_excluded content never reached AI prompt
        for req in mock_ai.recorded_requests() {
            for m in &req.messages {
                assert!(!m.content.contains("SECRET_RUMINATION_EXCLUDED_TOKEN"));
            }
        }

        // Verify L2 candidate staged & mental_model_digest updated & app_meta set
        let pending = db
            .memory()
            .list_candidates(Some(CandidateStatus::Pending))
            .await
            .unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].dimension, PersonaDimension::PsychologyPatterns);

        let digest_block = db
            .memory()
            .get_core_blocks()
            .await
            .unwrap()
            .into_iter()
            .find(|b| b.slot == "mental_model_digest")
            .unwrap();
        assert!(digest_block.content.contains("Mental model digest"));
        assert_eq!(
            db.get_meta("last_rumination_date")
                .await
                .unwrap()
                .as_deref(),
            Some(today_local.as_str())
        );

        let budget_after_first = db
            .budget()
            .get_usage(
                today_local.clone(),
                BudgetBucket::Rumination,
                cfg_ai.budgets.daily_rumination_limit,
            )
            .await
            .unwrap();
        assert_eq!(budget_after_first.calls_used, 1);
        let calls_after_first = mock_ai.call_counts().chat_calls;

        // Second call on same day MUST skip idempotently without consuming extra budget or AI calls
        let second_run = NightRuminationEngine::run_at(
            &db,
            &cfg_ai,
            &mock_ai,
            None,
            None,
            None,
            Utc.with_ymd_and_hms(2026, 12, 12, 23, 45, 0).unwrap(),
            NaiveTime::from_hms_opt(23, 45, 0).unwrap(),
            &today_local,
            true,
        )
        .await
        .unwrap();
        assert!(!second_run.ran);
        assert_eq!(second_run.candidates_created, 0);
        assert_eq!(second_run.reason, "already_ran_today");
        assert_eq!(mock_ai.call_counts().chat_calls, calls_after_first);

        let budget_after_second = db
            .budget()
            .get_usage(
                today_local,
                BudgetBucket::Rumination,
                cfg_ai.budgets.daily_rumination_limit,
            )
            .await
            .unwrap();
        assert_eq!(budget_after_second.calls_used, 1);
    }

    #[tokio::test]
    async fn idle_consolidation_triggers_after_10_minutes_and_is_idempotent() {
        let db = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::new();
        let cfg = AppConfig::default();

        let sess = db
            .companion()
            .create_session("Idle Test".to_string(), ChatSessionMode::Companion)
            .await
            .unwrap();
        db.companion()
            .append_message(NewChatMessage {
                id: None,
                session_id: sess.id,
                role: "user".to_string(),
                bubbles: vec!["我永远不要在深夜做重大决定，容易冲动后悔。".to_string()],
                inner_thought: None,
                citations: vec![],
                origin: MessageOrigin::Dialogue,
            })
            .await
            .unwrap();

        let interaction_at = Utc::now();
        db.companion()
            .update_state(ambra_db::repos::companion_repo::CompanionStateUpdate {
                mood_valence: Some(0.2),
                mood_arousal: Some(0.3),
                mood_label: Some("calm".to_string()),
                mood_reason: Some("chat".to_string()),
                last_user_interaction_at: Some(interaction_at.to_rfc3339()),
                ..Default::default()
            })
            .await
            .unwrap();

        // Only 5 minutes idle -> skipped
        let early = IdleConsolidationEngine::run_at(
            &db,
            &cfg,
            &mock_ai,
            None,
            None,
            None,
            interaction_at + chrono::Duration::minutes(5),
        )
        .await
        .unwrap();
        assert!(!early.ran);
        assert_eq!(early.reason, "active_dialogue");

        // 11 minutes idle -> consolidates new dialogue into L2 candidate
        let due = IdleConsolidationEngine::run_at(
            &db,
            &cfg,
            &mock_ai,
            None,
            None,
            None,
            interaction_at + chrono::Duration::minutes(11),
        )
        .await
        .unwrap();
        assert!(due.ran);
        assert!(due.candidates_created >= 1);

        // Second tick with no newer interaction -> idempotent skip
        let repeat = IdleConsolidationEngine::run_at(
            &db,
            &cfg,
            &mock_ai,
            None,
            None,
            None,
            interaction_at + chrono::Duration::minutes(25),
        )
        .await
        .unwrap();
        assert!(!repeat.ran);
        assert_eq!(repeat.reason, "already_consolidated");
    }
}
