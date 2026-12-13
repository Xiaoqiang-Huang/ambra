use ambra_core::config::RelationMode;
use serde::{Deserialize, Serialize};

use crate::policy::ModePolicy;

const DEFAULT_MAX_BUBBLE_CHARS: usize = 100;
const MIN_DELAY_MS: u64 = 600;
const MAX_DELAY_MS: u64 = 1800;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoodShiftDraft {
    #[serde(default, alias = "delta_valence")]
    pub delta_valence: f64,
    #[serde(default, alias = "delta_arousal")]
    pub delta_arousal: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenLoopDraft {
    pub topic: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default, alias = "emotional_weight")]
    pub emotional_weight: Option<f64>,
    #[serde(default, alias = "due_after_hours")]
    pub due_after_hours: Option<f64>,
    #[serde(default, alias = "expires_in_hours")]
    pub expires_in_hours: Option<f64>,
    #[serde(default, alias = "due_after")]
    pub due_after: Option<String>,
    #[serde(default, alias = "expires_at")]
    pub expires_at: Option<String>,
    #[serde(default, alias = "source_ref")]
    pub source_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredTurnOutput {
    #[serde(default, alias = "inner_thought")]
    pub inner_thought: Option<String>,
    #[serde(default, alias = "mood_shift")]
    pub mood_shift: Option<MoodShiftDraft>,
    #[serde(default)]
    pub bubbles: Vec<String>,
    #[serde(default, alias = "new_open_loops")]
    pub new_open_loops: Vec<OpenLoopDraft>,
    #[serde(default)]
    pub citations: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStructuredTurn {
    #[serde(default, alias = "inner_thought")]
    inner_thought: Option<String>,
    #[serde(default, alias = "mood_shift")]
    mood_shift: Option<MoodShiftDraft>,
    #[serde(default)]
    bubbles: Option<Vec<String>>,
    #[serde(default)]
    reply: Option<String>,
    #[serde(default)]
    answer: Option<String>,
    #[serde(default)]
    synthesis: Option<String>,
    #[serde(default, alias = "new_open_loops")]
    new_open_loops: Vec<OpenLoopDraft>,
    #[serde(default)]
    citations: Vec<String>,
}

/// Computes natural bubble reveal cadence delay:
/// `clamp(500 + len * 35, 600, 1800)` ms.
pub fn recommended_bubble_delay_ms(bubble: &str) -> u64 {
    let len = bubble.chars().count() as u64;
    500_u64
        .saturating_add(len.saturating_mul(35))
        .clamp(MIN_DELAY_MS, MAX_DELAY_MS)
}

/// Computes mode- and mood-aware bubble cadence delay:
/// crisp in Twin, expressive in Intimate, slightly gentler when valence is low.
pub fn recommended_bubble_delay_ms_for(bubble: &str, mode: RelationMode, valence: f64) -> u64 {
    let base = recommended_bubble_delay_ms(bubble) as f64;
    let policy = ModePolicy::for_mode(mode);
    let mood_factor = if valence <= -0.2 { 1.15 } else { 1.0 };
    (base * policy.cadence_multiplier * mood_factor)
        .round()
        .clamp(MIN_DELAY_MS as f64, 2200.0) as u64
}

/// Strips markdown code fences (e.g. ```json ... ```) and trims whitespace.
pub fn strip_markdown_code_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix("```") {
        let body = if let Some(newline_pos) = after_open.find('\n') {
            let lang = after_open[..newline_pos].trim();
            if lang.is_empty()
                || lang
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                &after_open[newline_pos + 1..]
            } else {
                after_open
            }
        } else {
            after_open
        };
        if let Some(before_close) = body.trim_end().strip_suffix("```") {
            return before_close.trim().to_string();
        }
        return body.trim().to_string();
    }
    trimmed.to_string()
}

fn extract_json_object_slice(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end > start {
        Some(&text[start..=end])
    } else {
        None
    }
}

/// Parses structured LLM JSON output `{ innerThought?, moodShift?, bubbles, newOpenLoops?, citations? }`,
/// handling ```json code fences and gracefully falling back to natural sentence/paragraph bubble splitting.
pub fn parse_structured_turn_output(raw: &str) -> StructuredTurnOutput {
    let unfenced = strip_markdown_code_fences(raw);
    if unfenced.is_empty() {
        return StructuredTurnOutput::default();
    }

    let candidate_json = if serde_json::from_str::<serde_json::Value>(&unfenced).is_ok() {
        Some(unfenced.as_str())
    } else {
        extract_json_object_slice(&unfenced)
    };

    if let Some(json_str) = candidate_json {
        if let Ok(parsed) = serde_json::from_str::<RawStructuredTurn>(json_str) {
            let mut bubbles: Vec<String> = parsed
                .bubbles
                .unwrap_or_default()
                .into_iter()
                .map(|b| b.trim().to_string())
                .filter(|b| !b.is_empty())
                .collect();

            if bubbles.is_empty() {
                if let Some(fallback_text) = parsed
                    .reply
                    .or(parsed.answer)
                    .or(parsed.synthesis)
                    .filter(|s| !s.trim().is_empty())
                {
                    bubbles = split_into_bubbles(&fallback_text);
                }
            }

            if !bubbles.is_empty() {
                return StructuredTurnOutput {
                    inner_thought: parsed
                        .inner_thought
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                    mood_shift: parsed.mood_shift,
                    bubbles,
                    new_open_loops: parsed
                        .new_open_loops
                        .into_iter()
                        .filter(|l| !l.topic.trim().is_empty())
                        .collect(),
                    citations: parsed
                        .citations
                        .into_iter()
                        .map(|c| c.trim().to_string())
                        .filter(|c| !c.is_empty())
                        .collect(),
                };
            }
        }
    }

    // Fallback for smaller / tool-calling models that emit <thought> / <inner_thought> tags in plain prose
    let (extracted_thought, visible_body) = extract_xml_thought(&unfenced);
    StructuredTurnOutput {
        inner_thought: extracted_thought,
        mood_shift: None,
        bubbles: split_into_bubbles(&visible_body),
        new_open_loops: Vec::new(),
        citations: Vec::new(),
    }
}

fn extract_xml_thought(text: &str) -> (Option<String>, String) {
    for (open, close) in [
        ("<inner_thought>", "</inner_thought>"),
        ("<thought>", "</thought>"),
        ("<think>", "</think>"),
    ] {
        if let Some(start) = text.find(open) {
            let after_open = start + open.len();
            if let Some(rel_end) = text[after_open..].find(close) {
                let end = after_open + rel_end;
                let thought = text[after_open..end].trim().to_string();
                let mut rest = String::new();
                rest.push_str(text[..start].trim_end());
                let tail = text[end + close.len()..].trim_start();
                if !rest.is_empty() && !tail.is_empty() {
                    rest.push_str("\n\n");
                }
                rest.push_str(tail);
                return (
                    (!thought.is_empty()).then_some(thought),
                    if rest.trim().is_empty() {
                        text.to_string()
                    } else {
                        rest
                    },
                );
            }
        }
    }
    (None, text.to_string())
}

/// Splits plain text or Markdown into natural conversational chat bubbles.
pub fn split_into_bubbles(text: &str) -> Vec<String> {
    let clean = text.replace("\r\n", "\n");
    let clean = clean.trim();
    if clean.is_empty() {
        return Vec::new();
    }

    let mut paragraphs: Vec<String> = Vec::new();
    let mut current = Vec::new();
    let mut in_fence = false;

    for line in clean.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim_start().starts_with("```") {
            in_fence = !in_fence;
            current.push(trimmed.to_string());
            continue;
        }
        if !in_fence && trimmed.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join("\n").trim().to_string());
                current.clear();
            }
        } else {
            current.push(trimmed.to_string());
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join("\n").trim().to_string());
    }

    let mut bubbles = Vec::new();
    for para in paragraphs {
        if para.is_empty() {
            continue;
        }
        if para.contains("```") || para.chars().count() <= DEFAULT_MAX_BUBBLE_CHARS {
            bubbles.push(para);
            continue;
        }

        // Split long prose paragraphs at natural sentence endings while keeping bullets readable.
        let is_list_block = para.lines().all(|l| {
            let t = l.trim_start();
            t.starts_with("- ") || t.starts_with("* ") || starts_with_numbered_item(t)
        });
        if is_list_block && para.chars().count() <= DEFAULT_MAX_BUBBLE_CHARS * 2 {
            bubbles.push(para);
            continue;
        }

        let sentences = split_sentences(&para);
        let mut buf = String::new();
        for sent in sentences {
            if buf.is_empty() {
                buf.push_str(&sent);
            } else if buf.chars().count() + sent.chars().count() < DEFAULT_MAX_BUBBLE_CHARS {
                if !buf.ends_with('\n') && !needs_no_space_join(&buf, &sent) {
                    buf.push(' ');
                }
                buf.push_str(&sent);
            } else {
                bubbles.push(buf.trim().to_string());
                buf = sent;
            }
        }
        if !buf.trim().is_empty() {
            bubbles.push(buf.trim().to_string());
        }
    }

    bubbles
}

fn starts_with_numbered_item(line: &str) -> bool {
    let mut digits = 0usize;
    for ch in line.chars() {
        if ch.is_ascii_digit() {
            digits += 1;
        } else {
            return digits > 0 && (ch == '.' || ch == ')');
        }
    }
    false
}

fn needs_no_space_join(left: &str, right: &str) -> bool {
    let last_cjk = left
        .chars()
        .last()
        .is_some_and(|c| !c.is_ascii_alphanumeric());
    let first_cjk = right
        .chars()
        .next()
        .is_some_and(|c| !c.is_ascii_alphanumeric());
    last_cjk || first_cjk
}

fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        cur.push(ch);

        let is_cjk_end = matches!(ch, '。' | '！' | '？');
        let is_ascii_end =
            matches!(ch, '.' | '!' | '?') && (i + 1 >= chars.len() || chars[i + 1].is_whitespace());

        if is_cjk_end || is_ascii_end {
            let trimmed = cur.trim().to_string();
            if !trimmed.is_empty() {
                sentences.push(trimmed);
            }
            cur.clear();
        }
        i += 1;
    }

    let rem = cur.trim().to_string();
    if !rem.is_empty() {
        sentences.push(rem);
    }
    sentences
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_structured_json_turn_output() {
        let raw = r#"```json
{
  "innerThought": "用户刚加班回来，需要直接而不敷衍的拆解。",
  "moodShift": {
    "deltaValence": -0.1,
    "deltaArousal": 0.25,
    "label": "attentive",
    "reason": "user stressed over deadline"
  },
  "bubbles": [
    "先把情绪放一边，我们看核心卡点。",
    "你今天真正没推进的是架构定稿，而不是写代码本身。"
  ],
  "newOpenLoops": [
    {
      "topic": "架构定稿时间",
      "detail": "确认明早 10 点前是否先砍掉次要模块",
      "emotionalWeight": 0.75,
      "dueAfterHours": 12
    }
  ],
  "citations": ["projects/Ambra.md"]
}
```"#;

        let parsed = parse_structured_turn_output(raw);
        assert_eq!(
            parsed.inner_thought.as_deref(),
            Some("用户刚加班回来，需要直接而不敷衍的拆解。")
        );
        let shift = parsed.mood_shift.unwrap();
        assert!((shift.delta_valence - (-0.1)).abs() < 1e-9);
        assert!((shift.delta_arousal - 0.25).abs() < 1e-9);
        assert_eq!(shift.label, "attentive");
        assert_eq!(parsed.bubbles.len(), 2);
        assert_eq!(parsed.new_open_loops.len(), 1);
        assert_eq!(parsed.new_open_loops[0].topic, "架构定稿时间");
        assert_eq!(parsed.citations, vec!["projects/Ambra.md"]);
    }

    #[test]
    fn falls_back_to_natural_bubble_splitting_on_plain_text() {
        let plain = "第一段其实已经说明了问题。我们可以先把范围收窄到今天能完成的边界！这样今晚就能早点休息。\n\n第二段是一个简短行动建议：明早先写核心测试。";
        let parsed = parse_structured_turn_output(plain);
        assert!(parsed.inner_thought.is_none());
        assert!(parsed.mood_shift.is_none());
        assert_eq!(parsed.bubbles.len(), 2);
        assert!(parsed.bubbles[0].contains("第一段"));
        assert!(parsed.bubbles[1].contains("第二段"));
    }

    #[test]
    fn splits_overlong_paragraphs_at_sentence_boundaries() {
        let long = "第一句讨论项目现状，其实你已经把最难的数据层和检索层打通了，现在卡住的原因是总想一次性把所有边缘功能都补齐，导致核心路径迟迟不敢收口。第二句建议明天上午只保留最关键的两个模块，其余全部延后到下个迭代再做，这样你能拿回节奏感。第三句提醒别忘了晚上十一点半之前合上电脑休息。";
        let bubbles = split_into_bubbles(long);
        assert!(bubbles.len() >= 2, "expected multiple bubbles: {bubbles:?}");
        for b in &bubbles {
            assert!(!b.trim().is_empty());
        }
    }

    #[test]
    fn recommended_delay_clamps_between_600_and_1800_ms() {
        assert_eq!(recommended_bubble_delay_ms(""), 600);
        assert_eq!(recommended_bubble_delay_ms("hi"), 600);
        assert_eq!(recommended_bubble_delay_ms("1234567890"), 850);
        let huge = "a".repeat(200);
        assert_eq!(recommended_bubble_delay_ms(&huge), 1800);
    }
}
