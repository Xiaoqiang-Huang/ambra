use std::collections::HashSet;
use std::sync::Arc;

use ambra_companion::council::RELATIONSHIP_PROFILE_SLOT;
use ambra_companion::{
    list_and_expire_loops, parse_open_loop_status_filter, resolve_open_loop, CompanionOrchestrator,
    CompanionTurnInput, FastPathRouter, PetExpressPayload,
};
use ambra_core::config::RelationMode;
use ambra_core::dto::{
    AssistantTurnPayload, CandidateStatus, ChatMessageDto, ChatSendMode, ChatSessionDto,
    ChatSessionMode, CompanionStateDto, MemoryCandidatesUpdatedPayload, MessageOrigin, OpenLoopDto,
    OpenLoopStatus, QuickCaptureReceipt, RelationshipProfileDto, SendMessageReceipt,
    TurnCancelledPayload, TurnDeltaPayload, TurnErrorDetail, TurnErrorPayload,
    VaultIndexUpdatedPayload,
};
use ambra_core::{new_prefixed_id, AiProviderKind, AmbraError};
use ambra_db::repos::companion_repo::NewChatMessage;
use ambra_pi_agent::{PiAgentEvent, PiQueue};
use ambra_vault::parse_document;
use chrono::{Local, Utc};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{mpsc, oneshot};

use crate::secrets::slot_secret_account;
use crate::state::{parsed_to_upsert_input, ActiveTurnHandle, AppState};

const INTERJECTION_CHANNEL_CAPACITY: usize = 16;

#[derive(Debug, Clone)]
pub enum CompanionTurnEvent {
    Delta(TurnDeltaPayload),
    Complete(AssistantTurnPayload),
    Error(TurnErrorPayload),
    Cancelled(TurnCancelledPayload),
    StateUpdated(CompanionStateDto),
}

fn emit_companion_event(
    app_handle: Option<&AppHandle>,
    sink: Option<&mpsc::UnboundedSender<CompanionTurnEvent>>,
    event: CompanionTurnEvent,
) {
    if let Some(tx) = sink {
        let _ = tx.send(event.clone());
    }
    if let Some(handle) = app_handle {
        match event {
            CompanionTurnEvent::Delta(p) => {
                let _ = handle.emit("chat:turn-delta", p);
            }
            CompanionTurnEvent::Complete(p) => {
                let _ = handle.emit("chat:turn-complete", p);
            }
            CompanionTurnEvent::Error(p) => {
                let _ = handle.emit("chat:turn-error", p);
            }
            CompanionTurnEvent::Cancelled(p) => {
                let _ = handle.emit("chat:turn-cancelled", p);
            }
            CompanionTurnEvent::StateUpdated(p) => {
                let _ = handle.emit("companion:state-updated", p);
            }
        }
    }
}

fn error_detail_from_ambra(err: &AmbraError) -> TurnErrorDetail {
    if let Ok(val) = serde_json::to_value(err) {
        let code = val
            .get("code")
            .and_then(|v| v.as_str())
            .unwrap_or("AiProvider")
            .to_string();
        let message = val
            .get("message")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| err.to_string());
        return TurnErrorDetail { code, message };
    }
    TurnErrorDetail {
        code: "AiProvider".to_string(),
        message: err.to_string(),
    }
}

#[tauri::command]
pub async fn chat_list_sessions(
    state: State<'_, AppState>,
) -> Result<Vec<ChatSessionDto>, AmbraError> {
    state.chat_list_sessions().await
}

#[tauri::command]
pub async fn chat_create_session(
    state: State<'_, AppState>,
    title: Option<String>,
    mode: Option<ChatSessionMode>,
) -> Result<ChatSessionDto, AmbraError> {
    state.chat_create_session(title, mode).await
}

#[tauri::command]
pub async fn chat_get_messages(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<ChatMessageDto>, AmbraError> {
    state.chat_get_messages(session_id).await
}

#[tauri::command]
pub async fn chat_send_message(
    state: State<'_, AppState>,
    app: AppHandle,
    session_id: String,
    text: String,
    mode: ChatSendMode,
    context_doc_path: Option<String>,
    interrupted_unread_bubbles: Option<Vec<String>>,
) -> Result<SendMessageReceipt, AmbraError> {
    state
        .chat_send_message_with_sink(
            session_id,
            text,
            mode,
            context_doc_path,
            interrupted_unread_bubbles.unwrap_or_default(),
            Some(&app),
            None,
        )
        .await
}

#[tauri::command]
pub async fn chat_interject_roundtable(
    state: State<'_, AppState>,
    turn_id: String,
    text: String,
) -> Result<(), AmbraError> {
    state.chat_interject_roundtable(turn_id, text)
}

#[tauri::command]
pub async fn chat_steer_turn(
    state: State<'_, AppState>,
    turn_id: String,
    text: String,
) -> Result<(), AmbraError> {
    state.chat_steer_turn(turn_id, text)
}

#[tauri::command]
pub async fn chat_followup_turn(
    state: State<'_, AppState>,
    turn_id: String,
    text: String,
) -> Result<(), AmbraError> {
    state.chat_followup_turn(turn_id, text)
}

#[tauri::command]
pub async fn chat_cancel_turn(
    state: State<'_, AppState>,
    app: AppHandle,
    turn_id: String,
) -> Result<(), AmbraError> {
    state.chat_cancel_turn_with_sink(turn_id, Some(&app), None)
}

#[tauri::command]
pub async fn companion_get_state(
    state: State<'_, AppState>,
) -> Result<CompanionStateDto, AmbraError> {
    state.companion_get_state().await
}

#[tauri::command]
pub async fn companion_set_mode(
    state: State<'_, AppState>,
    app: AppHandle,
    relation_mode: RelationMode,
) -> Result<CompanionStateDto, AmbraError> {
    state
        .companion_set_mode_with_sink(relation_mode, Some(&app), None)
        .await
}

#[tauri::command]
pub async fn companion_list_open_loops(
    state: State<'_, AppState>,
    status: Option<String>,
) -> Result<Vec<OpenLoopDto>, AmbraError> {
    state.companion_list_open_loops(status).await
}

#[tauri::command]
pub async fn companion_resolve_loop(
    state: State<'_, AppState>,
    loop_id: String,
    status: OpenLoopStatus,
) -> Result<(), AmbraError> {
    state.companion_resolve_loop(loop_id, status).await
}

#[tauri::command]
pub async fn companion_record_pet_interaction(
    state: State<'_, AppState>,
    app: AppHandle,
    kind: String,
) -> Result<CompanionStateDto, AmbraError> {
    state
        .companion_record_pet_interaction_with_sink(&kind, Some(&app), None)
        .await
}

#[tauri::command]
pub async fn companion_get_relationship_profile(
    state: State<'_, AppState>,
) -> Result<RelationshipProfileDto, AmbraError> {
    state.companion_get_relationship_profile().await
}

#[tauri::command]
pub async fn companion_save_relationship_profile(
    state: State<'_, AppState>,
    profile: RelationshipProfileDto,
) -> Result<RelationshipProfileDto, AmbraError> {
    state.companion_save_relationship_profile(profile).await
}

#[tauri::command]
pub async fn quick_capture_save(
    state: State<'_, AppState>,
    app: AppHandle,
    text: String,
    tags: Option<Vec<String>>,
) -> Result<QuickCaptureReceipt, AmbraError> {
    state.quick_capture_save(text, tags, Some(&app)).await
}

impl AppState {
    pub async fn chat_list_sessions(&self) -> Result<Vec<ChatSessionDto>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        runtime.db.companion().list_sessions().await
    }

    pub async fn chat_create_session(
        &self,
        title: Option<String>,
        mode: Option<ChatSessionMode>,
    ) -> Result<ChatSessionDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let session_mode = mode.unwrap_or(ChatSessionMode::Companion);
        let resolved_title = title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| match session_mode {
                ChatSessionMode::Roundtable => "内在议会圆桌".to_string(),
                ChatSessionMode::Proactive => "主动关怀对话".to_string(),
                ChatSessionMode::Companion => "Ambra 对话".to_string(),
            });
        runtime
            .db
            .companion()
            .create_session(resolved_title, session_mode)
            .await
    }

    pub async fn chat_get_messages(
        &self,
        session_id: String,
    ) -> Result<Vec<ChatMessageDto>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        if runtime
            .db
            .companion()
            .get_session(session_id.clone())
            .await?
            .is_none()
        {
            return Err(AmbraError::Validation(format!(
                "Chat session '{session_id}' not found"
            )));
        }
        runtime.db.companion().list_messages(session_id).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn chat_send_message_with_sink(
        &self,
        session_id: String,
        text: String,
        mode: ChatSendMode,
        context_doc_path: Option<String>,
        interrupted_unread_bubbles: Vec<String>,
        app_handle: Option<&AppHandle>,
        event_sink: Option<mpsc::UnboundedSender<CompanionTurnEvent>>,
    ) -> Result<SendMessageReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let clean_text = text.trim().to_string();
        if clean_text.is_empty() {
            return Err(AmbraError::Validation(
                "Chat message text cannot be empty".to_string(),
            ));
        }

        if runtime
            .db
            .companion()
            .get_session(session_id.clone())
            .await?
            .is_none()
        {
            return Err(AmbraError::Validation(format!(
                "Chat session '{session_id}' not found"
            )));
        }

        let current_mode = runtime
            .db
            .companion()
            .get_state()
            .await
            .map(|s| s.relation_mode)
            .unwrap_or(RelationMode::Twin);
        let decision = FastPathRouter::route_with_policy(mode, current_mode, &clean_text);
        let user_origin = if decision.use_roundtable {
            MessageOrigin::Roundtable
        } else {
            MessageOrigin::Dialogue
        };

        runtime
            .db
            .companion()
            .append_message(NewChatMessage {
                id: None,
                session_id: session_id.clone(),
                role: "user".to_string(),
                bubbles: vec![clean_text.clone()],
                inner_thought: None,
                citations: Vec::new(),
                origin: user_origin,
            })
            .await?;

        let config = self.get_config().await;
        let chat_slot = config.ai_slots.chat.clone();
        let chat_api_key = slot_secret_account("chat")
            .ok()
            .and_then(|acc| self.secret_store.get_secret(&acc).ok().flatten());
        let embedding_slot = if config.ai_slots.embedding.enabled
            && config.ai_slots.embedding.provider != AiProviderKind::Disabled
            && !config.ai_slots.embedding.model.trim().is_empty()
        {
            Some(config.ai_slots.embedding.clone())
        } else {
            None
        };
        let embedding_api_key = embedding_slot.as_ref().and_then(|_| {
            slot_secret_account("embedding")
                .ok()
                .and_then(|acc| self.secret_store.get_secret(&acc).ok().flatten())
        });

        let turn_id = new_prefixed_id("turn");
        let (interjection_tx, mut interjection_rx) =
            mpsc::channel::<String>(INTERJECTION_CHANNEL_CAPACITY);
        let pi_queue = PiQueue::new();
        let (pi_event_tx, mut pi_event_rx) = mpsc::unbounded_channel::<PiAgentEvent>();
        let (pet_express_tx, mut pet_express_rx) = mpsc::unbounded_channel::<PetExpressPayload>();
        let (ready_tx, ready_rx) = oneshot::channel::<()>();

        let orchestrator = CompanionOrchestrator {
            db: runtime.db.clone(),
            vault: Some(runtime.vault.clone()),
            runtime: Arc::clone(&self.companion),
            ai_client: Arc::clone(&self.ai_client),
            chat_slot,
            chat_api_key,
            embedding_slot,
            embedding_api_key,
            daily_embedding_limit: config.budgets.daily_embedding_limit,
            pi_queue: Some(pi_queue.clone()),
            pi_event_tx: Some(pi_event_tx),
            pet_express_tx: Some(pet_express_tx),
        };

        let task_turn_id = turn_id.clone();
        let task_session_id = session_id.clone();
        let task_registry = Arc::clone(&self.turn_registry);
        let task_app_handle = app_handle.cloned();
        let task_sink = event_sink.clone();
        let task_state = self.clone();
        let task_db = runtime.db.clone();
        let language = config.language;

        let join_handle = tokio::spawn(async move {
            let _ = ready_rx.await;

            let (delta_tx, mut delta_rx) = mpsc::unbounded_channel::<TurnDeltaPayload>();
            let fwd_app = task_app_handle.clone();
            let fwd_sink = task_sink.clone();
            let delta_fwd = tokio::spawn(async move {
                while let Some(delta) = delta_rx.recv().await {
                    emit_companion_event(
                        fwd_app.as_ref(),
                        fwd_sink.as_ref(),
                        CompanionTurnEvent::Delta(delta),
                    );
                }
            });

            let pi_app = task_app_handle.clone();
            let pi_fwd = tokio::spawn(async move {
                while let Some(ev) = pi_event_rx.recv().await {
                    if let Some(ref handle) = pi_app {
                        let _ = handle.emit("pi:agent-event", ev);
                    }
                }
            });

            let pet_app = task_app_handle.clone();
            let pet_fwd = tokio::spawn(async move {
                while let Some(pet_ev) = pet_express_rx.recv().await {
                    if let Some(ref handle) = pet_app {
                        let _ = handle.emit("pet:express", pet_ev);
                    }
                }
            });

            let result = orchestrator
                .execute_turn(
                    CompanionTurnInput {
                        session_id: task_session_id.clone(),
                        turn_id: task_turn_id.clone(),
                        user_text: clean_text,
                        mode,
                        context_doc_path,
                        interrupted_unread_bubbles,
                        language,
                    },
                    Some(&delta_tx),
                    Some(&mut interjection_rx),
                )
                .await;

            drop(delta_tx);
            drop(orchestrator);
            let _ = delta_fwd.await;
            let _ = pi_fwd.await;
            let _ = pet_fwd.await;
            task_registry.remove(&task_turn_id);

            match result {
                Ok(outcome) => {
                    if !outcome.written_vault_paths.is_empty() {
                        if let Some(ref handle) = task_app_handle {
                            let _ = handle.emit(
                                "vault:index-updated",
                                VaultIndexUpdatedPayload {
                                    changed_paths: outcome.written_vault_paths.clone(),
                                    removed_paths: Vec::new(),
                                },
                            );
                        }
                        task_state.spawn_background_embedding(&task_db);
                    }
                    if outcome.staged_candidates_count > 0 {
                        if let Some(ref handle) = task_app_handle {
                            if let Ok(pending) = task_db
                                .memory()
                                .list_candidates(Some(CandidateStatus::Pending))
                                .await
                            {
                                let _ = handle.emit(
                                    "memory:candidates-updated",
                                    MemoryCandidatesUpdatedPayload {
                                        pending_count: pending.len(),
                                    },
                                );
                            }
                        }
                    }
                    emit_companion_event(
                        task_app_handle.as_ref(),
                        task_sink.as_ref(),
                        CompanionTurnEvent::Complete(outcome.payload),
                    );
                    emit_companion_event(
                        task_app_handle.as_ref(),
                        task_sink.as_ref(),
                        CompanionTurnEvent::StateUpdated(outcome.state),
                    );
                }
                Err(err) => {
                    emit_companion_event(
                        task_app_handle.as_ref(),
                        task_sink.as_ref(),
                        CompanionTurnEvent::Error(TurnErrorPayload {
                            turn_id: task_turn_id,
                            session_id: task_session_id,
                            error: error_detail_from_ambra(&err),
                        }),
                    );
                }
            }
        });

        self.turn_registry.register(
            turn_id.clone(),
            ActiveTurnHandle {
                session_id,
                abort_handle: Some(join_handle.abort_handle()),
                interjection_tx: if decision.use_roundtable {
                    Some(interjection_tx)
                } else {
                    None
                },
                pi_queue: if decision.use_roundtable {
                    None
                } else {
                    Some(pi_queue)
                },
            },
        );
        let _ = ready_tx.send(());

        Ok(SendMessageReceipt { turn_id })
    }

    pub fn chat_interject_roundtable(
        &self,
        turn_id: String,
        text: String,
    ) -> Result<(), AmbraError> {
        let clean = text.trim().to_string();
        if clean.is_empty() {
            return Err(AmbraError::Validation(
                "Interjection text cannot be empty".to_string(),
            ));
        }
        self.turn_registry.interject(&turn_id, clean)
    }

    pub fn chat_steer_turn(&self, turn_id: String, text: String) -> Result<(), AmbraError> {
        let clean = text.trim().to_string();
        if clean.is_empty() {
            return Err(AmbraError::Validation(
                "Steering message cannot be empty".to_string(),
            ));
        }
        self.turn_registry.steer(&turn_id, clean)
    }

    pub fn chat_followup_turn(&self, turn_id: String, text: String) -> Result<(), AmbraError> {
        let clean = text.trim().to_string();
        if clean.is_empty() {
            return Err(AmbraError::Validation(
                "Follow-up message cannot be empty".to_string(),
            ));
        }
        self.turn_registry.follow_up(&turn_id, clean)
    }

    pub fn chat_cancel_turn_with_sink(
        &self,
        turn_id: String,
        app_handle: Option<&AppHandle>,
        event_sink: Option<&mpsc::UnboundedSender<CompanionTurnEvent>>,
    ) -> Result<(), AmbraError> {
        if let Some(session_id) = self.turn_registry.cancel_with_session(&turn_id) {
            emit_companion_event(
                app_handle,
                event_sink,
                CompanionTurnEvent::Cancelled(TurnCancelledPayload {
                    turn_id,
                    session_id,
                }),
            );
        }
        Ok(())
    }

    pub async fn companion_get_state(&self) -> Result<CompanionStateDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        self.companion
            .load_decayed_state(&runtime.db.companion())
            .await
    }

    pub async fn companion_set_mode_with_sink(
        &self,
        relation_mode: RelationMode,
        app_handle: Option<&AppHandle>,
        event_sink: Option<&mpsc::UnboundedSender<CompanionTurnEvent>>,
    ) -> Result<CompanionStateDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let updated = self
            .companion
            .set_relation_mode(&runtime.db.companion(), relation_mode)
            .await?;

        let _ = self
            .update_config_with_patch(serde_json::json!({
                "companion": { "relationMode": relation_mode }
            }))
            .await;

        let identity_summary = match relation_mode {
            RelationMode::Twin => {
                "当前关系模式：清醒分身（Twin）— 坦诚直率、不谄媚，以个人笔记与长期记忆为基础做结构化洞察与盲区提醒。"
            }
            RelationMode::Companion => {
                "当前关系模式：温暖伙伴（Companion）— 先接住情绪与感受，再以温和自然的节奏陪伴与拆解问题。"
            }
            RelationMode::Intimate => {
                "当前关系模式：深度亲密（Intimate）— 重视共同记忆、默契梗与长期约定，在健康边界内保持真诚深度的情感连接。"
            }
        };
        let _ = runtime
            .db
            .memory()
            .upsert_core_block(
                "persona_identity".to_string(),
                identity_summary.to_string(),
                Some(600),
            )
            .await;

        emit_companion_event(
            app_handle,
            event_sink,
            CompanionTurnEvent::StateUpdated(updated.clone()),
        );
        Ok(updated)
    }

    pub async fn companion_list_open_loops(
        &self,
        status: Option<String>,
    ) -> Result<Vec<OpenLoopDto>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let parsed = parse_open_loop_status_filter(status.as_deref())?;
        list_and_expire_loops(&runtime.db.companion(), parsed, Utc::now()).await
    }

    pub async fn companion_resolve_loop(
        &self,
        loop_id: String,
        status: OpenLoopStatus,
    ) -> Result<(), AmbraError> {
        let runtime = self.require_active_vault().await?;
        resolve_open_loop(&runtime.db.companion(), &loop_id, status).await?;
        if status == OpenLoopStatus::Resolved {
            let _ = runtime
                .db
                .companion()
                .record_pet_interaction(0, 0.3, 0.8)
                .await;
        }
        Ok(())
    }

    pub async fn companion_record_pet_interaction_with_sink(
        &self,
        kind: &str,
        app_handle: Option<&AppHandle>,
        event_sink: Option<&mpsc::UnboundedSender<CompanionTurnEvent>>,
    ) -> Result<CompanionStateDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let (delta_aff, delta_fam, delta_trust) = match kind.trim() {
            "pat" => (2u32, 0.4, 0.2),
            "poke" | "pass" => (1u32, 0.25, 0.1),
            "pomodoro" => (10u32, 1.2, 1.0),
            other => {
                return Err(AmbraError::Validation(format!(
                    "Unknown pet interaction kind '{other}'; expected pat, poke, pass, or pomodoro"
                )));
            }
        };
        let updated = runtime
            .db
            .companion()
            .record_pet_interaction(delta_aff, delta_fam, delta_trust)
            .await?;
        emit_companion_event(
            app_handle,
            event_sink,
            CompanionTurnEvent::StateUpdated(updated.clone()),
        );
        Ok(updated)
    }

    pub async fn companion_get_relationship_profile(
        &self,
    ) -> Result<RelationshipProfileDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let blocks = runtime.db.memory().get_core_blocks().await?;
        let raw = blocks
            .into_iter()
            .find(|b| b.slot == RELATIONSHIP_PROFILE_SLOT)
            .map(|b| b.content)
            .unwrap_or_default();
        Ok(serde_json::from_str::<RelationshipProfileDto>(&raw).unwrap_or_default())
    }

    pub async fn companion_save_relationship_profile(
        &self,
        profile: RelationshipProfileDto,
    ) -> Result<RelationshipProfileDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let cleaned = RelationshipProfileDto {
            user_nickname: profile.user_nickname.trim().chars().take(40).collect(),
            companion_name: profile.companion_name.trim().chars().take(40).collect(),
            shared_inside_jokes: profile
                .shared_inside_jokes
                .trim()
                .chars()
                .take(300)
                .collect(),
            anniversaries: profile.anniversaries.trim().chars().take(300).collect(),
            intimate_boundary_ack: profile.intimate_boundary_ack,
        };
        let serialized = serde_json::to_string(&cleaned).map_err(|e| {
            AmbraError::Validation(format!("Failed to serialize relationship profile: {e}"))
        })?;
        runtime
            .db
            .memory()
            .upsert_core_block(
                RELATIONSHIP_PROFILE_SLOT.to_string(),
                serialized,
                Some(1200),
            )
            .await?;
        Ok(cleaned)
    }

    pub async fn quick_capture_save(
        &self,
        text: String,
        tags: Option<Vec<String>>,
        app_handle: Option<&AppHandle>,
    ) -> Result<QuickCaptureReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let clean_text = text.trim();
        if clean_text.is_empty() {
            return Err(AmbraError::Validation(
                "Quick capture text cannot be empty".to_string(),
            ));
        }

        let now_local = Local::now();
        let date_str = now_local.format("%Y-%m-%d").to_string();
        let time_str = now_local.format("%H:%M:%S").to_string();
        let saved_at = Utc::now().to_rfc3339();
        let rel_path = format!("Inbox/QuickCapture-{date_str}.md");

        let mut clean_tags: Vec<String> = Vec::new();
        let mut seen_tags = HashSet::new();
        for raw_tag in tags.unwrap_or_default() {
            let trimmed = raw_tag.trim().trim_start_matches('#');
            if !trimmed.is_empty() && seen_tags.insert(trimmed.to_lowercase()) {
                clean_tags.push(trimmed.to_string());
            }
        }

        let inline_tags = if clean_tags.is_empty() {
            String::new()
        } else {
            let formatted: Vec<String> = clean_tags.iter().map(|t| format!("#{t}")).collect();
            format!(" {}", formatted.join(" "))
        };
        let entry_line = format!("- **{time_str}** {clean_text}{inline_tags}");

        let next_content = match runtime.vault.read_raw(&rel_path) {
            Ok((existing, _)) => {
                let base = existing.trim_end();
                format!("{base}\n{entry_line}\n")
            }
            Err(_) => {
                format!(
                    "---\ntitle: Quick Capture {date_str}\ntags: [quick-capture]\n---\n\n# Quick Capture · {date_str}\n\n{entry_line}\n"
                )
            }
        };

        let receipt = runtime.vault.write_atomic(&rel_path, &next_content)?;
        let all_paths = runtime.vault.list_markdown_paths()?;
        let parsed = parse_document(&receipt.path, &next_content, receipt.mtime_ms, &all_paths);
        let doc_path = parsed.path.clone();

        runtime
            .db
            .vault()
            .upsert_document(parsed_to_upsert_input(parsed))
            .await?;

        if let Some(handle) = app_handle {
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths: vec![doc_path.clone()],
                    removed_paths: Vec::new(),
                },
            );
        }

        self.spawn_background_embedding(&runtime.db);

        Ok(QuickCaptureReceipt {
            path: doc_path,
            saved_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use ambra_ai::{
        AiClient, ChatCompletionRequest, ChatCompletionResponse, ConnectionTestResult,
        MockAiClient, OllamaModelInfo,
    };
    use ambra_core::dto::{SearchMode, TurnPhase};
    use ambra_core::{AiSlotConfig, AppPaths};
    use std::future::Future;
    use std::pin::Pin;
    use tempfile::tempdir;
    use tokio::sync::Notify;

    use crate::secrets::MemoryKeyringStore;

    fn test_paths(base: &Path) -> AppPaths {
        let exe_dir = base.join("bin");
        let app_data = base.join("AppData");
        let local_app_data = base.join("LocalAppData");
        std::fs::create_dir_all(&exe_dir).unwrap();
        AppPaths::resolve(&exe_dir, &app_data, &local_app_data)
    }

    fn setup_state(base: &Path) -> (AppState, Arc<MockAiClient>) {
        let mock_ai = Arc::new(MockAiClient::with_embedding_dim(32));
        let keyring = Arc::new(MemoryKeyringStore::new());
        let state =
            AppState::load_or_init_with(test_paths(base), mock_ai.clone(), keyring).unwrap();
        (state, mock_ai)
    }

    async fn configure_chat_slot(state: &AppState) {
        state
            .update_config_with_patch(serde_json::json!({
                "aiSlots": {
                    "chat": {
                        "provider": "ollama",
                        "baseUrl": "http://127.0.0.1:11434",
                        "model": "qwen2.5:7b",
                        "enabled": true
                    }
                }
            }))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn chat_send_message_roundtable_interjection_open_loops_and_mode_work() {
        let tmp = tempdir().unwrap();
        let (state, mock_ai) = setup_state(tmp.path());
        let vault_dir = tmp.path().join("CompanionVault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        // Unconfigured AI slot emits chat:turn-error cleanly
        let session = state
            .chat_create_session(Some("Main Session".to_string()), None)
            .await
            .unwrap();
        let (err_tx, mut err_rx) = mpsc::unbounded_channel();
        let err_receipt = state
            .chat_send_message_with_sink(
                session.id.clone(),
                "你好".to_string(),
                ChatSendMode::Auto,
                None,
                vec![],
                None,
                Some(err_tx),
            )
            .await
            .unwrap();
        let mut saw_error = None;
        while let Ok(Some(ev)) =
            tokio::time::timeout(std::time::Duration::from_secs(2), err_rx.recv()).await
        {
            if let CompanionTurnEvent::Error(payload) = ev {
                saw_error = Some(payload);
                break;
            }
        }
        let err_payload = saw_error.expect("expected chat:turn-error when AI unconfigured");
        assert_eq!(err_payload.turn_id, err_receipt.turn_id);
        assert_eq!(err_payload.error.code, "AiProvider");
        assert_eq!(state.turn_registry.active_count(), 0);

        // Configure chat slot and run fast-path + mode switch + open loop resolution
        configure_chat_slot(&state).await;
        let updated_state = state
            .companion_set_mode_with_sink(RelationMode::Companion, None, None)
            .await
            .unwrap();
        assert_eq!(updated_state.relation_mode, RelationMode::Companion);
        assert_eq!(
            state.companion_get_state().await.unwrap().relation_mode,
            RelationMode::Companion
        );

        mock_ai.enqueue_reply(
            serde_json::json!({
                "innerThought": "先共情，再给小步建议",
                "moodShift": { "deltaValence": 0.3, "deltaArousal": 0.1, "label": "warm", "reason": "good conversation" },
                "bubbles": ["听起来今天确实挺累的。", "先喝口水休息十分钟再看。"],
                "newOpenLoops": [
                    { "topic": "睡前复盘", "detail": "确认今晚 11 点前休息", "emotionalWeight": 0.7, "dueAfterHours": 4 }
                ]
            })
            .to_string(),
        );

        let (ok_tx, mut ok_rx) = mpsc::unbounded_channel();
        let ok_receipt = state
            .chat_send_message_with_sink(
                session.id.clone(),
                "今天有点累，推荐个休息建议".to_string(),
                ChatSendMode::Auto,
                None,
                vec![],
                None,
                Some(ok_tx),
            )
            .await
            .unwrap();

        let mut saw_delta = false;
        let mut completed = None;
        while let Ok(Some(ev)) =
            tokio::time::timeout(std::time::Duration::from_secs(3), ok_rx.recv()).await
        {
            match ev {
                CompanionTurnEvent::Delta(d) if d.phase == TurnPhase::Reply => {
                    saw_delta = true;
                }
                CompanionTurnEvent::Complete(p) => {
                    completed = Some(p);
                    break;
                }
                CompanionTurnEvent::Error(e) => panic!("unexpected turn error: {e:?}"),
                _ => {}
            }
        }
        let done = completed.expect("expected chat:turn-complete");
        assert_eq!(done.turn_id, ok_receipt.turn_id);
        assert!(done.used_fast_path);
        assert!(saw_delta);
        assert_eq!(done.bubbles.len(), 2);
        assert_eq!(done.new_open_loops.len(), 1);

        let messages = state.chat_get_messages(session.id.clone()).await.unwrap();
        assert_eq!(messages.len(), 3); // 1 failed user msg + 1 ok user msg + 1 assistant msg

        let loops = state
            .companion_list_open_loops(Some("open".to_string()))
            .await
            .unwrap();
        assert_eq!(loops.len(), 1);
        state
            .companion_resolve_loop(loops[0].id.clone(), OpenLoopStatus::Resolved)
            .await
            .unwrap();
        assert!(state
            .companion_list_open_loops(Some("open".to_string()))
            .await
            .unwrap()
            .is_empty());

        // Pet interaction persistence (B6) & relationship profile save/get roundtrip
        let after_pat = state
            .companion_record_pet_interaction_with_sink("pat", None, None)
            .await
            .unwrap();
        assert_eq!(after_pat.pet_affinity, 16);
        assert!(after_pat.familiarity_score > 10.0);

        let saved_profile = state
            .companion_save_relationship_profile(RelationshipProfileDto {
                user_nickname: "阿明".to_string(),
                companion_name: "阿珀".to_string(),
                shared_inside_jokes: "早点休息".to_string(),
                anniversaries: "12-12".to_string(),
                intimate_boundary_ack: true,
            })
            .await
            .unwrap();
        assert_eq!(saved_profile.user_nickname, "阿明");
        let loaded_profile = state.companion_get_relationship_profile().await.unwrap();
        assert_eq!(loaded_profile, saved_profile);

        // Switch back to Twin so auto-roundtable triggers on personal dilemma
        state
            .companion_set_mode_with_sink(RelationMode::Twin, None, None)
            .await
            .unwrap();

        // Roundtable turn via chat_send_message streams Round 1 + Round 2 + Reply
        mock_ai.enqueue_reply("R1 经历：先完成核心闭环。");
        mock_ai.enqueue_reply("R1 心理：防止分散精力导致焦虑。");
        mock_ai.enqueue_reply("R1 知识：文档已有明确路线图。");
        mock_ai.enqueue_reply("R1 盲区：别用新分支逃避难写的部分。");
        mock_ai.enqueue_reply("R2 审视：先收敛主线。");
        mock_ai.enqueue_reply(
            serde_json::json!({
                "bubbles": ["议会结论：先收敛当前主线，本周只做一件事。"],
                "moodShift": { "deltaValence": 0.1, "deltaArousal": 0.1, "label": "grounded", "reason": "clear focus" }
            })
            .to_string(),
        );
        let (rt_tx, mut rt_rx) = mpsc::unbounded_channel();
        let rt_receipt = state
            .chat_send_message_with_sink(
                session.id.clone(),
                "我在纠结要不要同时做两个项目？".to_string(),
                ChatSendMode::Auto,
                None,
                vec![],
                None,
                Some(rt_tx),
            )
            .await
            .unwrap();
        let mut saw_roundtable_delta = false;
        let mut rt_done = None;
        while let Ok(Some(ev)) =
            tokio::time::timeout(std::time::Duration::from_secs(3), rt_rx.recv()).await
        {
            match ev {
                CompanionTurnEvent::Delta(d) if d.phase == TurnPhase::Roundtable => {
                    saw_roundtable_delta = true;
                }
                CompanionTurnEvent::Complete(p) => {
                    rt_done = Some(p);
                    break;
                }
                CompanionTurnEvent::Error(e) => panic!("unexpected roundtable error: {e:?}"),
                _ => {}
            }
        }
        let rt_done = rt_done.expect("expected roundtable turn completion");
        assert_eq!(rt_done.turn_id, rt_receipt.turn_id);
        assert!(!rt_done.used_fast_path);
        assert!(saw_roundtable_delta);

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            let _ = rt.db.flush().await;
        }
    }

    struct BlockingAiClient {
        started: Arc<Notify>,
    }

    impl AiClient for BlockingAiClient {
        fn complete_chat<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _slot: &'life1 AiSlotConfig,
            _api_key: Option<&'life2 str>,
            _req: ChatCompletionRequest,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<ChatCompletionResponse, AmbraError>>
                    + Send
                    + 'async_trait,
            >,
        >
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                self.started.notify_waiters();
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                Ok(ChatCompletionResponse::default())
            })
        }

        fn complete_chat_stream<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _slot: &'life1 AiSlotConfig,
            _api_key: Option<&'life2 str>,
            _req: ChatCompletionRequest,
            _on_delta: mpsc::UnboundedSender<String>,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<ChatCompletionResponse, AmbraError>>
                    + Send
                    + 'async_trait,
            >,
        >
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                self.started.notify_waiters();
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                Ok(ChatCompletionResponse::default())
            })
        }

        fn embed<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _slot: &'life1 AiSlotConfig,
            _api_key: Option<&'life2 str>,
            _inputs: Vec<String>,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Vec<f32>>, AmbraError>> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move { Ok(Vec::new()) })
        }

        fn test_connection<'life0, 'life1, 'life2, 'async_trait>(
            &'life0 self,
            _slot: &'life1 AiSlotConfig,
            _api_key: Option<&'life2 str>,
        ) -> Pin<Box<dyn Future<Output = ConnectionTestResult> + Send + 'async_trait>>
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            'life2: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                ConnectionTestResult {
                    ok: true,
                    latency_ms: 1,
                    models: vec![],
                    error: None,
                }
            })
        }

        fn detect_local_ollama<'life0, 'life1, 'async_trait>(
            &'life0 self,
            _base_url: &'life1 str,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Vec<OllamaModelInfo>, AmbraError>> + Send + 'async_trait,
            >,
        >
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move { Ok(vec![]) })
        }
    }

    #[tokio::test]
    async fn chat_cancel_turn_aborts_task_and_emits_cancelled_event() {
        let tmp = tempdir().unwrap();
        let started = Arc::new(Notify::new());
        let blocking_ai = Arc::new(BlockingAiClient {
            started: started.clone(),
        });
        let keyring = Arc::new(MemoryKeyringStore::new());
        let state =
            AppState::load_or_init_with(test_paths(tmp.path()), blocking_ai, keyring).unwrap();
        let vault_dir = tmp.path().join("CancelVault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();
        configure_chat_slot(&state).await;

        let session = state.chat_create_session(None, None).await.unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();

        let receipt = state
            .chat_send_message_with_sink(
                session.id.clone(),
                "我在纠结要不要继续加班？".to_string(),
                ChatSendMode::Roundtable,
                None,
                vec![],
                None,
                Some(tx.clone()),
            )
            .await
            .unwrap();

        // Wait until the blocking AI call has started, test interjection & cancel
        started.notified().await;
        state
            .chat_interject_roundtable(receipt.turn_id.clone(), "其实我明天还要早起。".to_string())
            .unwrap();

        state
            .chat_cancel_turn_with_sink(receipt.turn_id.clone(), None, Some(&tx))
            .unwrap();
        assert_eq!(state.turn_registry.active_count(), 0);

        let mut cancelled_payload = None;
        while let Ok(Some(ev)) =
            tokio::time::timeout(std::time::Duration::from_millis(500), rx.recv()).await
        {
            if let CompanionTurnEvent::Cancelled(c) = ev {
                cancelled_payload = Some(c);
                break;
            }
        }
        let cancelled = cancelled_payload.expect("expected chat:turn-cancelled event");
        assert_eq!(cancelled.turn_id, receipt.turn_id);
        assert_eq!(cancelled.session_id, session.id);

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            let _ = rt.db.flush().await;
        }
    }

    #[tokio::test]
    async fn quick_capture_save_writes_and_indexes_inbox_note() {
        let tmp = tempdir().unwrap();
        let (state, _) = setup_state(tmp.path());
        let vault_dir = tmp.path().join("CaptureVault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        let r1 = state
            .quick_capture_save(
                "把圆桌盲区提示再精简一半".to_string(),
                Some(vec!["#ambra".to_string(), "idea".to_string()]),
                None,
            )
            .await
            .unwrap();
        assert!(r1.path.starts_with("Inbox/QuickCapture-"));
        assert!(vault_dir.join(&r1.path).is_file());

        let r2 = state
            .quick_capture_save("第二条闪念记录".to_string(), None, None)
            .await
            .unwrap();
        assert_eq!(r1.path, r2.path);

        let doc = state.vault_read_doc(&r1.path).await.unwrap();
        assert!(doc.content.contains("把圆桌盲区提示再精简一半"));
        assert!(doc.content.contains("#ambra"));
        assert!(doc.content.contains("第二条闪念记录"));

        let hits = state
            .vault_search_hybrid("第二条闪念记录".to_string(), Some(5), Some(SearchMode::Fts))
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].doc_path, r1.path);

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            let _ = rt.db.flush().await;
        }
    }
}
