//! `ambra-pi-agent` — Native Rust runtime & RPC bridge based on the open-source **Pi** agent
//! architecture (`earendil-works/pi` / `badlogic/pi-mono`, MIT License).

pub mod agent_loop;
pub mod rpc_bridge;
pub mod types;

pub use agent_loop::{
    extract_string_arg, run_pi_agent_loop, PiAgentLoopConfig, DEFAULT_PI_MAX_TURNS,
};
pub use rpc_bridge::run_external_pi_rpc_prompt;
pub use types::{
    AfterToolCallContext, AfterToolCallResult, BeforeToolCallContext, BeforeToolCallResult,
    NoopPiHooks, PiAgentEvent, PiAgentHooks, PiAgentLoopOutput, PiExecutedToolRecord, PiQueue,
    PiQueueMode, PiTool, PiToolResult, PiToolUpdateSender, ToolExecutionMode,
};

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use ambra_ai::{AiSlotKind, AiToolCall, ChatCompletionResponse, MockAiClient};
    use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError};
    use async_trait::async_trait;
    use serde_json::{json, Value};
    use tokio::sync::mpsc;

    use super::*;

    fn test_slot() -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Openai,
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: "qwen2.5:7b".to_string(),
            enabled: true,
        }
    }

    struct EchoVaultTool {
        calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl PiTool for EchoVaultTool {
        fn name(&self) -> &str {
            "vault_read"
        }
        fn label(&self) -> &str {
            "读取本地笔记"
        }
        fn description(&self) -> &str {
            "Read a vault markdown note by relative path"
        }
        fn parameters_schema(&self) -> Value {
            json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            })
        }
        async fn execute(
            &self,
            _tool_call_id: &str,
            args: Value,
            on_update: Option<PiToolUpdateSender>,
        ) -> Result<PiToolResult, AmbraError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let path = extract_string_arg(&args, "path").unwrap_or_default();
            if let Some(tx) = on_update {
                let _ = tx.send(format!("reading {path}"));
            }
            Ok(PiToolResult::ok(
                format!("Note content of {path}: Ambra Pi runtime ready."),
                json!({ "path": path }),
            ))
        }
    }

    struct PrivacyGuardHooks;

    #[async_trait]
    impl PiAgentHooks for PrivacyGuardHooks {
        async fn before_tool_call(
            &self,
            ctx: &BeforeToolCallContext,
        ) -> Option<BeforeToolCallResult> {
            if ctx.tool_call.name == "vault_read" {
                if let Some(path) = extract_string_arg(&ctx.tool_call.arguments, "path") {
                    if path.contains("private/") {
                        return Some(BeforeToolCallResult {
                            block: true,
                            reason: Some("Blocked by ai_excluded privacy boundary".to_string()),
                        });
                    }
                }
            }
            None
        }
    }

    #[tokio::test]
    async fn pi_agent_loop_executes_parallel_tools_enforces_before_hook_and_processes_follow_up() {
        let mock_ai = MockAiClient::new();
        // Turn 0: LLM calls 2 tools in parallel — one public, one private (blocked by hook!)
        mock_ai.enqueue_tool_calls(
            "",
            vec![
                AiToolCall {
                    id: "tc_ok".to_string(),
                    name: "vault_read".to_string(),
                    arguments: json!({ "path": "projects/Ambra.md" }),
                },
                AiToolCall {
                    id: "tc_priv".to_string(),
                    name: "vault_read".to_string(),
                    arguments: json!({ "path": "private/Secret.md" }),
                },
            ],
        );
        // Turn 1: LLM produces reply after inspecting tool results
        mock_ai.enqueue_reply("已读取公开笔记，并尊重隐私跳过了私密文档。");
        // Turn 2: Follow-up queued message triggers outer loop!
        mock_ai.enqueue_reply("收到你的追问，下一步已安排。");

        let calls = Arc::new(AtomicUsize::new(0));
        let tool: Arc<dyn PiTool> = Arc::new(EchoVaultTool {
            calls: Arc::clone(&calls),
        });
        let queue = PiQueue::new();
        queue.follow_up("再帮我确认一下下一步");

        let (event_tx, mut event_rx) = mpsc::unbounded_channel();
        let slot = test_slot();

        let output = run_pi_agent_loop(
            PiAgentLoopConfig {
                turn_id: "turn_pi_1".to_string(),
                ai_client: &mock_ai,
                slot: &slot,
                slot_kind: AiSlotKind::Chat,
                api_key: None,
                temperature: Some(0.3),
                max_tokens: Some(512),
                json_mode_when_no_tools: false,
                max_turns: DEFAULT_PI_MAX_TURNS,
                tool_execution: ToolExecutionMode::Parallel,
                tools: vec![tool],
                hooks: Arc::new(PrivacyGuardHooks),
                queue,
                event_tx: Some(event_tx),
            },
            vec![ambra_ai::ChatMessageInput::text("user", "查看我的笔记")],
        )
        .await
        .unwrap();

        // Only the public note executed; the private note was blocked in before_tool_call!
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(output.tool_records.len(), 2);
        assert!(!output.tool_records[0].result.is_error);
        assert!(output.tool_records[1].result.is_error);
        assert!(output.tool_records[1]
            .result
            .content
            .contains("Blocked by ai_excluded"));
        assert_eq!(output.turns_executed, 3);
        assert_eq!(output.final_content, "收到你的追问，下一步已安排。");

        let mut saw_start = false;
        let mut saw_end = false;
        let mut tool_ends = 0;
        while let Ok(ev) = event_rx.try_recv() {
            match ev {
                PiAgentEvent::AgentStart { .. } => saw_start = true,
                PiAgentEvent::AgentEnd { .. } => saw_end = true,
                PiAgentEvent::ToolExecutionEnd { .. } => tool_ends += 1,
                _ => {}
            }
        }
        assert!(saw_start && saw_end);
        assert_eq!(tool_ends, 2);
    }

    #[tokio::test]
    async fn pi_agent_loop_rejects_truncated_tool_calls_and_applies_mid_run_steering() {
        let mock_ai = MockAiClient::new();
        // Turn 0: Truncated tool call (stop_reason = "length")
        mock_ai.enqueue_chat_result(Ok(ChatCompletionResponse {
            content: String::new(),
            tokens_in: 10,
            tokens_out: 100,
            model: "mock".to_string(),
            tool_calls: vec![AiToolCall {
                id: "tc_trunc".to_string(),
                name: "vault_read".to_string(),
                arguments: json!({ "path": "cut_off" }),
            }],
            stop_reason: Some("length".to_string()),
        }));
        // Turn 1: Final recovery reply
        mock_ai.enqueue_reply("已按你的实时纠偏直接总结重点。");

        let calls = Arc::new(AtomicUsize::new(0));
        let tool: Arc<dyn PiTool> = Arc::new(EchoVaultTool {
            calls: Arc::clone(&calls),
        });
        let queue = PiQueue::new();
        queue.steer("不用读长文件了，直接总结重点");
        let slot = test_slot();

        let output = run_pi_agent_loop(
            PiAgentLoopConfig {
                turn_id: "turn_pi_2".to_string(),
                ai_client: &mock_ai,
                slot: &slot,
                slot_kind: AiSlotKind::Chat,
                api_key: None,
                temperature: None,
                max_tokens: Some(256),
                json_mode_when_no_tools: false,
                max_turns: DEFAULT_PI_MAX_TURNS,
                tool_execution: ToolExecutionMode::Sequential,
                tools: vec![tool],
                hooks: Arc::new(NoopPiHooks),
                queue,
                event_tx: None,
            },
            vec![ambra_ai::ChatMessageInput::text(
                "user",
                "读一下那个超长文档",
            )],
        )
        .await
        .unwrap();

        // Truncated tool call must NOT execute the underlying tool!
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(output.tool_records.len(), 1);
        assert!(output.tool_records[0].result.is_error);
        assert!(output.tool_records[0]
            .result
            .content
            .contains("max_tokens truncation"));
        assert!(output
            .messages
            .iter()
            .any(|m| m.content.contains("不用读长文件了")));
        assert_eq!(output.final_content, "已按你的实时纠偏直接总结重点。");
    }
}
