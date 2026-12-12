//! Optional external `pi --mode rpc` subprocess bridge for power users who also have the
//! upstream `@mariozechner/pi-coding-agent` CLI binary installed on their machine.

use std::path::Path;
use std::time::Duration;

use ambra_core::AmbraError;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// Sends a single prompt turn to an external `pi --mode rpc --no-session` binary over JSONL stdio.
pub async fn run_external_pi_rpc_prompt(
    pi_binary: &Path,
    prompt: &str,
    timeout: Duration,
) -> Result<String, AmbraError> {
    let mut child = Command::new(pi_binary)
        .args(["--mode", "rpc", "--no-session"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            AmbraError::AiProvider(format!(
                "Failed to spawn external Pi RPC binary '{}': {e}",
                pi_binary.display()
            ))
        })?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| AmbraError::AiProvider("Pi RPC child stdin unavailable".to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AmbraError::AiProvider("Pi RPC child stdout unavailable".to_string()))?;

    let cmd_line = format!(
        "{}\n",
        json!({
            "id": "ambra_turn_1",
            "type": "prompt",
            "message": prompt,
        })
    );
    stdin
        .write_all(cmd_line.as_bytes())
        .await
        .map_err(|e| AmbraError::AiProvider(format!("Failed writing to Pi RPC stdin: {e}")))?;
    stdin
        .flush()
        .await
        .map_err(|e| AmbraError::AiProvider(format!("Failed flushing Pi RPC stdin: {e}")))?;

    let mut lines = BufReader::new(stdout).lines();
    let mut collected = String::new();

    let read_res = tokio::time::timeout(timeout, async {
        while let Ok(Some(line)) = lines.next_line().await {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(event) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            match event.get("type").and_then(Value::as_str) {
                Some("message_update") => {
                    if let Some(delta) = event
                        .get("assistantMessageEvent")
                        .filter(|ev| ev.get("type").and_then(Value::as_str) == Some("text_delta"))
                        .and_then(|ev| ev.get("delta"))
                        .and_then(Value::as_str)
                    {
                        collected.push_str(delta);
                    }
                }
                Some("agent_end") => break,
                _ => {}
            }
        }
    })
    .await;

    let _ = child.kill().await;
    if read_res.is_err() {
        return Err(AmbraError::AiProvider(
            "External Pi RPC subprocess timed out".to_string(),
        ));
    }

    Ok(collected)
}
