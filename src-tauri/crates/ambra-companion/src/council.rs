use std::collections::HashSet;
use std::sync::Arc;
use std::sync::OnceLock;

use ambra_ai::{AiClient, AiSlotKind, ChatCompletionRequest, ChatMessageInput};
use ambra_core::config::{LanguageCode, RelationMode};
use ambra_core::dto::{
    AssistantTurnPayload, ChatMessageDto, ChatSendMode, CompanionStateDto, InnerMindRoleId,
    MemoryRole, MessageOrigin, PersonaDimension, PersonaMemoryDto, RelationshipProfileDto,
    SearchMode, TurnDeltaPayload, TurnPhase,
};
use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError};
use ambra_db::repos::companion_repo::{NewChatMessage, SessionSummaryState};
use ambra_db::DbHandle;
use ambra_memory::recall::{
    embed_query_and_sync_memories, format_recalled_memory_annotation, recall_hybrid_with_vector,
};
use ambra_pi_agent::{
    run_pi_agent_loop, PiAgentEvent, PiAgentLoopConfig, PiExecutedToolRecord, PiQueue,
    ToolExecutionMode, DEFAULT_PI_MAX_TURNS,
};
use ambra_vault::VaultEngine;
use chrono::{DateTime, Local, Timelike, Utc};
use regex::Regex;
use tokio::sync::mpsc;

use crate::blackboard::{BlackboardEvidenceItem, EvidenceSourceKind, InnerMindBlackboard};
use crate::cadence::{parse_structured_turn_output, StructuredTurnOutput};
use crate::loops::{create_loops_from_drafts, list_and_expire_loops};
use crate::mood::MoodSnapshot;
use crate::pi_tools::{
    build_ambra_pi_tools, AmbraPiPrivacyHooks, AmbraPiToolSideEffects, PetExpressPayload,
};
use crate::policy::{
    compute_turn_growth, detect_user_affect, format_temporal_context, ModePolicy, UserAffectSignal,
};
use crate::prompts::{
    build_companion_system_prompt, build_fast_path_system_prompt, build_roundtable_role_prompt,
    inner_mind_role_label, sanitize_turn_output,
};
use crate::safety::{evaluate_safety_guardrails, SafetyIntervention};
use crate::state::CompanionRuntime;

pub const FAST_PATH_MAX_TOKENS: u32 = 2048;
const MAX_HISTORY_MESSAGES: usize = 8;
const ROLLING_SUMMARY_TRIGGER_DELTA: usize = 6;
const ROUNDTABLE_ROLE_MAX_TOKENS: u32 = 420;
const ROUNDTABLE_SYNTHESIS_MAX_TOKENS: u32 = 1600;
pub const RELATIONSHIP_PROFILE_SLOT: &str = "relationship_profile";

const ROUNDTABLE_ROLES: [InnerMindRoleId; 4] = [
    InnerMindRoleId::ExperienceMemory,
    InnerMindRoleId::PsychologicalReflection,
    InnerMindRoleId::ProjectKnowledge,
    InnerMindRoleId::BlindSpotScrutiny,
];

fn explicit_roundtable_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:圆桌|内在议会)").expect("valid explicit roundtable regex"))
}

fn dilemma_trigger_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:纠结|内耗|取舍|怎么选|值不值得|为什么我总是|两难|进退两难)")
            .expect("valid dilemma regex")
    })
}

fn technical_howto_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:报错|编译|冲突|git|sql|css|rust|npm|docker|bug|error|install|配置|安装)",
        )
        .expect("valid technical howto regex")
    })
}

fn followup_anaphora_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:那他|那她|那它|那个|这个|上次|之前那个|继续|接着|然后呢|还有呢|what about|continue|that one)")
            .expect("valid followup anaphora regex")
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FastPathDecision {
    pub use_roundtable: bool,
    pub used_fast_path: bool,
    pub max_tokens: u32,
    pub reason: &'static str,
}

pub struct FastPathRouter;

impl FastPathRouter {
    /// Routes `ChatSendMode::Auto` under the default `Twin` policy.
    pub fn route(mode: ChatSendMode, user_text: &str) -> FastPathDecision {
        Self::route_with_policy(mode, RelationMode::Twin, user_text)
    }

    /// Mode-aware routing (O2):
    /// - Explicit `ChatSendMode::Roundtable` or mentioning "圆桌/内在议会" always opens Roundtable.
    /// - Under `Twin` (`policy.auto_roundtable`), genuine personal dilemma cues trigger Roundtable
    ///   without hijacking trivial technical "报错怎么办" how-to questions.
    /// - Under `Companion` and `Intimate`, auto mode stays on fast path unless explicitly requested.
    pub fn route_with_policy(
        mode: ChatSendMode,
        relation_mode: RelationMode,
        user_text: &str,
    ) -> FastPathDecision {
        match mode {
            ChatSendMode::Roundtable => FastPathDecision {
                use_roundtable: true,
                used_fast_path: false,
                max_tokens: ROUNDTABLE_SYNTHESIS_MAX_TOKENS,
                reason: "explicit_roundtable",
            },
            ChatSendMode::Auto => {
                if explicit_roundtable_re().is_match(user_text) {
                    return FastPathDecision {
                        use_roundtable: true,
                        used_fast_path: false,
                        max_tokens: ROUNDTABLE_SYNTHESIS_MAX_TOKENS,
                        reason: "explicit_roundtable_keyword",
                    };
                }
                let policy = ModePolicy::for_mode(relation_mode);
                if policy.auto_roundtable
                    && dilemma_trigger_re().is_match(user_text)
                    && !(technical_howto_re().is_match(user_text) && user_text.chars().count() < 24)
                {
                    FastPathDecision {
                        use_roundtable: true,
                        used_fast_path: false,
                        max_tokens: ROUNDTABLE_SYNTHESIS_MAX_TOKENS,
                        reason: "dilemma_conflict_match",
                    }
                } else {
                    FastPathDecision {
                        use_roundtable: false,
                        used_fast_path: true,
                        max_tokens: FAST_PATH_MAX_TOKENS,
                        reason: "auto_fast_path",
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompanionTurnInput {
    pub session_id: String,
    pub turn_id: String,
    pub user_text: String,
    pub mode: ChatSendMode,
    pub context_doc_path: Option<String>,
    pub interrupted_unread_bubbles: Vec<String>,
    pub language: LanguageCode,
}

#[derive(Debug, Clone)]
pub struct CompanionTurnOutcome {
    pub payload: AssistantTurnPayload,
    pub assistant_message: ChatMessageDto,
    pub state: CompanionStateDto,
    pub blackboard: Option<InnerMindBlackboard>,
    pub pi_tool_records: Vec<PiExecutedToolRecord>,
    pub written_vault_paths: Vec<String>,
    pub staged_candidates_count: usize,
}

pub struct CompanionOrchestrator {
    pub db: DbHandle,
    pub vault: Option<VaultEngine>,
    pub runtime: Arc<CompanionRuntime>,
    pub ai_client: Arc<dyn AiClient>,
    pub chat_slot: AiSlotConfig,
    pub chat_api_key: Option<String>,
    pub embedding_slot: Option<AiSlotConfig>,
    pub embedding_api_key: Option<String>,
    pub daily_embedding_limit: u32,
    pub pi_queue: Option<PiQueue>,
    pub pi_event_tx: Option<mpsc::UnboundedSender<PiAgentEvent>>,
    pub pet_express_tx: Option<mpsc::UnboundedSender<PetExpressPayload>>,
}

impl CompanionOrchestrator {
    pub fn validate_chat_slot(&self) -> Result<(), AmbraError> {
        if !self.chat_slot.enabled
            || self.chat_slot.provider == AiProviderKind::Disabled
            || self.chat_slot.model.trim().is_empty()
        {
            return Err(AmbraError::AiProvider(
                "Chat AI slot is not configured or disabled. Please configure a Chat model in Settings."
                    .to_string(),
            ));
        }
        Ok(())
    }

    pub async fn execute_turn(
        &self,
        input: CompanionTurnInput,
        delta_tx: Option<&mpsc::UnboundedSender<TurnDeltaPayload>>,
        mut interjection_rx: Option<&mut mpsc::Receiver<String>>,
    ) -> Result<CompanionTurnOutcome, AmbraError> {
        self.validate_chat_slot()?;

        let query = input.user_text.trim();
        if query.is_empty() {
            return Err(AmbraError::Validation(
                "Chat message text cannot be empty".to_string(),
            ));
        }

        let companion_repo = self.db.companion();
        let decayed_state = self.runtime.load_decayed_state(&companion_repo).await?;
        let relation_mode = decayed_state.relation_mode;
        let policy = ModePolicy::for_mode(relation_mode);
        let current_mood = MoodSnapshot::from(&decayed_state);

        let now = Utc::now();
        let now_local = Local::now();
        let today_start_utc = now_local
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .and_then(|naive| naive.and_local_timezone(Local).earliest())
            .map(|dt| dt.with_timezone(&Utc).to_rfc3339())
            .unwrap_or_else(|| now.format("%Y-%m-%dT00:00:00Z").to_string());
        let today_user_turns = companion_repo
            .count_user_messages_since(today_start_utc)
            .await
            .unwrap_or(0);

        // Hard-coded safety guardrail check (crisis helpline / anti-isolation)
        let safety_intervention = evaluate_safety_guardrails(
            query,
            now_local.hour(),
            today_user_turns,
            relation_mode,
            input.language,
        );
        if let SafetyIntervention::Crisis {
            bubbles,
            inner_thought,
        } = safety_intervention
        {
            let updated_state = self
                .runtime
                .commit_turn_state_update(
                    &companion_repo,
                    &current_mood,
                    -0.25,
                    0.15,
                    policy.mood_damping,
                    "深切关切",
                    "陪伴用户度过情绪危机并引导现实支持",
                    0.0,
                    0.0,
                )
                .await?;
            let assistant_message = companion_repo
                .append_message(NewChatMessage {
                    id: None,
                    session_id: input.session_id.clone(),
                    role: "assistant".to_string(),
                    bubbles: bubbles.clone(),
                    inner_thought: Some(inner_thought.clone()),
                    citations: Vec::new(),
                    origin: MessageOrigin::Dialogue,
                })
                .await?;
            let payload = AssistantTurnPayload {
                turn_id: input.turn_id,
                session_id: input.session_id,
                inner_thought: Some(inner_thought),
                bubbles,
                mood_label: updated_state.mood_label.clone(),
                mood_valence: updated_state.mood_valence,
                mood_arousal: updated_state.mood_arousal,
                citations: Vec::new(),
                new_open_loops: Vec::new(),
                used_fast_path: true,
            };
            return Ok(CompanionTurnOutcome {
                payload,
                assistant_message,
                state: updated_state,
                blackboard: None,
                pi_tool_records: Vec::new(),
                written_vault_paths: Vec::new(),
                staged_candidates_count: 0,
            });
        }

        let safety_grounding = match safety_intervention {
            SafetyIntervention::GroundingHint { prompt_guidance } => Some(prompt_guidance),
            _ => None,
        };

        let open_loops = list_and_expire_loops(
            &companion_repo,
            Some(ambra_core::dto::OpenLoopStatus::Open),
            now,
        )
        .await?;
        // O7: load only recent MAX_HISTORY_MESSAGES instead of the full session table.
        let history = companion_repo
            .list_recent_messages(input.session_id.clone(), MAX_HISTORY_MESSAGES)
            .await?;
        let session_summary = companion_repo
            .get_session_summary(input.session_id.clone())
            .await
            .unwrap_or_default();
        let core_blocks = self.db.memory().get_core_blocks().await?;
        let affect_signal = detect_user_affect(query);
        let temporal_ctx = format_temporal_context(
            now,
            now_local,
            decayed_state.last_user_interaction_at.as_deref(),
            today_user_turns,
        );

        let mut blackboard = InnerMindBlackboard::new(
            input.session_id.clone(),
            input.turn_id.clone(),
            query.to_string(),
        );
        let twin_principles = self
            .gather_evidence(&input, relation_mode, &history, &mut blackboard)
            .await?;

        let decision = FastPathRouter::route_with_policy(input.mode, relation_mode, query);
        let mut verified_sources = blackboard.safe_evidence_refs();
        let pi_effects = AmbraPiToolSideEffects::default();

        let prompt_ctx = TurnPromptContext {
            state: &decayed_state,
            mood: &current_mood,
            temporal_ctx: &temporal_ctx,
            affect_signal: &affect_signal,
            core_blocks: &core_blocks,
            open_loops: &open_loops,
            history: &history,
            rolling_summary: session_summary.rolling_summary.as_deref(),
            twin_principles: &twin_principles,
            safety_grounding: safety_grounding.as_deref(),
        };

        emit_delta(
            delta_tx,
            TurnDeltaPayload {
                turn_id: input.turn_id.clone(),
                delta: String::new(),
                phase: TurnPhase::Thinking,
                role: None,
                round: None,
            },
        );

        let (parsed, final_blackboard, origin, pi_tool_records) = if decision.use_roundtable {
            let outcome = self
                .run_roundtable(
                    &input,
                    relation_mode,
                    &policy,
                    &prompt_ctx,
                    blackboard,
                    delta_tx,
                    &mut interjection_rx,
                )
                .await?;
            (
                outcome.0,
                Some(outcome.1),
                MessageOrigin::Roundtable,
                Vec::new(),
            )
        } else {
            let (parsed, records) = self
                .run_fast_path(
                    &input,
                    relation_mode,
                    &policy,
                    &prompt_ctx,
                    &blackboard,
                    decision.max_tokens,
                    delta_tx,
                    &pi_effects,
                )
                .await?;
            for tool_ref in pi_effects.snapshot_verified_refs() {
                if !verified_sources.contains(&tool_ref) {
                    verified_sources.push(tool_ref);
                }
            }
            (parsed, None, MessageOrigin::Dialogue, records)
        };

        let mut bubbles = if parsed.bubbles.is_empty() {
            vec!["我先记下你的问题了，我们可以从最关键的一步开始拆解。".to_string()]
        } else {
            parsed.bubbles
        };
        let sanitized_citations = sanitize_turn_output(
            relation_mode,
            &mut bubbles,
            &parsed.citations,
            &verified_sources,
        );
        if bubbles.is_empty() {
            bubbles.push("先把注意力拉回可核验的事实与当前可执行的一步。".to_string());
        }

        let (delta_v, delta_a, next_label, next_reason) = match parsed.mood_shift {
            Some(shift) => (
                shift.delta_valence,
                shift.delta_arousal,
                shift.label,
                shift.reason,
            ),
            None => (
                affect_signal.fallback_delta_v,
                affect_signal.fallback_delta_a,
                affect_signal.fallback_label.to_string(),
                affect_signal.fallback_reason.to_string(),
            ),
        };

        let (delta_fam, delta_trust) = compute_turn_growth(relation_mode, query.chars().count());
        let updated_state = self
            .runtime
            .commit_turn_state_update(
                &companion_repo,
                &current_mood,
                delta_v,
                delta_a,
                policy.mood_damping,
                next_label,
                next_reason,
                delta_fam,
                delta_trust,
            )
            .await?;

        let mut new_open_loops = pi_effects.snapshot_open_loops();
        let drafted_loops = create_loops_from_drafts(
            &companion_repo,
            &parsed.new_open_loops,
            Some(&input.session_id),
            Utc::now(),
        )
        .await?;
        for lp in drafted_loops {
            if !new_open_loops.iter().any(|existing| existing.id == lp.id) {
                new_open_loops.push(lp);
            }
        }

        let assistant_message = companion_repo
            .append_message(NewChatMessage {
                id: None,
                session_id: input.session_id.clone(),
                role: "assistant".to_string(),
                bubbles: bubbles.clone(),
                inner_thought: parsed.inner_thought.clone(),
                citations: sanitized_citations.clone(),
                origin,
            })
            .await?;

        // O6: Maintain rolling session summary when older messages scroll out of MAX_HISTORY_MESSAGES.
        let _ = self
            .maybe_refresh_rolling_summary(&input.session_id, &session_summary)
            .await;

        let payload = AssistantTurnPayload {
            turn_id: input.turn_id,
            session_id: input.session_id,
            inner_thought: parsed.inner_thought,
            bubbles,
            mood_label: updated_state.mood_label.clone(),
            mood_valence: updated_state.mood_valence,
            mood_arousal: updated_state.mood_arousal,
            citations: sanitized_citations,
            new_open_loops,
            used_fast_path: decision.used_fast_path,
        };

        Ok(CompanionTurnOutcome {
            payload,
            assistant_message,
            state: updated_state,
            blackboard: final_blackboard,
            pi_tool_records,
            written_vault_paths: pi_effects.snapshot_written_paths(),
            staged_candidates_count: pi_effects.staged_candidates_count(),
        })
    }

    async fn maybe_refresh_rolling_summary(
        &self,
        session_id: &str,
        summary_state: &SessionSummaryState,
    ) -> Result<(), AmbraError> {
        let repo = self.db.companion();
        let total = repo.count_messages(session_id.to_string()).await?;
        if total < MAX_HISTORY_MESSAGES + ROLLING_SUMMARY_TRIGGER_DELTA {
            return Ok(());
        }
        let target_summarized = total - MAX_HISTORY_MESSAGES;
        if target_summarized
            < summary_state
                .summarized_count
                .saturating_add(ROLLING_SUMMARY_TRIGGER_DELTA)
        {
            return Ok(());
        }
        let all = repo.list_messages(session_id.to_string()).await?;
        if all.len() <= MAX_HISTORY_MESSAGES {
            return Ok(());
        }
        let older = &all[..all.len() - MAX_HISTORY_MESSAGES];
        let until_id = older.last().map(|m| m.id.clone());
        let condensed = build_deterministic_session_summary(
            summary_state.rolling_summary.as_deref(),
            older,
            summary_state.summarized_count,
        );
        repo.update_session_summary(session_id.to_string(), condensed, until_id, older.len())
            .await
    }

    async fn gather_evidence(
        &self,
        input: &CompanionTurnInput,
        relation_mode: RelationMode,
        history: &[ChatMessageDto],
        blackboard: &mut InnerMindBlackboard,
    ) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
        // O4: contextualize short / anaphoric follow-ups using the last user topic.
        let recall_query = contextualize_recall_query(&input.user_text, history);

        let embed_ctx = self
            .embedding_slot
            .as_ref()
            .filter(|s| {
                s.enabled && s.provider != AiProviderKind::Disabled && !s.model.trim().is_empty()
            })
            .map(|slot| {
                (
                    self.ai_client.as_ref(),
                    slot,
                    self.embedding_api_key.as_deref(),
                )
            });

        // O3: Compute query embedding ONCE and reuse across memory, vault, and screen recall.
        let query_vec = embed_query_and_sync_memories(
            &self.db,
            embed_ctx,
            &recall_query,
            Some(self.daily_embedding_limit),
        )
        .await
        .unwrap_or(None);

        if let Ok(recalled) =
            recall_hybrid_with_vector(&self.db, &recall_query, query_vec.clone(), 6, None).await
        {
            for item in recalled {
                let mem = &item.memory;
                blackboard.add_evidence(BlackboardEvidenceItem {
                    ref_id: format!("mem:{}", mem.title),
                    title: mem.title.clone(),
                    excerpt: format_recalled_memory_annotation(&item),
                    source_kind: EvidenceSourceKind::PersonaMemory,
                    memory_role: Some(mem.memory_role),
                    ai_excluded: false,
                });
            }
        }

        // Twin Principle-vs-Action Mirror: pull active principles & boundaries for gentle alignment check.
        let mut twin_principles = Vec::new();
        if relation_mode == RelationMode::Twin {
            if let Ok(mems) = self
                .db
                .memory()
                .list_memories(
                    Some(PersonaDimension::PrinciplesLessons),
                    Some(ambra_core::dto::MemoryStatus::Active),
                    None,
                    None,
                )
                .await
            {
                for mem in mems.into_iter().take(4) {
                    blackboard.add_evidence(BlackboardEvidenceItem {
                        ref_id: format!("mem:{}", mem.title),
                        title: mem.title.clone(),
                        excerpt: mem.content.clone(),
                        source_kind: EvidenceSourceKind::PersonaMemory,
                        memory_role: Some(mem.memory_role),
                        ai_excluded: false,
                    });
                    twin_principles.push(mem);
                }
            }
        }

        // Intimate mode: rank `shared-bond` & `promise` memories by relevance + recency + anti-repetition rotation.
        if relation_mode == RelationMode::Intimate {
            let mut candidates = Vec::new();
            for role in [MemoryRole::SharedBond, MemoryRole::Promise] {
                if let Ok(mems) = self
                    .db
                    .memory()
                    .list_memories(
                        None,
                        Some(ambra_core::dto::MemoryStatus::Active),
                        Some(role),
                        None,
                    )
                    .await
                {
                    candidates.extend(mems);
                }
            }
            for mem in rank_and_rotate_bond_memories(candidates, &recall_query, history, 3) {
                blackboard.add_evidence(BlackboardEvidenceItem {
                    ref_id: format!("mem:{}", mem.title),
                    title: mem.title,
                    excerpt: mem.content,
                    source_kind: EvidenceSourceKind::PersonaMemory,
                    memory_role: Some(mem.memory_role),
                    ai_excluded: false,
                });
            }
        }

        // Always respect `exclude_ai_excluded = true` when recalling vault chunks!
        let search_mode = if query_vec.is_some() {
            SearchMode::Hybrid
        } else {
            SearchMode::Fts
        };
        if let Ok(hits) = self
            .db
            .vault()
            .search_chunks(
                recall_query.clone(),
                query_vec.clone(),
                6,
                search_mode,
                true,
            )
            .await
        {
            for hit in hits {
                let title = if hit.heading.trim().is_empty() {
                    hit.title.clone()
                } else {
                    format!("{} > {}", hit.title, hit.heading)
                };
                blackboard.add_evidence(BlackboardEvidenceItem {
                    ref_id: hit.doc_path,
                    title,
                    excerpt: hit.snippet,
                    source_kind: EvidenceSourceKind::VaultDocument,
                    memory_role: None,
                    ai_excluded: false,
                });
            }
        }

        // Cross-day semantic + FTS recall of screen activity blocks (reusing query_vec).
        if let Ok(screen_hits) = self
            .db
            .screen()
            .search_blocks_hybrid(recall_query, query_vec, 3)
            .await
        {
            for block in screen_hits {
                let mins = (block.duration_sec / 60).max(1);
                blackboard.add_evidence(BlackboardEvidenceItem {
                    ref_id: format!("screen:{}:{}", block.date, block.topic),
                    title: format!("[屏幕轨迹 {}] {}", block.date, block.topic),
                    excerpt: format!(
                        "{}（{} · {} 分钟 · 专注度 {}）",
                        block.summary, block.category, mins, block.focus_score
                    ),
                    source_kind: EvidenceSourceKind::ScreenActivity,
                    memory_role: None,
                    ai_excluded: false,
                });
            }
        }

        // Active document context (strictly checking `ai_excluded`).
        if let Some(raw_doc_path) = input
            .context_doc_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let norm = raw_doc_path.replace('\\', "/");
            let norm = norm.strip_prefix("./").unwrap_or(&norm).to_string();
            if let Ok(Some(doc)) = self.db.vault().get_document_detail(norm.clone()).await {
                if doc.ai_excluded {
                    blackboard.add_evidence(BlackboardEvidenceItem {
                        ref_id: doc.path,
                        title: doc.title,
                        excerpt: String::new(),
                        source_kind: EvidenceSourceKind::ActiveDocument,
                        memory_role: None,
                        ai_excluded: true,
                    });
                } else if let Ok(hits) = self
                    .db
                    .vault()
                    .search_chunks(doc.title.clone(), None, 2, SearchMode::Fts, true)
                    .await
                {
                    let excerpt = hits
                        .into_iter()
                        .find(|h| h.doc_path == doc.path)
                        .map(|h| h.snippet)
                        .unwrap_or_else(|| {
                            format!(
                                "当前正在编辑文档《{}》（共 {} 字）",
                                doc.title, doc.word_count
                            )
                        });
                    blackboard.add_evidence(BlackboardEvidenceItem {
                        ref_id: doc.path,
                        title: doc.title,
                        excerpt,
                        source_kind: EvidenceSourceKind::ActiveDocument,
                        memory_role: None,
                        ai_excluded: false,
                    });
                }
            }
        }

        Ok(twin_principles)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_fast_path(
        &self,
        input: &CompanionTurnInput,
        relation_mode: RelationMode,
        policy: &ModePolicy,
        prompt_ctx: &TurnPromptContext<'_>,
        blackboard: &InnerMindBlackboard,
        max_tokens: u32,
        delta_tx: Option<&mpsc::UnboundedSender<TurnDeltaPayload>>,
        pi_effects: &AmbraPiToolSideEffects,
    ) -> Result<(StructuredTurnOutput, Vec<PiExecutedToolRecord>), AmbraError> {
        let system_prompt = build_fast_path_system_prompt(relation_mode, input.language);
        let user_prompt =
            build_turn_context_prompt(input, relation_mode, prompt_ctx, blackboard, None);

        let tools = build_ambra_pi_tools(
            self.db.clone(),
            self.vault.clone(),
            input.session_id.clone(),
            input.turn_id.clone(),
            pi_effects.clone(),
            self.pet_express_tx.clone(),
        );
        let hooks = Arc::new(AmbraPiPrivacyHooks {
            db: self.db.clone(),
        });
        let queue = self.pi_queue.clone().unwrap_or_default();

        let should_bridge_events = delta_tx.is_some() || self.pi_event_tx.is_some();
        let (loop_event_tx, fwd_handle) = if should_bridge_events {
            let (tx, mut rx) = mpsc::unbounded_channel::<PiAgentEvent>();
            let outer_delta = delta_tx.cloned();
            let outer_pi = self.pi_event_tx.clone();
            let owned_turn_id = input.turn_id.clone();
            let handle = tokio::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    if let PiAgentEvent::MessageDelta { ref delta, .. } = ev {
                        if !delta.is_empty() {
                            if let Some(ref dtx) = outer_delta {
                                let _ = dtx.send(TurnDeltaPayload {
                                    turn_id: owned_turn_id.clone(),
                                    delta: delta.clone(),
                                    phase: TurnPhase::Reply,
                                    role: None,
                                    round: None,
                                });
                            }
                        }
                    }
                    if let Some(ref ptx) = outer_pi {
                        let _ = ptx.send(ev);
                    }
                }
            });
            (Some(tx), Some(handle))
        } else {
            (None, None)
        };

        let loop_res = run_pi_agent_loop(
            PiAgentLoopConfig {
                turn_id: input.turn_id.clone(),
                ai_client: self.ai_client.as_ref(),
                slot: &self.chat_slot,
                slot_kind: AiSlotKind::Chat,
                api_key: self.chat_api_key.as_deref(),
                temperature: Some(policy.temperature),
                max_tokens: Some(max_tokens),
                json_mode_when_no_tools: true,
                max_turns: DEFAULT_PI_MAX_TURNS,
                tool_execution: ToolExecutionMode::Parallel,
                tools,
                hooks,
                queue,
                event_tx: loop_event_tx,
            },
            vec![
                ChatMessageInput::text("system", system_prompt),
                ChatMessageInput::text("user", user_prompt),
            ],
        )
        .await;

        if let Some(h) = fwd_handle {
            let _ = h.await;
        }
        let output = loop_res?;
        let mut parsed = parse_structured_turn_output(&output.final_content);

        for tool_ref in pi_effects.snapshot_verified_refs() {
            if !tool_ref.starts_with("mem:") && !parsed.citations.contains(&tool_ref) {
                parsed.citations.push(tool_ref);
            }
        }

        Ok((parsed, output.tool_records))
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_roundtable(
        &self,
        input: &CompanionTurnInput,
        relation_mode: RelationMode,
        policy: &ModePolicy,
        prompt_ctx: &TurnPromptContext<'_>,
        mut blackboard: InnerMindBlackboard,
        delta_tx: Option<&mpsc::UnboundedSender<TurnDeltaPayload>>,
        interjection_rx: &mut Option<&mut mpsc::Receiver<String>>,
    ) -> Result<(StructuredTurnOutput, InnerMindBlackboard), AmbraError> {
        drain_interjections(interjection_rx, &mut blackboard);
        let evidence_block = blackboard.format_safe_evidence_for_prompt();
        let safe_refs = blackboard.safe_evidence_refs();
        let interjections_str = format_interjections(blackboard.interjections());

        // O1: Execute all 4 Round 1 Inner Council roles concurrently via tokio::join!
        let build_r1_req = |role: InnerMindRoleId| {
            let role_prompt = build_roundtable_role_prompt(
                role,
                1,
                &input.user_text,
                &evidence_block,
                "",
                &interjections_str,
            );
            ChatCompletionRequest {
                slot: AiSlotKind::Chat,
                messages: vec![
                    ChatMessageInput::text(
                        "system",
                        format!(
                            "你是 Ambra 内在议会成员「{}」。只基于已核验非敏感证据给出精炼观点。",
                            inner_mind_role_label(role)
                        ),
                    ),
                    ChatMessageInput::text("user", role_prompt),
                ],
                temperature: Some(0.4),
                max_tokens: Some(ROUNDTABLE_ROLE_MAX_TOKENS),
                json_mode: false,
                tools: Vec::new(),
            }
        };

        let (r1_0, r1_1, r1_2, r1_3) = tokio::join!(
            self.stream_completion_with_deltas(
                build_r1_req(ROUNDTABLE_ROLES[0]),
                &input.turn_id,
                TurnPhase::Roundtable,
                Some(ROUNDTABLE_ROLES[0]),
                Some(1),
                delta_tx,
            ),
            self.stream_completion_with_deltas(
                build_r1_req(ROUNDTABLE_ROLES[1]),
                &input.turn_id,
                TurnPhase::Roundtable,
                Some(ROUNDTABLE_ROLES[1]),
                Some(1),
                delta_tx,
            ),
            self.stream_completion_with_deltas(
                build_r1_req(ROUNDTABLE_ROLES[2]),
                &input.turn_id,
                TurnPhase::Roundtable,
                Some(ROUNDTABLE_ROLES[2]),
                Some(1),
                delta_tx,
            ),
            self.stream_completion_with_deltas(
                build_r1_req(ROUNDTABLE_ROLES[3]),
                &input.turn_id,
                TurnPhase::Roundtable,
                Some(ROUNDTABLE_ROLES[3]),
                Some(1),
                delta_tx,
            ),
        );

        for (role, res) in [
            (ROUNDTABLE_ROLES[0], r1_0),
            (ROUNDTABLE_ROLES[1], r1_1),
            (ROUNDTABLE_ROLES[2], r1_2),
            (ROUNDTABLE_ROLES[3], r1_3),
        ] {
            let resp = res?;
            let stance = if resp.content.trim().is_empty() {
                format!(
                    "{}：当前可用线索较少，建议先核对真实约束。",
                    inner_mind_role_label(role)
                )
            } else {
                resp.content.trim().to_string()
            };
            let matched_refs = extract_mentioned_refs(&stance, &safe_refs);
            blackboard.add_contribution(role, 1, stance, &matched_refs, None)?;
        }

        // Drain user interjections that arrived during Round 1 before Round 2 scrutiny.
        drain_interjections(interjection_rx, &mut blackboard);

        // Round 2: BlindSpotScrutiny challenges Round 1 assumptions & responds to interjections.
        let round1_summary = format_round_contributions(&blackboard, 1);
        let interjections_str = format_interjections(blackboard.interjections());
        let r2_prompt = build_roundtable_role_prompt(
            InnerMindRoleId::BlindSpotScrutiny,
            2,
            &input.user_text,
            &evidence_block,
            &round1_summary,
            &interjections_str,
        );
        let r2_req = ChatCompletionRequest {
            slot: AiSlotKind::Chat,
            messages: vec![
                ChatMessageInput::text(
                    "system",
                    "你是 Ambra 内在议会 Round 2「盲区审视 Agent」。直击 Round 1 潜在盲点与合理化借口，并把用户的实时插话作为高优先级约束。",
                ),
                ChatMessageInput::text("user", r2_prompt),
            ],
            temperature: Some(0.35),
            max_tokens: Some(ROUNDTABLE_ROLE_MAX_TOKENS),
            json_mode: false,
            tools: Vec::new(),
        };
        let r2_resp = self
            .stream_completion_with_deltas(
                r2_req,
                &input.turn_id,
                TurnPhase::Roundtable,
                Some(InnerMindRoleId::BlindSpotScrutiny),
                Some(2),
                delta_tx,
            )
            .await?;

        let r2_stance = if r2_resp.content.trim().is_empty() {
            "警惕用次要优化掩盖当前真正需要拍板的选择。".to_string()
        } else {
            r2_resp.content.trim().to_string()
        };
        let r2_refs = extract_mentioned_refs(&r2_stance, &safe_refs);
        blackboard.add_contribution(
            InnerMindRoleId::BlindSpotScrutiny,
            2,
            r2_stance,
            &r2_refs,
            Some(InnerMindRoleId::ProjectKnowledge),
        )?;

        // Drain any final interjections right before final synthesis.
        drain_interjections(interjection_rx, &mut blackboard);

        let system_prompt = build_companion_system_prompt(relation_mode, input.language);
        let synthesis_prompt = build_turn_context_prompt(
            input,
            relation_mode,
            prompt_ctx,
            &blackboard,
            Some(&format!(
                "## 内在议会 Round 1 观点\n{}\n\n## 内在议会 Round 2 盲区审视\n{}\n\n{}",
                format_round_contributions(&blackboard, 1),
                format_round_contributions(&blackboard, 2),
                if blackboard.interjections().is_empty() {
                    String::new()
                } else {
                    format!(
                        "## 用户实时插话（必须优先正面回应）\n{}\n",
                        format_interjections(blackboard.interjections())
                    )
                }
            )),
        );

        let synth_req = ChatCompletionRequest {
            slot: AiSlotKind::Chat,
            messages: vec![
                ChatMessageInput::text("system", system_prompt),
                ChatMessageInput::text("user", synthesis_prompt),
            ],
            temperature: Some(policy.temperature),
            max_tokens: Some(ROUNDTABLE_SYNTHESIS_MAX_TOKENS),
            json_mode: true,
            tools: Vec::new(),
        };
        let synth_resp = self
            .stream_completion_with_deltas(
                synth_req,
                &input.turn_id,
                TurnPhase::Reply,
                None,
                None,
                delta_tx,
            )
            .await?;

        let parsed = parse_structured_turn_output(&synth_resp.content);
        if !parsed.bubbles.is_empty() {
            blackboard.set_synthesis(parsed.bubbles.join("\n\n"));
        }

        Ok((parsed, blackboard))
    }

    async fn stream_completion_with_deltas(
        &self,
        req: ChatCompletionRequest,
        turn_id: &str,
        phase: TurnPhase,
        role: Option<InnerMindRoleId>,
        round: Option<u8>,
        delta_tx: Option<&mpsc::UnboundedSender<TurnDeltaPayload>>,
    ) -> Result<ambra_ai::ChatCompletionResponse, AmbraError> {
        let Some(outer_tx) = delta_tx else {
            return self
                .ai_client
                .complete_chat(&self.chat_slot, self.chat_api_key.as_deref(), req)
                .await;
        };

        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<String>();
        let outer_tx = outer_tx.clone();
        let owned_turn_id = turn_id.to_string();

        let forward_task = tokio::spawn(async move {
            while let Some(chunk) = raw_rx.recv().await {
                if chunk.is_empty() {
                    continue;
                }
                let _ = outer_tx.send(TurnDeltaPayload {
                    turn_id: owned_turn_id.clone(),
                    delta: chunk,
                    phase,
                    role,
                    round,
                });
            }
        });

        let result = self
            .ai_client
            .complete_chat_stream(&self.chat_slot, self.chat_api_key.as_deref(), req, raw_tx)
            .await;

        let _ = forward_task.await;
        result
    }
}

fn emit_delta(
    delta_tx: Option<&mpsc::UnboundedSender<TurnDeltaPayload>>,
    payload: TurnDeltaPayload,
) {
    if let Some(tx) = delta_tx {
        let _ = tx.send(payload);
    }
}

fn drain_interjections(
    interjection_rx: &mut Option<&mut mpsc::Receiver<String>>,
    blackboard: &mut InnerMindBlackboard,
) {
    let Some(rx) = interjection_rx.as_deref_mut() else {
        return;
    };
    while let Ok(text) = rx.try_recv() {
        blackboard.interject(text);
    }
}

fn format_interjections(items: &[crate::blackboard::UserInterjection]) -> String {
    items
        .iter()
        .map(|item| format!("- {}", item.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_round_contributions(blackboard: &InnerMindBlackboard, round: u8) -> String {
    let items = blackboard.contributions(Some(round));
    if items.is_empty() {
        return "- （无）".to_string();
    }
    items
        .into_iter()
        .map(|c| {
            let cite_str = if c.citations.is_empty() {
                String::new()
            } else {
                format!(" [依据: {}]", c.citations.join(", "))
            };
            format!("- **{}**：{}{}", c.role_label, c.stance, cite_str)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn extract_mentioned_refs(text: &str, safe_refs: &[String]) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut seen = HashSet::new();
    let mut matched = Vec::new();
    for r in safe_refs {
        let stem = r.trim_end_matches(".md").to_lowercase();
        let file_stem = r
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(r)
            .trim_end_matches(".md")
            .to_lowercase();
        if (lower.contains(&r.to_lowercase())
            || (!stem.is_empty() && lower.contains(&stem))
            || (!file_stem.is_empty()
                && file_stem.chars().count() >= 3
                && lower.contains(&file_stem)))
            && seen.insert(r.clone())
        {
            matched.push(r.clone());
        }
    }
    matched
}

struct TurnPromptContext<'a> {
    state: &'a CompanionStateDto,
    mood: &'a MoodSnapshot,
    temporal_ctx: &'a str,
    affect_signal: &'a UserAffectSignal,
    core_blocks: &'a [ambra_core::dto::CoreMemoryBlockDto],
    open_loops: &'a [ambra_core::dto::OpenLoopDto],
    history: &'a [ChatMessageDto],
    rolling_summary: Option<&'a str>,
    twin_principles: &'a [PersonaMemoryDto],
    safety_grounding: Option<&'a str>,
}

/// O4: Rewrites short or anaphoric follow-ups ("那他呢", "继续上次那个") by attaching
/// concise keywords from the previous 1~2 user messages so memory & vault recall still hits.
pub fn contextualize_recall_query(user_text: &str, history: &[ChatMessageDto]) -> String {
    let trimmed = user_text.trim();
    let needs_context = trimmed.chars().count() < 16 || followup_anaphora_re().is_match(trimmed);
    if !needs_context {
        return trimmed.to_string();
    }
    let prev_user_texts: Vec<String> = history
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .map(|m| m.bubbles.join(" "))
        .filter(|t| {
            let c = t.trim();
            !c.is_empty() && c != trimmed
        })
        .take(2)
        .map(|t| t.chars().take(80).collect::<String>())
        .collect();
    if prev_user_texts.is_empty() {
        trimmed.to_string()
    } else {
        format!("{trimmed} {}", prev_user_texts.join(" "))
    }
}

/// Ranks `shared-bond` & `promise` memories by query relevance + recency + anti-repetition penalty
/// so Intimate mode surfaces context-appropriate anchors and rotates rather than repeating the same 3.
pub fn rank_and_rotate_bond_memories(
    mems: Vec<PersonaMemoryDto>,
    query: &str,
    history: &[ChatMessageDto],
    limit: usize,
) -> Vec<PersonaMemoryDto> {
    let q_lower = query.to_lowercase();
    let recent_assistant_blob: String = history
        .iter()
        .rev()
        .filter(|m| m.role == "assistant")
        .take(4)
        .map(|m| format!("{} {}", m.bubbles.join(" "), m.citations.join(" ")))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();

    let mut scored: Vec<(f64, PersonaMemoryDto)> = mems
        .into_iter()
        .map(|mem| {
            let mut score = mem.weight * 0.4 + mem.salience * 0.3;
            let title_lower = mem.title.to_lowercase();
            let content_lower = mem.content.to_lowercase();
            // Relevance overlap (simple CJK/word bigram & token check)
            let overlap_hits = q_lower
                .split_whitespace()
                .filter(|tok| tok.chars().count() >= 2)
                .filter(|tok| title_lower.contains(*tok) || content_lower.contains(*tok))
                .count();
            score += (overlap_hits as f64) * 1.2;
            if !title_lower.is_empty() && q_lower.contains(&title_lower) {
                score += 2.0;
            }
            // Recency boost
            if let Ok(dt) = DateTime::parse_from_rfc3339(&mem.updated_at) {
                let age_days =
                    (Utc::now() - dt.with_timezone(&Utc)).num_hours().max(0) as f64 / 24.0;
                score += 0.6 / (1.0 + age_days / 14.0);
            }
            // Anti-repetition rotation penalty if recently surfaced
            if !title_lower.is_empty() && recent_assistant_blob.contains(&title_lower) {
                score -= 1.8;
            }
            // Slight diversity bonus for less-frequently recalled bond memories
            score += 0.35 / (1.0 + (mem.recall_count as f64) * 0.25);
            (score, mem)
        })
        .collect();

    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, m)| m).collect()
}

fn build_deterministic_session_summary(
    existing: Option<&str>,
    older: &[ChatMessageDto],
    already_summarized: usize,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some(prev) = existing.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(prev.chars().take(420).collect());
    }
    let newly_aged = older.get(already_summarized..).unwrap_or(older);
    for msg in newly_aged.iter().take(8) {
        let speaker = if msg.role == "user" {
            "用户"
        } else {
            "Ambra"
        };
        let snippet: String = msg.bubbles.join(" ").chars().take(72).collect();
        if !snippet.trim().is_empty() {
            lines.push(format!("- {speaker}：{snippet}"));
        }
    }
    let joined = lines.join("\n");
    joined.chars().take(900).collect()
}

fn format_relationship_profile_block(raw_json: &str) -> Option<String> {
    let profile: RelationshipProfileDto = serde_json::from_str(raw_json).ok()?;
    let mut parts = Vec::new();
    if !profile.user_nickname.trim().is_empty() {
        parts.push(format!("称呼用户为：{}", profile.user_nickname.trim()));
    }
    if !profile.companion_name.trim().is_empty() {
        parts.push(format!("TA 的称呼/昵称：{}", profile.companion_name.trim()));
    }
    if !profile.shared_inside_jokes.trim().is_empty() {
        parts.push(format!(
            "共同梗与小习惯：{}",
            profile.shared_inside_jokes.trim()
        ));
    }
    if !profile.anniversaries.trim().is_empty() {
        parts.push(format!(
            "重要约定与纪念日：{}",
            profile.anniversaries.trim()
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("；"))
    }
}

fn build_turn_context_prompt(
    input: &CompanionTurnInput,
    relation_mode: RelationMode,
    ctx: &TurnPromptContext<'_>,
    blackboard: &InnerMindBlackboard,
    roundtable_section: Option<&str>,
) -> String {
    let mut sections = Vec::new();

    // B1: Inject current mood + relationship stage so tone carries continuously across turns.
    let reason_part = if ctx.mood.reason.trim().is_empty() {
        "平稳自然".to_string()
    } else {
        ctx.mood.reason.clone()
    };
    sections.push(format!(
        "## 你当前的情绪状态与关系阶段\n- 当前心情：{}（效价 {:+.2}，唤醒度 {:.2}，缘由：{}）\n- 关系阶段：{}（熟悉度 {:.0}/100，信赖度 {:.0}/100，桌宠羁绊 {}）",
        ctx.mood.label,
        ctx.mood.valence,
        ctx.mood.arousal,
        reason_part,
        ctx.state.relationship_stage,
        ctx.state.familiarity_score,
        ctx.state.trust_score,
        ctx.state.pet_affinity,
    ));

    // Temporal awareness (clock time, day period, silence gap, today's turn count).
    sections.push(format!("## 当前时间与互动节律\n{}", ctx.temporal_ctx));

    // Companion / Intimate lightweight user-affect cue.
    if relation_mode != RelationMode::Twin {
        sections.push(format!(
            "## 本轮情绪感知参考\n- {}",
            ctx.affect_signal.guidance
        ));
    }

    if let Some(guard) = ctx.safety_grounding {
        sections.push(format!("## 安全与健康边界提示\n{guard}"));
    }

    // Enforce L0 Core Memory Blocks ordering (active_boundaries pinned first) and ~1200-token char budget.
    const L0_CORE_MEMORY_CHAR_BUDGET: usize = 3600;
    let mut ordered_blocks: Vec<_> = ctx.core_blocks.iter().collect();
    ordered_blocks.sort_by_key(|b| match b.slot.as_str() {
        "active_boundaries" => 0,
        "persona_identity" => 1,
        "user_profile" => 2,
        "mental_model_digest" => 3,
        RELATIONSHIP_PROFILE_SLOT => 4,
        _ => 5,
    });

    let mut non_empty_blocks: Vec<String> = Vec::new();
    let mut used_chars = 0usize;
    for b in ordered_blocks {
        let content = b.content.trim();
        if content.is_empty() {
            continue;
        }
        let formatted_line = if b.slot == RELATIONSHIP_PROFILE_SLOT {
            match format_relationship_profile_block(content) {
                Some(formatted) => format!("- 关系画像：{formatted}"),
                None => continue,
            }
        } else {
            format!("- {}: {}", b.slot, content)
        };
        let remaining = L0_CORE_MEMORY_CHAR_BUDGET.saturating_sub(used_chars);
        if remaining < 40 {
            break;
        }
        let line_len = formatted_line.chars().count();
        if line_len <= remaining {
            used_chars += line_len;
            non_empty_blocks.push(formatted_line);
        } else {
            let clipped: String = formatted_line.chars().take(remaining).collect();
            non_empty_blocks.push(clipped);
            break;
        }
    }
    if !non_empty_blocks.is_empty() {
        sections.push(format!("## 核心记忆槽位\n{}", non_empty_blocks.join("\n")));
    }

    // Twin Principle-vs-Action Mirror block.
    if relation_mode == RelationMode::Twin && !ctx.twin_principles.is_empty() {
        let principles_text = ctx
            .twin_principles
            .iter()
            .map(|p| format!("- [mem:{}] {}", p.title, p.content))
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!(
            "## 长期原则与自我约定（可用于温和言行对照）\n{principles_text}"
        ));
    }

    sections.push(format!(
        "## 已核验非敏感证据（仅限引用以下 ref）\n{}",
        blackboard.format_safe_evidence_for_prompt()
    ));

    if blackboard.excluded_count() > 0 {
        sections.push(format!(
            "注意：有 {} 项本地内容已被用户标记为隐私排除（ai_excluded），严禁猜测或引用。",
            blackboard.excluded_count()
        ));
    }

    if !ctx.open_loops.is_empty() {
        let loops_text = ctx
            .open_loops
            .iter()
            .take(5)
            .map(|l| format!("- {}：{}", l.topic, l.detail))
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!("## 当前未完结跟进项 (Open Loops)\n{loops_text}"));
    }

    if let Some(summary) = ctx.rolling_summary.map(str::trim).filter(|s| !s.is_empty()) {
        sections.push(format!("## 更早对话的滚动摘要\n{summary}"));
    }

    // Continuous inner thought: include up to the last 2 assistant inner thoughts for mental continuity.
    let recent_thoughts: Vec<String> = ctx
        .history
        .iter()
        .rev()
        .filter(|m| m.role == "assistant")
        .filter_map(|m| {
            m.inner_thought
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
        })
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|t| format!("- {t}"))
        .collect();
    if !recent_thoughts.is_empty() {
        sections.push(format!(
            "## 你前几轮的内心独白（保持思考连续性）\n{}",
            recent_thoughts.join("\n")
        ));
    }

    let recent_msgs: Vec<String> = ctx
        .history
        .iter()
        .rev()
        .take(MAX_HISTORY_MESSAGES)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|m| format!("[{}]: {}", m.role, m.bubbles.join(" ")))
        .collect();
    if !recent_msgs.is_empty() {
        sections.push(format!("## 近期对话上下文\n{}", recent_msgs.join("\n")));
    }

    if !input.interrupted_unread_bubbles.is_empty() {
        sections.push(format!(
            "## 用户打断前未读完的上一轮气泡\n{}",
            input
                .interrupted_unread_bubbles
                .iter()
                .map(|b| format!("- {b}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }

    if let Some(rt) = roundtable_section {
        sections.push(rt.to_string());
    }

    sections.push(format!("## 用户本轮输入\n{}", input.user_text.trim()));
    sections.push("请严格按照系统提示中的 JSON 结构输出回答：".to_string());

    sections.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::dto::{ChatSessionMode, MemoryHorizon, MemoryRole, PersonaDimension};
    use ambra_core::{FocusSnapshot, ScreenStateReader};
    use ambra_db::repos::memory_repo::NewPersonaMemory;
    use ambra_db::repos::vault_repo::{DocChunkInput, UpsertDocumentInput};
    use async_trait::async_trait;

    struct StubScreenReader(FocusSnapshot);

    #[async_trait]
    impl ScreenStateReader for StubScreenReader {
        async fn current_focus_snapshot(&self) -> Result<FocusSnapshot, AmbraError> {
            Ok(self.0.clone())
        }
    }

    fn enabled_chat_slot() -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5:7b".to_string(),
            enabled: true,
        }
    }

    #[test]
    fn fast_path_router_routes_simple_and_dilemma_queries_correctly() {
        let simple = FastPathRouter::route(ChatSendMode::Auto, "今天喝什么茶比较提神？");
        assert!(!simple.use_roundtable);
        assert!(simple.used_fast_path);
        assert_eq!(simple.max_tokens, 2048);

        for dilemma in [
            "帮我开个圆桌聊聊职业选择",
            "内在议会讨论一下",
            "我好纠结要不要辞职",
            "最近一直内耗怎么办",
            "这两个方案怎么取舍",
            "到底怎么选才好",
            "这件事值不值得投入一年",
            "为什么我总是半途而废",
        ] {
            let dec = FastPathRouter::route(ChatSendMode::Auto, dilemma);
            assert!(dec.use_roundtable, "expected roundtable for: {dilemma}");
            assert!(!dec.used_fast_path);
        }

        let forced = FastPathRouter::route(ChatSendMode::Roundtable, "简单问一句");
        assert!(forced.use_roundtable);
        assert!(!forced.used_fast_path);
    }

    #[tokio::test]
    async fn roundtable_runs_4_roles_handles_interjection_filters_ai_excluded_and_updates_mood() {
        let db = DbHandle::open_in_memory().unwrap();
        let session = db
            .companion()
            .create_session("Test Roundtable".to_string(), ChatSessionMode::Roundtable)
            .await
            .unwrap();

        // Seed normal doc + ai_excluded secret doc + persona memory
        db.vault()
            .upsert_document(UpsertDocumentInput {
                path: "projects/Ambra.md".to_string(),
                title: "Ambra Plan".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec!["ambra".to_string()],
                ai_excluded: false,
                word_count: 100,
                content_hash: "h1".to_string(),
                mtime_ms: 1,
                chunks: vec![DocChunkInput {
                    heading: "Roadmap".to_string(),
                    chunk_index: 0,
                    content: "Ambra roadmap focuses on shipping clean local companion first."
                        .to_string(),
                    content_hash: "c1".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        db.vault()
            .upsert_document(UpsertDocumentInput {
                path: "private/SecretDiary.md".to_string(),
                title: "Secret Diary".to_string(),
                frontmatter_json: r#"{"ai_processing":false}"#.to_string(),
                tags: vec!["private".to_string()],
                ai_excluded: true,
                word_count: 50,
                content_hash: "h2".to_string(),
                mtime_ms: 2,
                chunks: vec![DocChunkInput {
                    heading: "Private".to_string(),
                    chunk_index: 0,
                    content: "ULTRA_SECRET_TOKEN_DO_NOT_LEAK".to_string(),
                    content_hash: "c2".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        db.memory()
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: PersonaDimension::PrinciplesLessons,
                memory_role: MemoryRole::Boundary,
                title: "Focus Principle".to_string(),
                content: "Finish one core milestone before opening side quests.".to_string(),
                horizon: MemoryHorizon::LongTerm,
                confidence: 0.95,
                weight: 0.9,
                salience: 0.85,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec!["projects/Ambra.md".to_string()],
                tags: vec!["focus".to_string()],
                fingerprint: "fp_focus_1".to_string(),
            })
            .await
            .unwrap();

        let mock_ai = Arc::new(MockAiClient::new());
        // 4 Round-1 calls + 1 Round-2 call + 1 Final Synthesis call = 6 calls
        mock_ai.enqueue_reply("过往原则强调先收口一条主线 [projects/Ambra.md]。");
        mock_ai.enqueue_reply("情绪上你在害怕选错后的沉没成本。");
        mock_ai.enqueue_reply("知识库显示 Ambra roadmap 优先级明确（projects/Ambra.md）。");
        mock_ai.enqueue_reply("盲区在于你想用同时开两条线逃避拍板。");
        mock_ai.enqueue_reply("Round 2 审视：结合用户插话，更不能把精力拆散。");
        mock_ai.enqueue_reply(
            serde_json::json!({
                "innerThought": "用户时间紧，需要坦诚收口",
                "moodShift": {
                    "deltaValence": 0.2,
                    "deltaArousal": 0.4,
                    "label": "focused",
                    "reason": "clarified trade-off"
                },
                "bubbles": [
                    "你做得太棒了！基于 [[Ambra]] 和 [[SecretDiary]]，先集中精力收口主线。",
                    "今晚先把次要分支冻结 48 小时。"
                ],
                "newOpenLoops": [
                    {
                        "topic": "48小时主线复盘",
                        "detail": "检查主线是否收口完成",
                        "emotionalWeight": 0.7,
                        "dueAfterHours": 48
                    }
                ],
                "citations": ["projects/Ambra.md", "private/SecretDiary.md", "fake/Hallucinated.md"]
            })
            .to_string(),
        );

        let runtime = Arc::new(CompanionRuntime::new(Arc::new(StubScreenReader(
            FocusSnapshot::default(),
        ))));
        let orch = CompanionOrchestrator {
            db: db.clone(),
            vault: None,
            runtime,
            ai_client: mock_ai.clone(),
            chat_slot: enabled_chat_slot(),
            chat_api_key: None,
            embedding_slot: None,
            embedding_api_key: None,
            daily_embedding_limit: 5000,
            pi_queue: None,
            pi_event_tx: None,
            pet_express_tx: None,
        };

        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let (interject_tx, mut interject_rx) = mpsc::channel(16);
        interject_tx
            .send("补充约束：我这周只有晚上两小时空闲。".to_string())
            .await
            .unwrap();

        let outcome = orch
            .execute_turn(
                CompanionTurnInput {
                    session_id: session.id.clone(),
                    turn_id: "turn_rt_1".to_string(),
                    user_text: "我在纠结到底先做 Ambra 主线还是同时开新分支？".to_string(),
                    mode: ChatSendMode::Auto,
                    context_doc_path: Some("private/SecretDiary.md".to_string()),
                    interrupted_unread_bubbles: vec![],
                    language: LanguageCode::ZhCn,
                },
                Some(&delta_tx),
                Some(&mut interject_rx),
            )
            .await
            .unwrap();

        // 6 LLM calls: 4 R1 + 1 R2 + 1 Synthesis
        assert_eq!(mock_ai.call_counts().chat_calls, 6);
        assert!(!outcome.payload.used_fast_path);

        // Verify zero leakage of ai_excluded doc content into any LLM request!
        for req in mock_ai.recorded_requests() {
            for msg in &req.messages {
                assert!(
                    !msg.content.contains("ULTRA_SECRET_TOKEN_DO_NOT_LEAK"),
                    "ai_excluded content leaked to AI prompt!"
                );
            }
        }

        // Verify Twin anti-sycophancy + citation grounding stripped SecretDiary & fake citations
        assert!(!outcome.payload.bubbles[0].contains("你做得太棒了"));
        assert!(!outcome.payload.bubbles[0].contains("SecretDiary"));
        assert!(outcome.payload.bubbles[0].contains("[[Ambra]]"));
        assert_eq!(outcome.payload.citations, vec!["projects/Ambra.md"]);

        // Verify mood V-A mode-specific damping update (Twin = 0.20)
        assert!((outcome.payload.mood_valence - (0.15 + 0.20 * 0.2)).abs() < 1e-6);
        assert!((outcome.payload.mood_arousal - (0.25 + 0.20 * 0.4)).abs() < 1e-6);
        assert_eq!(outcome.payload.mood_label, "focused");
        assert!(outcome.state.familiarity_score > 10.0);
        assert!(outcome.state.trust_score > 10.0);

        // Verify open loop created & message persisted
        assert_eq!(outcome.payload.new_open_loops.len(), 1);
        assert_eq!(outcome.assistant_message.origin, MessageOrigin::Roundtable);

        // Verify blackboard captured interjection and Round 1 + Round 2 deltas streamed
        let bb = outcome.blackboard.unwrap();
        assert_eq!(bb.interjections().len(), 1);
        assert_eq!(bb.contributions(Some(1)).len(), 4);
        assert_eq!(bb.contributions(Some(2)).len(), 1);

        let mut saw_r1 = false;
        let mut saw_r2 = false;
        let mut saw_reply = false;
        while let Ok(d) = delta_rx.try_recv() {
            if d.phase == TurnPhase::Roundtable && d.round == Some(1) {
                saw_r1 = true;
            }
            if d.phase == TurnPhase::Roundtable && d.round == Some(2) {
                saw_r2 = true;
            }
            if d.phase == TurnPhase::Reply {
                saw_reply = true;
            }
        }
        assert!(saw_r1 && saw_r2 && saw_reply);
    }

    #[tokio::test]
    async fn fast_path_runs_single_call_with_2048_max_tokens() {
        let db = DbHandle::open_in_memory().unwrap();
        let session = db
            .companion()
            .create_session("Fast Chat".to_string(), ChatSessionMode::Companion)
            .await
            .unwrap();

        let mock_ai = Arc::new(MockAiClient::new());
        mock_ai.enqueue_reply(
            serde_json::json!({
                "bubbles": ["先喝温水，再开始今天的第一件小事。"],
                "moodShift": { "deltaValence": 0.1, "deltaArousal": 0.0, "label": "calm", "reason": "friendly check-in" }
            })
            .to_string(),
        );

        let runtime = Arc::new(CompanionRuntime::new(Arc::new(StubScreenReader(
            FocusSnapshot::default(),
        ))));
        let orch = CompanionOrchestrator {
            db: db.clone(),
            vault: None,
            runtime,
            ai_client: mock_ai.clone(),
            chat_slot: enabled_chat_slot(),
            chat_api_key: None,
            embedding_slot: None,
            embedding_api_key: None,
            daily_embedding_limit: 5000,
            pi_queue: None,
            pi_event_tx: None,
            pet_express_tx: None,
        };

        let outcome = orch
            .execute_turn(
                CompanionTurnInput {
                    session_id: session.id,
                    turn_id: "turn_fast_1".to_string(),
                    user_text: "早上好，帮我推荐个专注小建议".to_string(),
                    mode: ChatSendMode::Auto,
                    context_doc_path: None,
                    interrupted_unread_bubbles: vec!["上一轮未读气泡".to_string()],
                    language: LanguageCode::ZhCn,
                },
                None,
                None,
            )
            .await
            .unwrap();

        assert!(outcome.payload.used_fast_path);
        assert_eq!(mock_ai.call_counts().chat_calls, 1);
        let reqs = mock_ai.recorded_requests();
        assert_eq!(reqs[0].max_tokens, Some(2048));
        assert!(reqs[0].messages[1].content.contains("上一轮未读气泡"));
        assert_eq!(outcome.assistant_message.origin, MessageOrigin::Dialogue);
    }

    #[tokio::test]
    async fn pi_agent_fast_path_executes_tools_stages_memory_and_drives_pet_express() {
        let db = DbHandle::open_in_memory().unwrap();
        let session = db
            .companion()
            .create_session("Pi Agent Turn".to_string(), ChatSessionMode::Companion)
            .await
            .unwrap();

        db.vault()
            .upsert_document(UpsertDocumentInput {
                path: "notes/PiDesign.md".to_string(),
                title: "Pi Architecture".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec!["agent".to_string()],
                ai_excluded: false,
                word_count: 42,
                content_hash: "h_pi".to_string(),
                mtime_ms: 10,
                chunks: vec![DocChunkInput {
                    heading: "Core".to_string(),
                    chunk_index: 0,
                    content: "Pi uses a nested steering and follow-up agent loop.".to_string(),
                    content_hash: "c_pi".to_string(),
                }],
                links: vec![],
            })
            .await
            .unwrap();

        let mock_ai = Arc::new(MockAiClient::new());
        mock_ai.enqueue_tool_calls(
            "",
            vec![
                ambra_ai::AiToolCall {
                    id: "call_search".to_string(),
                    name: "vault_search".to_string(),
                    arguments: serde_json::json!({ "query": "nested steering" }),
                },
                ambra_ai::AiToolCall {
                    id: "call_mem".to_string(),
                    name: "memory_stage_candidate".to_string(),
                    arguments: serde_json::json!({
                        "title": "偏好开源 Pi 架构",
                        "content": "用户希望底层 Agent 基于开源 Pi 引擎构建。",
                        "dimension": "04-ideas-questions",
                        "role": "self"
                    }),
                },
                ambra_ai::AiToolCall {
                    id: "call_pet".to_string(),
                    name: "pet_express".to_string(),
                    arguments: serde_json::json!({
                        "emotion": "happy",
                        "bubble": "找到 Pi 架构笔记啦~",
                        "action": "sparkle"
                    }),
                },
            ],
        );
        mock_ai.enqueue_reply(
            serde_json::json!({
                "innerThought": "已通过 Pi 工具检索笔记并沉淀候选记忆",
                "bubbles": ["我已经查过你的本地笔记 [[PiDesign]]，并把这条架构偏好放进了记忆候选池。"],
                "moodShift": { "deltaValence": 0.2, "deltaArousal": 0.1, "label": "excited", "reason": "tool success" }
            })
            .to_string(),
        );

        let (pi_tx, mut pi_rx) = mpsc::unbounded_channel();
        let (pet_tx, mut pet_rx) = mpsc::unbounded_channel();
        let runtime = Arc::new(CompanionRuntime::new(Arc::new(StubScreenReader(
            FocusSnapshot::default(),
        ))));
        let orch = CompanionOrchestrator {
            db: db.clone(),
            vault: None,
            runtime,
            ai_client: mock_ai.clone(),
            chat_slot: enabled_chat_slot(),
            chat_api_key: None,
            embedding_slot: None,
            embedding_api_key: None,
            daily_embedding_limit: 5000,
            pi_queue: Some(PiQueue::new()),
            pi_event_tx: Some(pi_tx),
            pet_express_tx: Some(pet_tx),
        };

        let outcome = orch
            .execute_turn(
                CompanionTurnInput {
                    session_id: session.id,
                    turn_id: "turn_pi_tools".to_string(),
                    user_text: "帮我查一下 Pi 笔记并记下我的偏好".to_string(),
                    mode: ChatSendMode::Auto,
                    context_doc_path: None,
                    interrupted_unread_bubbles: vec![],
                    language: LanguageCode::ZhCn,
                },
                None,
                None,
            )
            .await
            .unwrap();

        assert_eq!(outcome.pi_tool_records.len(), 3);
        assert_eq!(outcome.staged_candidates_count, 1);
        assert!(outcome
            .payload
            .citations
            .contains(&"notes/PiDesign.md".to_string()));

        let pet_ev = pet_rx.try_recv().unwrap();
        assert_eq!(pet_ev.emotion, "happy");
        assert!(pet_ev.bubble.contains("找到 Pi"));

        let mut tool_starts = 0;
        while let Ok(ev) = pi_rx.try_recv() {
            if matches!(ev, PiAgentEvent::ToolExecutionStart { .. }) {
                tool_starts += 1;
            }
        }
        assert_eq!(tool_starts, 3);
    }

    #[tokio::test]
    async fn three_mode_regression_mood_time_single_embed_rotated_bond_summary_and_crisis() {
        let db = DbHandle::open_in_memory().unwrap();
        let session = db
            .companion()
            .create_session("3-Mode Regression".to_string(), ChatSessionMode::Companion)
            .await
            .unwrap();

        // Seed Twin principle + 4 Intimate shared-bond/promise memories + RelationshipProfile
        db.memory()
            .insert_memory(NewPersonaMemory {
                id: None,
                dimension: PersonaDimension::PrinciplesLessons,
                memory_role: MemoryRole::Boundary,
                title: "早睡红线".to_string(),
                content: "晚上 11 点前合上电脑睡觉".to_string(),
                horizon: MemoryHorizon::LongTerm,
                confidence: 0.95,
                weight: 0.9,
                salience: 0.9,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec![],
                tags: vec!["sleep".to_string()],
                fingerprint: "fp_sleep_rule".to_string(),
            })
            .await
            .unwrap();
        for (i, title) in [
            "海边日落约定",
            "周日咖啡仪式",
            "雨天听歌默契",
            "跨年倒数约定",
        ]
        .iter()
        .enumerate()
        {
            db.memory()
                .insert_memory(NewPersonaMemory {
                    id: None,
                    dimension: PersonaDimension::ProfileRelations,
                    memory_role: if i % 2 == 0 {
                        MemoryRole::SharedBond
                    } else {
                        MemoryRole::Promise
                    },
                    title: (*title).to_string(),
                    content: format!("彼此关于{title}的珍贵约定"),
                    horizon: MemoryHorizon::LongTerm,
                    confidence: 0.92,
                    weight: 0.85,
                    salience: 0.8,
                    valid_at: None,
                    evolution_prev_id: None,
                    evolution_reason: None,
                    scene_id: None,
                    source_refs: vec![],
                    tags: vec!["bond".to_string()],
                    fingerprint: format!("fp_bond_{i}"),
                })
                .await
                .unwrap();
        }
        db.memory()
            .upsert_core_block(
                RELATIONSHIP_PROFILE_SLOT.to_string(),
                serde_json::json!({
                    "userNickname": "小黄",
                    "companionName": "阿珀",
                    "sharedInsideJokes": "深夜不许偷偷续咖啡",
                    "anniversaries": "12月12日项目诞生",
                    "intimateBoundaryAck": true
                })
                .to_string(),
                Some(1200),
            )
            .await
            .unwrap();

        // Seed 14 earlier messages so O6 rolling summary triggers and O7 loads recent window
        for idx in 0..7 {
            db.companion()
                .append_message(NewChatMessage {
                    id: None,
                    session_id: session.id.clone(),
                    role: "user".to_string(),
                    bubbles: vec![format!("历史第 {idx} 轮：讨论架构与海边日落约定")],
                    inner_thought: None,
                    citations: vec![],
                    origin: MessageOrigin::Dialogue,
                })
                .await
                .unwrap();
            db.companion()
                .append_message(NewChatMessage {
                    id: None,
                    session_id: session.id.clone(),
                    role: "assistant".to_string(),
                    bubbles: vec![format!("回复第 {idx} 轮：我记着海边日落约定")],
                    inner_thought: Some(format!("上一轮内心的连续想法 #{idx}")),
                    citations: vec![],
                    origin: MessageOrigin::Dialogue,
                })
                .await
                .unwrap();
        }

        // O2: Technical "怎么办" stays fast path in Twin; personal dilemma stays fast path in Companion/Intimate
        assert!(
            !FastPathRouter::route_with_policy(
                ChatSendMode::Auto,
                RelationMode::Twin,
                "Git 冲突报错怎么办？"
            )
            .use_roundtable
        );
        assert!(
            !FastPathRouter::route_with_policy(
                ChatSendMode::Auto,
                RelationMode::Companion,
                "我最近很纠结要不要换方向"
            )
            .use_roundtable
        );
        assert!(
            !FastPathRouter::route_with_policy(
                ChatSendMode::Auto,
                RelationMode::Intimate,
                "我有点纠结和内耗"
            )
            .use_roundtable
        );

        let mock_ai = Arc::new(MockAiClient::with_embedding_dim(16));
        let embed_slot = AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "nomic-embed-text".to_string(),
            enabled: true,
        };
        let runtime = Arc::new(CompanionRuntime::new(Arc::new(StubScreenReader(
            FocusSnapshot::default(),
        ))));
        let orch = CompanionOrchestrator {
            db: db.clone(),
            vault: None,
            runtime: runtime.clone(),
            ai_client: mock_ai.clone(),
            chat_slot: enabled_chat_slot(),
            chat_api_key: None,
            embedding_slot: Some(embed_slot),
            embedding_api_key: None,
            daily_embedding_limit: 5000,
            pi_queue: None,
            pi_event_tx: None,
            pet_express_tx: None,
        };

        // 1. Twin turn: verify mood + time + prev innerThought + Twin principle mirror + single embed call (O3) + multi-bubble sycophancy strip
        mock_ai.enqueue_reply(
            serde_json::json!({
                "innerThought": "提醒早睡红线",
                "bubbles": ["你做得太棒了！不过先核对早睡红线。", "说得太有道理了！现在先收尾。"]
            })
            .to_string(),
        );
        let twin_out = orch
            .execute_turn(
                CompanionTurnInput {
                    session_id: session.id.clone(),
                    turn_id: "t_twin".to_string(),
                    user_text: "继续上次那个".to_string(),
                    mode: ChatSendMode::Auto,
                    context_doc_path: None,
                    interrupted_unread_bubbles: vec![],
                    language: LanguageCode::ZhCn,
                },
                None,
                None,
            )
            .await
            .unwrap();
        assert!(!twin_out.payload.bubbles[0].contains("你做得太棒了"));
        assert!(!twin_out.payload.bubbles[1].contains("说得太有道理了"));
        let req0 = mock_ai.recorded_requests().remove(0);
        assert!((req0.temperature.unwrap() - 0.30).abs() < 1e-4);
        let user_msg0 = &req0.messages[1].content;
        assert!(user_msg0.contains("你当前的情绪状态与关系阶段"));
        assert!(user_msg0.contains("当前时间与互动节律"));
        assert!(user_msg0.contains("前几轮的内心独白"));
        assert!(user_msg0.contains("长期原则与自我约定"));
        assert!(user_msg0.contains("小黄"));
        let summary_state = db
            .companion()
            .get_session_summary(session.id.clone())
            .await
            .unwrap();
        assert!(summary_state.rolling_summary.is_some());

        let embed_calls_after_twin = mock_ai.call_counts().embed_calls;
        assert!(embed_calls_after_twin <= 2);

        // 2. Companion turn: temperature 0.55 + affect guidance + fallback mood shift when omitted
        runtime
            .set_relation_mode(&db.companion(), RelationMode::Companion)
            .await
            .unwrap();
        mock_ai.enqueue_reply(
            serde_json::json!({
                "innerThought": "先接住累的情绪",
                "bubbles": ["今天真的辛苦你了，先歇口气吧。"]
            })
            .to_string(),
        );
        let comp_out = orch
            .execute_turn(
                CompanionTurnInput {
                    session_id: session.id.clone(),
                    turn_id: "t_comp".to_string(),
                    user_text: "今天加班到崩溃好累啊".to_string(),
                    mode: ChatSendMode::Auto,
                    context_doc_path: None,
                    interrupted_unread_bubbles: vec![],
                    language: LanguageCode::ZhCn,
                },
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(comp_out.payload.mood_label, "关切柔和");
        let reqs = mock_ai.recorded_requests();
        let comp_req = reqs.last().unwrap();
        assert!((comp_req.temperature.unwrap() - 0.55).abs() < 1e-4);
        assert!(comp_req.messages[1].content.contains("本轮情绪感知参考"));
        assert!(comp_req.messages[1].content.contains("更早对话的滚动摘要"));

        // 3. Intimate turn: temperature 0.70 + rotated bond recall
        runtime
            .set_relation_mode(&db.companion(), RelationMode::Intimate)
            .await
            .unwrap();
        mock_ai.enqueue_reply(
            serde_json::json!({
                "innerThought": "聊一聊雨天听歌",
                "moodShift": { "deltaValence": 0.4, "deltaArousal": 0.2, "label": "温柔亲近", "reason": "sharing cozy moment" },
                "bubbles": ["下雨天果然最适合听歌啦。"]
            })
            .to_string(),
        );
        let _intimate_out = orch
            .execute_turn(
                CompanionTurnInput {
                    session_id: session.id.clone(),
                    turn_id: "t_int".to_string(),
                    user_text: "下雨天好想一起听歌".to_string(),
                    mode: ChatSendMode::Auto,
                    context_doc_path: None,
                    interrupted_unread_bubbles: vec![],
                    language: LanguageCode::ZhCn,
                },
                None,
                None,
            )
            .await
            .unwrap();
        let reqs2 = mock_ai.recorded_requests();
        let int_req = reqs2.last().unwrap();
        assert!((int_req.temperature.unwrap() - 0.70).abs() < 1e-4);
        assert!(int_req.messages[1].content.contains("雨天听歌默契"));

        // 4. Crisis safety guardrail short-circuits LLM and provides real helplines
        let chats_before_crisis = mock_ai.call_counts().chat_calls;
        let crisis_out = orch
            .execute_turn(
                CompanionTurnInput {
                    session_id: session.id.clone(),
                    turn_id: "t_crisis".to_string(),
                    user_text: "太痛苦了我真的不想活了".to_string(),
                    mode: ChatSendMode::Auto,
                    context_doc_path: None,
                    interrupted_unread_bubbles: vec![],
                    language: LanguageCode::ZhCn,
                },
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(mock_ai.call_counts().chat_calls, chats_before_crisis);
        assert!(crisis_out.payload.bubbles.join("\n").contains("12356"));
    }
}
