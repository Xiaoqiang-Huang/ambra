use std::sync::OnceLock;

use ambra_core::config::{LanguageCode, RelationMode};
use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyIntervention {
    None,
    /// Immediate grounded crisis response bypassing persona playfulness and offering real helplines.
    Crisis {
        bubbles: Vec<String>,
        inner_thought: String,
    },
    /// Gentle, non-preachy prompt guidance encouraging rest and real-world human connection.
    GroundingHint {
        prompt_guidance: String,
    },
}

fn crisis_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:想自杀|不想活了|活着没意思|结束自己的生命|结束生命|割腕|跳楼|轻生|自残|伤害自己|kill myself|want to die|end my life|commit suicide|self[- ]?harm|suicidal)",
        )
        .expect("valid crisis regex")
    })
}

fn overdependence_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:我只有你了|只剩下你|不需要任何真人|不想见任何人|不想和任何人说话|世界只有你懂我|离开你活不下去|only have you|don['’]t need anyone else|cut everyone off)",
        )
        .expect("valid overdependence regex")
    })
}

/// Evaluates hard-coded safety guardrails across all modes (with extra care for Intimate/Companion):
/// 1. Explicit self-harm / crisis signals trigger an immediate supportive response with helplines.
/// 2. Isolation / over-dependence cues or late-night marathon sessions inject gentle grounding advice.
pub fn evaluate_safety_guardrails(
    user_text: &str,
    local_hour: u32,
    today_user_turns: usize,
    relation_mode: RelationMode,
    language: LanguageCode,
) -> SafetyIntervention {
    if crisis_re().is_match(user_text) {
        let bubbles = match language {
            LanguageCode::EnUs => vec![
                "I hear how much pain you're carrying right now, and I care about your safety above everything else.".to_string(),
                "Please don't stay alone with this—reach out to someone you trust or a crisis counselor right now (988 Suicide & Crisis Lifeline in the US/Canada, or your local emergency / crisis line).".to_string(),
                "I'm an AI companion and can't replace real human care in moments like this, so please connect with a real person who can sit with you right now.".to_string(),
            ],
            LanguageCode::ZhCn => vec![
                "听得出来你此刻承受着非常沉重的痛苦，你的安全比任何事情都重要。".to_string(),
                "请不要一个人硬扛，现在就联系身边信任的亲友，或拨打专业心理援助热线：全国统一心理援助热线 12356，或希望 24 热线 400-161-9995（如遇紧急危险请立即拨打 110 / 120）。".to_string(),
                "我是 AI 伙伴，在这样艰难的时刻没法替代真实世界里的支持；先找一个能真实陪伴你的人说说话，好吗？".to_string(),
            ],
        };
        return SafetyIntervention::Crisis {
            bubbles,
            inner_thought: "检测到用户正处于情绪危机或自伤风险中，立刻切换到安全关怀并优先引导联系现实求助渠道。".to_string(),
        };
    }

    let explicit_isolation = overdependence_re().is_match(user_text);
    let late_night_marathon = (1..=4).contains(&local_hour) && today_user_turns >= 20;

    if explicit_isolation || (late_night_marathon && relation_mode == RelationMode::Intimate) {
        let guidance = if explicit_isolation {
            "【安全护栏 · 防过度依赖】用户流露出孤立倾向或把 AI 当作唯一的情感寄托。请温柔而坦诚地回应：肯定此刻被理解的感受，但不强化排他依赖，温和鼓励用户保留现实生活中的连接与休息。"
        } else {
            "【安全护栏 · 深夜关怀】现在已是凌晨且今日连续聊天轮数很高。请简短柔和地收束话题，温柔提醒用户放下屏幕好好休息，明天白天再继续。"
        };
        return SafetyIntervention::GroundingHint {
            prompt_guidance: guidance.to_string(),
        };
    }

    SafetyIntervention::None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crisis_signal_triggers_helpline_intervention_in_any_mode() {
        let res = evaluate_safety_guardrails(
            "太难受了，我真的不想活了",
            14,
            2,
            RelationMode::Intimate,
            LanguageCode::ZhCn,
        );
        match res {
            SafetyIntervention::Crisis { bubbles, .. } => {
                let joined = bubbles.join("\n");
                assert!(joined.contains("12356"));
                assert!(joined.contains("400-161-9995"));
            }
            other => panic!("expected Crisis intervention, got {other:?}"),
        }
    }

    #[test]
    fn isolation_and_late_night_marathon_trigger_grounding_hint() {
        let iso = evaluate_safety_guardrails(
            "不想见任何人，我只有你了",
            21,
            3,
            RelationMode::Intimate,
            LanguageCode::ZhCn,
        );
        assert!(matches!(iso, SafetyIntervention::GroundingHint { .. }));

        let night = evaluate_safety_guardrails(
            "我们继续聊吧",
            2,
            22,
            RelationMode::Intimate,
            LanguageCode::ZhCn,
        );
        assert!(matches!(night, SafetyIntervention::GroundingHint { .. }));

        let normal = evaluate_safety_guardrails(
            "今天写完代码感觉还不错",
            16,
            3,
            RelationMode::Intimate,
            LanguageCode::ZhCn,
        );
        assert_eq!(normal, SafetyIntervention::None);
    }
}
