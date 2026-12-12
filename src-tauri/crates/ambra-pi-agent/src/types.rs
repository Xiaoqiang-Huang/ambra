//! Open-source **Pi** (`earendil-works/pi` / `badlogic/pi-mono`, MIT License)
//! core agent types, tool contracts, steering/follow-up queues, and event stream.
//!
//! Adapted from `packages/agent/src/types.ts` (Copyright (c) Mario Zechner / Earendil Works, MIT).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use ambra_ai::{AiToolCall, AiToolDeclaration, ChatMessageInput};
use ambra_core::AmbraError;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

/// Controls whether multiple tool calls in a single assistant turn execute sequentially or concurrently.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ToolExecutionMode {
    Sequential,
    #[default]
    Parallel,
}

/// Queue draining strategy for `steering` (mid-run interruption) and `follow_up` (post-run continuation).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PiQueueMode {
    All,
    #[default]
    OneAtATime,
}

#[derive(Debug, Default)]
struct PiQueueInner {
    steering: VecDeque<String>,
    follow_up: VecDeque<String>,
    steering_mode: PiQueueMode,
    follow_up_mode: PiQueueMode,
}

/// Thread-safe live steering & follow-up message queue attached to an active Pi Agent run.
#[derive(Debug, Clone, Default)]
pub struct PiQueue {
    inner: Arc<Mutex<PiQueueInner>>,
}

impl PiQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_modes(steering_mode: PiQueueMode, follow_up_mode: PiQueueMode) -> Self {
        Self {
            inner: Arc::new(Mutex::new(PiQueueInner {
                steering: VecDeque::new(),
                follow_up: VecDeque::new(),
                steering_mode,
                follow_up_mode,
            })),
        }
    }

    /// Queue a steering message to interrupt/guide the agent mid-run after current tool execution.
    pub fn steer(&self, message: impl Into<String>) {
        let text = message.into();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.steering.push_back(trimmed.to_string());
    }

    /// Queue a follow-up message to be processed only after the agent would otherwise finish.
    pub fn follow_up(&self, message: impl Into<String>) {
        let text = message.into();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.follow_up.push_back(trimmed.to_string());
    }

    pub fn drain_steering(&self) -> Vec<String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match guard.steering_mode {
            PiQueueMode::OneAtATime => guard.steering.pop_front().into_iter().collect(),
            PiQueueMode::All => guard.steering.drain(..).collect(),
        }
    }

    pub fn drain_follow_up(&self) -> Vec<String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match guard.follow_up_mode {
            PiQueueMode::OneAtATime => guard.follow_up.pop_front().into_iter().collect(),
            PiQueueMode::All => guard.follow_up.drain(..).collect(),
        }
    }

    pub fn has_queued(&self) -> bool {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !guard.steering.is_empty() || !guard.follow_up.is_empty()
    }
}

/// Structured output returned by a `PiTool` execution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PiToolResult {
    pub content: String,
    #[serde(default)]
    pub details: Value,
    #[serde(default)]
    pub is_error: bool,
}

impl PiToolResult {
    pub fn ok(content: impl Into<String>, details: Value) -> Self {
        Self {
            content: content.into(),
            details,
            is_error: false,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        let msg = message.into();
        Self {
            content: msg.clone(),
            details: json!({ "error": msg }),
            is_error: true,
        }
    }
}

pub type PiToolUpdateSender = mpsc::UnboundedSender<String>;

/// Pi Agent tool contract (`AgentTool` in `pi-agent-core`).
#[async_trait]
pub trait PiTool: Send + Sync {
    fn name(&self) -> &str;
    fn label(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters_schema(&self) -> Value;

    fn to_declaration(&self) -> AiToolDeclaration {
        AiToolDeclaration {
            name: self.name().to_string(),
            description: self.description().to_string(),
            parameters: self.parameters_schema(),
        }
    }

    async fn execute(
        &self,
        tool_call_id: &str,
        args: Value,
        on_update: Option<PiToolUpdateSender>,
    ) -> Result<PiToolResult, AmbraError>;
}

#[derive(Debug, Clone)]
pub struct BeforeToolCallContext {
    pub turn_index: usize,
    pub tool_call: AiToolCall,
}

#[derive(Debug, Clone, Default)]
pub struct BeforeToolCallResult {
    pub block: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AfterToolCallContext {
    pub turn_index: usize,
    pub tool_call: AiToolCall,
    pub result: PiToolResult,
}

#[derive(Debug, Clone, Default)]
pub struct AfterToolCallResult {
    pub content: Option<String>,
    pub details: Option<Value>,
    pub is_error: Option<bool>,
}

/// Policy and context hooks (`transformContext`, `beforeToolCall`, `afterToolCall`) from Pi's `AgentLoopConfig`.
#[async_trait]
pub trait PiAgentHooks: Send + Sync {
    async fn transform_context(
        &self,
        messages: Vec<ChatMessageInput>,
    ) -> Result<Vec<ChatMessageInput>, AmbraError> {
        Ok(messages)
    }

    async fn before_tool_call(&self, _ctx: &BeforeToolCallContext) -> Option<BeforeToolCallResult> {
        None
    }

    async fn after_tool_call(&self, _ctx: &AfterToolCallContext) -> Option<AfterToolCallResult> {
        None
    }
}

pub struct NoopPiHooks;

#[async_trait]
impl PiAgentHooks for NoopPiHooks {}

/// Live event stream emitted during a Pi `agent_loop` run (forwarded to Tauri `"pi:agent-event"`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PiAgentEvent {
    AgentStart {
        #[serde(rename = "turnId")]
        turn_id: String,
    },
    TurnStart {
        #[serde(rename = "turnId")]
        turn_id: String,
        #[serde(rename = "turnIndex")]
        turn_index: usize,
    },
    MessageDelta {
        #[serde(rename = "turnId")]
        turn_id: String,
        delta: String,
    },
    ToolExecutionStart {
        #[serde(rename = "turnId")]
        turn_id: String,
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        #[serde(rename = "toolName")]
        tool_name: String,
        #[serde(rename = "toolLabel")]
        tool_label: String,
        args: Value,
    },
    ToolExecutionUpdate {
        #[serde(rename = "turnId")]
        turn_id: String,
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        #[serde(rename = "toolName")]
        tool_name: String,
        #[serde(rename = "partialResult")]
        partial_result: String,
    },
    ToolExecutionEnd {
        #[serde(rename = "turnId")]
        turn_id: String,
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        #[serde(rename = "toolName")]
        tool_name: String,
        #[serde(rename = "toolLabel")]
        tool_label: String,
        preview: String,
        details: Value,
        #[serde(rename = "isError")]
        is_error: bool,
    },
    SteeringApplied {
        #[serde(rename = "turnId")]
        turn_id: String,
        text: String,
    },
    TurnEnd {
        #[serde(rename = "turnId")]
        turn_id: String,
        #[serde(rename = "turnIndex")]
        turn_index: usize,
        #[serde(rename = "toolCount")]
        tool_count: usize,
    },
    AgentEnd {
        #[serde(rename = "turnId")]
        turn_id: String,
        #[serde(rename = "totalTurns")]
        total_turns: usize,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PiExecutedToolRecord {
    pub tool_call_id: String,
    pub tool_name: String,
    pub tool_label: String,
    pub args: Value,
    pub result: PiToolResult,
}

#[derive(Debug, Clone)]
pub struct PiAgentLoopOutput {
    pub final_content: String,
    pub messages: Vec<ChatMessageInput>,
    pub tool_records: Vec<PiExecutedToolRecord>,
    pub tokens_in: u32,
    pub tokens_out: u32,
    pub turns_executed: usize,
}
