//! Faithful Rust implementation of Pi's nested `agentLoop` (`packages/agent/src/agent-loop.ts`,
//! `earendil-works/pi` / `badlogic/pi-mono`, MIT License).
//!
//! Key semantics preserved from upstream Pi:
//! - Outer `followUp` loop continues when follow-up messages are queued right before agent exit.
//! - Inner `tool_calls + steering` loop executes tool calls (`Sequential` or `Parallel`), runs
//!   `before_tool_call` / `after_tool_call` policy hooks, rejects truncated `length`/`max_tokens`
//!   tool calls safely (`fail_tool_calls_from_truncated_message`), and injects mid-run `steering`
//!   messages immediately before the next assistant turn.

use std::sync::Arc;

use ambra_ai::{
    AiClient, AiSlotKind, AiToolCall, AiToolDeclaration, ChatCompletionRequest,
    ChatCompletionResponse, ChatMessageInput,
};
use ambra_core::{AiSlotConfig, AmbraError};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::types::{
    AfterToolCallContext, BeforeToolCallContext, PiAgentEvent, PiAgentHooks, PiAgentLoopOutput,
    PiExecutedToolRecord, PiQueue, PiTool, PiToolResult, ToolExecutionMode,
};

pub const DEFAULT_PI_MAX_TURNS: usize = 6;

pub struct PiAgentLoopConfig<'a> {
    pub turn_id: String,
    pub ai_client: &'a dyn AiClient,
    pub slot: &'a AiSlotConfig,
    pub slot_kind: AiSlotKind,
    pub api_key: Option<&'a str>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub json_mode_when_no_tools: bool,
    pub max_turns: usize,
    pub tool_execution: ToolExecutionMode,
    pub tools: Vec<Arc<dyn PiTool>>,
    pub hooks: Arc<dyn PiAgentHooks>,
    pub queue: PiQueue,
    pub event_tx: Option<mpsc::UnboundedSender<PiAgentEvent>>,
}

fn emit_event(tx: Option<&mpsc::UnboundedSender<PiAgentEvent>>, event: PiAgentEvent) {
    if let Some(sender) = tx {
        let _ = sender.send(event);
    }
}

fn truncate_preview(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    let mut out = String::new();
    for (idx, ch) in trimmed.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn is_truncated_stop_reason(stop_reason: Option<&str>) -> bool {
    matches!(
        stop_reason.map(str::trim),
        Some("length" | "max_tokens" | "max_output_tokens")
    )
}

fn find_tool<'a>(tools: &'a [Arc<dyn PiTool>], name: &str) -> Option<&'a Arc<dyn PiTool>> {
    tools.iter().find(|t| t.name() == name)
}

fn format_steering_message(raw: &str) -> ChatMessageInput {
    ChatMessageInput::text("user", format!("【用户实时插话纠偏 (Pi Steering)】：{raw}"))
}

fn format_follow_up_message(raw: &str) -> ChatMessageInput {
    ChatMessageInput::text("user", raw)
}

enum PreparedCall {
    Immediate(PiToolResult, String),
    Ready(Arc<dyn PiTool>),
}

/// Runs the nested Pi `agentLoop` over `initial_messages`.
pub async fn run_pi_agent_loop(
    cfg: PiAgentLoopConfig<'_>,
    initial_messages: Vec<ChatMessageInput>,
) -> Result<PiAgentLoopOutput, AmbraError> {
    let max_turns = cfg.max_turns.max(1);
    let declarations: Vec<AiToolDeclaration> =
        cfg.tools.iter().map(|t| t.to_declaration()).collect();

    let mut messages = initial_messages;
    let mut tool_records: Vec<PiExecutedToolRecord> = Vec::new();
    let mut total_tokens_in: u32 = 0;
    let mut total_tokens_out: u32 = 0;
    let mut turn_index: usize = 0;
    let mut final_content = String::new();

    emit_event(
        cfg.event_tx.as_ref(),
        PiAgentEvent::AgentStart {
            turn_id: cfg.turn_id.clone(),
        },
    );

    let mut pending_messages: Vec<ChatMessageInput> = cfg
        .queue
        .drain_steering()
        .into_iter()
        .inspect(|text| {
            emit_event(
                cfg.event_tx.as_ref(),
                PiAgentEvent::SteeringApplied {
                    turn_id: cfg.turn_id.clone(),
                    text: text.clone(),
                },
            );
        })
        .map(|s| format_steering_message(&s))
        .collect();

    // Outer loop: continues when follow-up messages arrive after agent would stop.
    loop {
        let mut has_more_tool_calls = true;

        // Inner loop: process tool calls and steering messages.
        while has_more_tool_calls || !pending_messages.is_empty() {
            if !pending_messages.is_empty() {
                messages.append(&mut pending_messages);
            }

            let allow_tools_this_turn = !declarations.is_empty() && turn_index < max_turns;
            emit_event(
                cfg.event_tx.as_ref(),
                PiAgentEvent::TurnStart {
                    turn_id: cfg.turn_id.clone(),
                    turn_index,
                },
            );

            let llm_messages = cfg.hooks.transform_context(messages.clone()).await?;
            let req = ChatCompletionRequest {
                slot: cfg.slot_kind,
                messages: llm_messages,
                temperature: cfg.temperature,
                max_tokens: cfg.max_tokens,
                json_mode: if allow_tools_this_turn {
                    false
                } else {
                    cfg.json_mode_when_no_tools
                },
                tools: if allow_tools_this_turn {
                    declarations.clone()
                } else {
                    Vec::new()
                },
            };

            let resp = stream_single_turn(&cfg, req).await?;
            total_tokens_in = total_tokens_in.saturating_add(resp.tokens_in);
            total_tokens_out = total_tokens_out.saturating_add(resp.tokens_out);
            turn_index += 1;

            let tool_calls = if allow_tools_this_turn {
                resp.tool_calls.clone()
            } else {
                Vec::new()
            };
            has_more_tool_calls = !tool_calls.is_empty();

            if !has_more_tool_calls {
                final_content = resp.content.clone();
                messages.push(ChatMessageInput::text("assistant", resp.content));
                emit_event(
                    cfg.event_tx.as_ref(),
                    PiAgentEvent::TurnEnd {
                        turn_id: cfg.turn_id.clone(),
                        turn_index: turn_index.saturating_sub(1),
                        tool_count: 0,
                    },
                );
            } else {
                messages.push(ChatMessageInput::assistant_tool_calls(
                    resp.content.clone(),
                    tool_calls.clone(),
                ));

                let batch_records = if is_truncated_stop_reason(resp.stop_reason.as_deref()) {
                    fail_truncated_tool_calls(&cfg, &tool_calls)
                } else {
                    execute_tool_calls(&cfg, turn_index.saturating_sub(1), &tool_calls).await
                };

                let tool_count = batch_records.len();
                for rec in batch_records {
                    messages.push(ChatMessageInput::tool_result(
                        rec.tool_call_id.clone(),
                        rec.tool_name.clone(),
                        rec.result.content.clone(),
                    ));
                    tool_records.push(rec);
                }

                emit_event(
                    cfg.event_tx.as_ref(),
                    PiAgentEvent::TurnEnd {
                        turn_id: cfg.turn_id.clone(),
                        turn_index: turn_index.saturating_sub(1),
                        tool_count,
                    },
                );
            }

            // Check steering messages after turn execution.
            pending_messages = cfg
                .queue
                .drain_steering()
                .into_iter()
                .inspect(|text| {
                    emit_event(
                        cfg.event_tx.as_ref(),
                        PiAgentEvent::SteeringApplied {
                            turn_id: cfg.turn_id.clone(),
                            text: text.clone(),
                        },
                    );
                })
                .map(|s| format_steering_message(&s))
                .collect();
        }

        // Agent would stop here: check follow-up queue (Pi outer loop semantics).
        let follow_ups = cfg.queue.drain_follow_up();
        if !follow_ups.is_empty() {
            pending_messages = follow_ups
                .into_iter()
                .map(|s| format_follow_up_message(&s))
                .collect();
            continue;
        }

        break;
    }

    emit_event(
        cfg.event_tx.as_ref(),
        PiAgentEvent::AgentEnd {
            turn_id: cfg.turn_id,
            total_turns: turn_index,
        },
    );

    Ok(PiAgentLoopOutput {
        final_content,
        messages,
        tool_records,
        tokens_in: total_tokens_in,
        tokens_out: total_tokens_out,
        turns_executed: turn_index,
    })
}

async fn stream_single_turn(
    cfg: &PiAgentLoopConfig<'_>,
    req: ChatCompletionRequest,
) -> Result<ChatCompletionResponse, AmbraError> {
    let Some(event_tx) = cfg.event_tx.clone() else {
        return cfg
            .ai_client
            .complete_chat(cfg.slot, cfg.api_key, req)
            .await;
    };

    let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<String>();
    let turn_id = cfg.turn_id.clone();
    let fwd = tokio::spawn(async move {
        while let Some(delta) = raw_rx.recv().await {
            if !delta.is_empty() {
                let _ = event_tx.send(PiAgentEvent::MessageDelta {
                    turn_id: turn_id.clone(),
                    delta,
                });
            }
        }
    });

    let res = cfg
        .ai_client
        .complete_chat_stream(cfg.slot, cfg.api_key, req, raw_tx)
        .await;
    let _ = fwd.await;
    res
}

/// Port of Pi's `failToolCallsFromTruncatedMessage`: rejects tool calls when `stop_reason == "length"`.
fn fail_truncated_tool_calls(
    cfg: &PiAgentLoopConfig<'_>,
    tool_calls: &[AiToolCall],
) -> Vec<PiExecutedToolRecord> {
    let mut records = Vec::with_capacity(tool_calls.len());
    for tc in tool_calls {
        let label = find_tool(&cfg.tools, &tc.name)
            .map(|t| t.label().to_string())
            .unwrap_or_else(|| tc.name.clone());
        emit_event(
            cfg.event_tx.as_ref(),
            PiAgentEvent::ToolExecutionStart {
                turn_id: cfg.turn_id.clone(),
                tool_call_id: tc.id.clone(),
                tool_name: tc.name.clone(),
                tool_label: label.clone(),
                args: tc.arguments.clone(),
            },
        );
        let err_msg = "Tool call skipped because assistant output hit max_tokens truncation limit. Please retry with more concise arguments.";
        let result = PiToolResult::error(err_msg);
        emit_event(
            cfg.event_tx.as_ref(),
            PiAgentEvent::ToolExecutionEnd {
                turn_id: cfg.turn_id.clone(),
                tool_call_id: tc.id.clone(),
                tool_name: tc.name.clone(),
                tool_label: label.clone(),
                preview: err_msg.to_string(),
                details: result.details.clone(),
                is_error: true,
            },
        );
        records.push(PiExecutedToolRecord {
            tool_call_id: tc.id.clone(),
            tool_name: tc.name.clone(),
            tool_label: label,
            args: tc.arguments.clone(),
            result,
        });
    }
    records
}

async fn prepare_tool_call(
    cfg: &PiAgentLoopConfig<'_>,
    turn_index: usize,
    tc: &AiToolCall,
) -> (PreparedCall, String) {
    let Some(tool) = find_tool(&cfg.tools, &tc.name) else {
        let label = tc.name.clone();
        emit_event(
            cfg.event_tx.as_ref(),
            PiAgentEvent::ToolExecutionStart {
                turn_id: cfg.turn_id.clone(),
                tool_call_id: tc.id.clone(),
                tool_name: tc.name.clone(),
                tool_label: label.clone(),
                args: tc.arguments.clone(),
            },
        );
        return (
            PreparedCall::Immediate(
                PiToolResult::error(format!("Tool '{}' not found", tc.name)),
                label.clone(),
            ),
            label,
        );
    };

    let label = tool.label().to_string();
    emit_event(
        cfg.event_tx.as_ref(),
        PiAgentEvent::ToolExecutionStart {
            turn_id: cfg.turn_id.clone(),
            tool_call_id: tc.id.clone(),
            tool_name: tc.name.clone(),
            tool_label: label.clone(),
            args: tc.arguments.clone(),
        },
    );

    if let Some(before) = cfg
        .hooks
        .before_tool_call(&BeforeToolCallContext {
            turn_index,
            tool_call: tc.clone(),
        })
        .await
    {
        if before.block {
            let reason = before
                .reason
                .unwrap_or_else(|| "Tool execution blocked by privacy/security policy".to_string());
            return (
                PreparedCall::Immediate(PiToolResult::error(reason), label.clone()),
                label,
            );
        }
    }

    (PreparedCall::Ready(Arc::clone(tool)), label)
}

async fn run_ready_tool(
    turn_id: String,
    tool: Arc<dyn PiTool>,
    tc: AiToolCall,
    event_tx: Option<mpsc::UnboundedSender<PiAgentEvent>>,
) -> PiToolResult {
    let (upd_tx, mut upd_rx) = mpsc::unbounded_channel::<String>();
    let fwd_turn_id = turn_id;
    let fwd_tc_id = tc.id.clone();
    let fwd_name = tc.name.clone();
    let fwd_events = event_tx;

    let fwd = tokio::spawn(async move {
        while let Some(partial) = upd_rx.recv().await {
            if let Some(ref tx) = fwd_events {
                let _ = tx.send(PiAgentEvent::ToolExecutionUpdate {
                    turn_id: fwd_turn_id.clone(),
                    tool_call_id: fwd_tc_id.clone(),
                    tool_name: fwd_name.clone(),
                    partial_result: partial,
                });
            }
        }
    });

    let executed = match tool.execute(&tc.id, tc.arguments, Some(upd_tx)).await {
        Ok(res) => res,
        Err(err) => PiToolResult::error(err.to_string()),
    };
    let _ = fwd.await;
    executed
}

async fn finalize_tool_call(
    cfg: &PiAgentLoopConfig<'_>,
    turn_index: usize,
    tc: &AiToolCall,
    label: String,
    mut result: PiToolResult,
) -> PiExecutedToolRecord {
    if let Some(after) = cfg
        .hooks
        .after_tool_call(&AfterToolCallContext {
            turn_index,
            tool_call: tc.clone(),
            result: result.clone(),
        })
        .await
    {
        if let Some(content) = after.content {
            result.content = content;
        }
        if let Some(details) = after.details {
            result.details = details;
        }
        if let Some(is_error) = after.is_error {
            result.is_error = is_error;
        }
    }

    emit_event(
        cfg.event_tx.as_ref(),
        PiAgentEvent::ToolExecutionEnd {
            turn_id: cfg.turn_id.clone(),
            tool_call_id: tc.id.clone(),
            tool_name: tc.name.clone(),
            tool_label: label.clone(),
            preview: truncate_preview(&result.content, 140),
            details: result.details.clone(),
            is_error: result.is_error,
        },
    );

    PiExecutedToolRecord {
        tool_call_id: tc.id.clone(),
        tool_name: tc.name.clone(),
        tool_label: label,
        args: tc.arguments.clone(),
        result,
    }
}

async fn execute_tool_calls(
    cfg: &PiAgentLoopConfig<'_>,
    turn_index: usize,
    tool_calls: &[AiToolCall],
) -> Vec<PiExecutedToolRecord> {
    match cfg.tool_execution {
        ToolExecutionMode::Sequential => {
            let mut results = Vec::with_capacity(tool_calls.len());
            for tc in tool_calls {
                let (prepared, label) = prepare_tool_call(cfg, turn_index, tc).await;
                let raw_res = match prepared {
                    PreparedCall::Immediate(res, _) => res,
                    PreparedCall::Ready(tool) => {
                        run_ready_tool(cfg.turn_id.clone(), tool, tc.clone(), cfg.event_tx.clone())
                            .await
                    }
                };
                results.push(finalize_tool_call(cfg, turn_index, tc, label, raw_res).await);
            }
            results
        }
        ToolExecutionMode::Parallel => {
            enum SlotOutcome {
                Immediate(AiToolCall, String, PiToolResult),
                Running(AiToolCall, String, tokio::task::JoinHandle<PiToolResult>),
            }

            let mut slots = Vec::with_capacity(tool_calls.len());
            for tc in tool_calls {
                let (prepared, label) = prepare_tool_call(cfg, turn_index, tc).await;
                match prepared {
                    PreparedCall::Immediate(res, lbl) => {
                        slots.push(SlotOutcome::Immediate(tc.clone(), lbl, res));
                    }
                    PreparedCall::Ready(tool) => {
                        let turn_id = cfg.turn_id.clone();
                        let tc_owned = tc.clone();
                        let tx = cfg.event_tx.clone();
                        let handle = tokio::spawn(async move {
                            run_ready_tool(turn_id, tool, tc_owned, tx).await
                        });
                        slots.push(SlotOutcome::Running(tc.clone(), label, handle));
                    }
                }
            }

            let mut results = Vec::with_capacity(slots.len());
            for slot in slots {
                match slot {
                    SlotOutcome::Immediate(tc, label, res) => {
                        results.push(finalize_tool_call(cfg, turn_index, &tc, label, res).await);
                    }
                    SlotOutcome::Running(tc, label, handle) => {
                        let res = match handle.await {
                            Ok(r) => r,
                            Err(join_err) => {
                                PiToolResult::error(format!("Tool task panicked: {join_err}"))
                            }
                        };
                        results.push(finalize_tool_call(cfg, turn_index, &tc, label, res).await);
                    }
                }
            }
            results
        }
    }
}

pub fn extract_string_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
