use std::collections::HashSet;
use std::sync::Arc;
use std::sync::OnceLock;

use ambra_ai::{AiClient, AiSlotKind, ChatCompletionRequest, ChatMessageInput};
use ambra_core::config::{LanguageCode, RelationMode};
use ambra_core::dto::{
    AssistantTurnPayload, ChatMessageDto, ChatSendMode, CompanionStateDto, InnerMindRoleId,
    MemoryRole, MessageOrigin, SearchMode, TurnDeltaPayload, TurnPhase,
};
use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError};
use ambra_db::repos::companion_repo::NewChatMessage;
use ambra_db::DbHandle;
use ambra_memory::recall::{format_recalled_memory_annotation, recall_hybrid_with_client};
use ambra_pi_agent::{
    run_pi_agent_loop, PiAgentEvent, PiAgentLoopConfig, PiExecutedToolRecord, PiQueue,
    ToolExecutionMode, DEFAULT_PI_MAX_TURNS,
};
use ambra_vault::VaultEngine;
use chrono::Utc;
use regex::Regex;
use tokio::sync::mpsc;

use crate::blackboard::{BlackboardEvidenceItem, EvidenceSourceKind, InnerMindBlackboard};
use crate::cadence::{parse_structured_turn_output, StructuredTurnOutput};
use crate::loops::{create_loops_from_drafts, list_and_expire_loops};
use crate::mood::MoodSnapshot;
use crate::pi_tools::{
    build_ambra_pi_tools, AmbraPiPrivacyHooks, AmbraPiToolSideEffects, PetExpressPayload,
};
use crate::prompts::{
    build_companion_system_prompt, build_fast_path_system_prompt, build_roundtable_role_prompt,
    inner_mind_role_label, sanitize_turn_output,
};
use crate::state::CompanionRuntime;

pub const FAST_PATH_MAX_TOKENS: u32 = 2048;
const MAX_HISTORY_MESSAGES: usize = 8;
const ROUNDTABLE_ROLE_MAX_TOKENS: u32 = 420;
const ROUNDTABLE_SYNTHESIS_MAX_TOKENS: u32 = 1600;

const ROUNDTABLE_ROLES: [InnerMindRoleId; 4] = [
    InnerMindRoleId::ExperienceMemory,
    InnerMindRoleId::PsychologicalReflection,
    InnerMindRoleId::ProjectKnowledge,
    InnerMindRoleId::BlindSpotScrutiny,
];

fn dilemma_trigger_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:圆桌|内在议会|纠结|内耗|取舍|怎么选|怎么办|值不值得|为什么我总是)")
            .expect("valid dilemma regex")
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
    /// Routes `ChatSendMode::Auto` simple questions to fast path (`max_tokens = 2048`, `used_fast_path = true`)
    /// and escalates to 4-role Roundtable when `ChatSendMode::Roundtable` OR text matches dilemma/conflict regex.
    pub fn route(mode: ChatSendMode, user_text: &str) -> FastPathDecision {
        match mode {
            ChatSendMode::Roundtable => FastPathDecision {
                use_roundtable: true,
                used_fast_path: false,
                max_tokens: ROUNDTABLE_SYNTHESIS_MAX_TOKENS,
                reason: "explicit_roundtable",
            },
            ChatSendMode::Auto => {
                if dilemma_trigger_re().is_match(user_text) {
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
        let current_mood = MoodSnapshot::from(&decayed_state);

        let now = Utc::now();
        let open_loops = list_and_expire_loops(
            &companion_repo,
            Some(ambra_core::dto::OpenLoopStatus::Open),
            now,
        )
        .await?;
        let history = companion_repo
            .list_messages(input.session_id.clone())
            .await?;
        let core_blocks = self.db.memory().get_core_blocks().await?;

        let mut blackboard = InnerMindBlackboard::new(
            input.session_id.clone(),
            input.turn_id.clone(),
            query.to_string(),
        );
        self.gather_evidence(&input, relation_mode, &mut blackboard)
            .await?;

        let decision = FastPathRouter::route(input.mode, query);
        let mut verified_sources = blackboard.safe_evidence_refs();
        let pi_effects = AmbraPiToolSideEffects::default();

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
                    &core_blocks,
                    &open_loops,
                    &history,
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
                    &core_blocks,
                    &open_loops,
                    &history,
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
                0.0,
                0.0,
                current_mood.label.clone(),
                current_mood.reason.clone(),
            ),
        };

        let updated_state = self
            .runtime
            .commit_turn_mood_update(
                &companion_repo,
                &current_mood,
                delta_v,
                delta_a,
                next_label,
                next_reason,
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

    async fn gather_evidence(
        &self,
        input: &CompanionTurnInput,
        relation_mode: RelationMode,
        blackboard: &mut InnerMindBlackboard,
    ) -> Result<(), AmbraError> {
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

        if let Ok(recalled) = recall_hybrid_with_client(
            &self.db,
            embed_ctx,
            &input.user_text,
            6,
            None,
            Some(self.daily_embedding_limit),
        )
        .await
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

        // In Intimate mode, prioritize `shared-bond` and `promise` memories as bond anchors.
        if relation_mode == RelationMode::Intimate {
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
                    for mem in mems.into_iter().take(3) {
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
            }
        }

        // Always respect `exclude_ai_excluded = true` when recalling vault chunks!
        let mut query_vec: Option<Vec<f32>> = None;
        if let Some((client, slot, key)) = embed_ctx {
            if let Ok(mut vecs) = client.embed(slot, key, vec![input.user_text.clone()]).await {
                query_vec = vecs.pop().filter(|v| !v.is_empty());
            }
        }
        let search_mode = if query_vec.is_some() {
            SearchMode::Hybrid
        } else {
            SearchMode::Fts
        };
        if let Ok(hits) = self
            .db
            .vault()
            .search_chunks(
                input.user_text.clone(),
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

        // Cross-day semantic + FTS recall of screen activity blocks.
        if let Ok(screen_hits) = self
            .db
            .screen()
            .search_blocks_hybrid(input.user_text.clone(), query_vec, 3)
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

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_fast_path(
        &self,
        input: &CompanionTurnInput,
        relation_mode: RelationMode,
        core_blocks: &[ambra_core::dto::CoreMemoryBlockDto],
        open_loops: &[ambra_core::dto::OpenLoopDto],
        history: &[ChatMessageDto],
        blackboard: &InnerMindBlackboard,
        max_tokens: u32,
        delta_tx: Option<&mpsc::UnboundedSender<TurnDeltaPayload>>,
        pi_effects: &AmbraPiToolSideEffects,
    ) -> Result<(StructuredTurnOutput, Vec<PiExecutedToolRecord>), AmbraError> {
        let system_prompt = build_fast_path_system_prompt(relation_mode, input.language);
        let user_prompt =
            build_turn_context_prompt(input, core_blocks, open_loops, history, blackboard, None);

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
                temperature: Some(0.45),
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
        core_blocks: &[ambra_core::dto::CoreMemoryBlockDto],
        open_loops: &[ambra_core::dto::OpenLoopDto],
        history: &[ChatMessageDto],
        mut blackboard: InnerMindBlackboard,
        delta_tx: Option<&mpsc::UnboundedSender<TurnDeltaPayload>>,
        interjection_rx: &mut Option<&mut mpsc::Receiver<String>>,
    ) -> Result<(StructuredTurnOutput, InnerMindBlackboard), AmbraError> {
        drain_interjections(interjection_rx, &mut blackboard);
        let evidence_block = blackboard.format_safe_evidence_for_prompt();
        let safe_refs = blackboard.safe_evidence_refs();

        // Round 1: All 4 Inner Council roles examine the evidence & active context.
        for role in ROUNDTABLE_ROLES {
            drain_interjections(interjection_rx, &mut blackboard);
            let interjections_str = format_interjections(blackboard.interjections());
            let role_prompt = build_roundtable_role_prompt(
                role,
                1,
                &input.user_text,
                &evidence_block,
                "",
                &interjections_str,
            );
            let req = ChatCompletionRequest {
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
            };

            let resp = self
                .stream_completion_with_deltas(
                    req,
                    &input.turn_id,
                    TurnPhase::Roundtable,
                    Some(role),
                    Some(1),
                    delta_tx,
                )
                .await?;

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
            core_blocks,
            open_loops,
            history,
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
            temperature: Some(0.4),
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

fn build_turn_context_prompt(
    input: &CompanionTurnInput,
    core_blocks: &[ambra_core::dto::CoreMemoryBlockDto],
    open_loops: &[ambra_core::dto::OpenLoopDto],
    history: &[ChatMessageDto],
    blackboard: &InnerMindBlackboard,
    roundtable_section: Option<&str>,
) -> String {
    let mut sections = Vec::new();

    let non_empty_blocks: Vec<String> = core_blocks
        .iter()
        .filter(|b| !b.content.trim().is_empty())
        .map(|b| format!("- {}: {}", b.slot, b.content.trim()))
        .collect();
    if !non_empty_blocks.is_empty() {
        sections.push(format!("## 核心记忆槽位\n{}", non_empty_blocks.join("\n")));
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

    if !open_loops.is_empty() {
        let loops_text = open_loops
            .iter()
            .take(5)
            .map(|l| format!("- {}：{}", l.topic, l.detail))
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!("## 当前未完结跟进项 (Open Loops)\n{loops_text}"));
    }

    let recent_msgs: Vec<String> = history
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

        // Verify mood V-A 0.35 damping update
        assert!((outcome.payload.mood_valence - (0.15 + 0.35 * 0.2)).abs() < 1e-6);
        assert!((outcome.payload.mood_arousal - (0.25 + 0.35 * 0.4)).abs() < 1e-6);
        assert_eq!(outcome.payload.mood_label, "focused");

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
}
