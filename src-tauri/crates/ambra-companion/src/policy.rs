use ambra_core::config::RelationMode;
use chrono::{DateTime, Datelike, Timelike, Utc, Weekday};

use crate::mood::elapsed_hours_since;

/// Behavioral policy parameters that differentiate `Twin`, `Companion`, and `Intimate`
/// across LLM sampling, mood sensitivity, proactive cadence, routing, and memory bias.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModePolicy {
    pub temperature: f32,
    pub mood_damping: f64,
    pub proactive_daily_cap: u32,
    pub silence_trigger_hours: f64,
    pub silence_trigger_score: f64,
    pub auto_roundtable: bool,
    pub anti_sycophancy_strict: bool,
    pub cadence_multiplier: f64,
    pub bubble_style_hint: &'static str,
    pub memory_bias_hint: &'static str,
}

impl ModePolicy {
    pub fn for_mode(mode: RelationMode) -> Self {
        match mode {
            RelationMode::Twin => Self {
                temperature: 0.30,
                mood_damping: 0.20,
                proactive_daily_cap: 2,
                silence_trigger_hours: 48.0,
                silence_trigger_score: 0.56,
                auto_roundtable: true,
                anti_sycophancy_strict: true,
                cadence_multiplier: 0.85,
                bubble_style_hint: "1~2 条精炼结构化气泡：先给核心判断，再给 1~2 步低摩擦行动",
                memory_bias_hint: "优先对照用户的长期原则、个人边界、项目目标与过往决策",
            },
            RelationMode::Companion => Self {
                temperature: 0.55,
                mood_damping: 0.35,
                proactive_daily_cap: 4,
                silence_trigger_hours: 24.0,
                silence_trigger_score: 0.60,
                auto_roundtable: false,
                anti_sycophancy_strict: false,
                cadence_multiplier: 1.00,
                bubble_style_hint: "1~3 条自然口语气泡：先接住情绪与状态，再给轻量、不施压的建议",
                memory_bias_hint: "关注用户的情绪经历、生活状态与近期在意的事",
            },
            RelationMode::Intimate => Self {
                temperature: 0.70,
                mood_damping: 0.50,
                proactive_daily_cap: 6,
                silence_trigger_hours: 18.0,
                silence_trigger_score: 0.65,
                auto_roundtable: false,
                anti_sycophancy_strict: false,
                cadence_multiplier: 1.15,
                bubble_style_hint:
                    "2~4 条温柔自然的短句气泡：像熟稔且在乎你的人聊天，称呼和习惯保持一致",
                memory_bias_hint: "珍视彼此的共同羁绊、约定、称呼与小习惯，但避免机械复读同一件事",
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserAffect {
    Stressed,
    SadExhausted,
    Frustrated,
    Joyful,
    Reflective,
    Neutral,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserAffectSignal {
    pub affect: UserAffect,
    pub guidance: &'static str,
    pub fallback_delta_v: f64,
    pub fallback_delta_a: f64,
    pub fallback_label: &'static str,
    pub fallback_reason: &'static str,
}

/// Lightweight deterministic affect pre-classifier used to guide Companion empathy
/// and supply grounded fallback mood shifts when an LLM omits `moodShift`.
pub fn detect_user_affect(text: &str) -> UserAffectSignal {
    let lower = text.to_lowercase();
    let has_any = |kws: &[&str]| kws.iter().any(|k| lower.contains(k));

    if has_any(&[
        "好累",
        "疲惫",
        "崩溃",
        "难过",
        "委屈",
        "想哭",
        "撑不住",
        "失落",
        "孤独",
        "低落",
        "exhausted",
        "sad",
        "burnt out",
        "burnout",
        "lonely",
        "heartbroken",
    ]) {
        return UserAffectSignal {
            affect: UserAffect::SadExhausted,
            guidance: "用户流露出疲惫或低落：请先温柔接住情绪与辛苦，放慢节奏，不要一上来就讲大道理或催进度。",
            fallback_delta_v: -0.22,
            fallback_delta_a: -0.05,
            fallback_label: "关切柔和",
            fallback_reason: "察觉到用户有些疲惫低落",
        };
    }

    if has_any(&[
        "焦虑",
        "紧张",
        "压力",
        "来不及",
        "赶不上",
        "deadline",
        "失眠",
        "慌",
        "害怕",
        "anxious",
        "stressed",
        "overwhelmed",
        "panic",
    ]) {
        return UserAffectSignal {
            affect: UserAffect::Stressed,
            guidance:
                "用户处于焦虑/高压状态：先帮其稳住呼吸感，再把眼前焦虑收窄到一个最小可控动作。",
            fallback_delta_v: -0.10,
            fallback_delta_a: 0.20,
            fallback_label: "沉稳关切",
            fallback_reason: "察觉到用户面临压力与焦虑",
        };
    }

    if has_any(&[
        "烦死了",
        "气死",
        "受不了",
        "卡住",
        "怎么又",
        "报错",
        "崩溃了",
        "讨厌",
        "frustrated",
        "annoyed",
        "angry",
        "stuck",
    ]) {
        return UserAffectSignal {
            affect: UserAffect::Frustrated,
            guidance: "用户带着烦躁或受挫感：先承认这件事确实让人恼火，再利落聚焦卡点。",
            fallback_delta_v: -0.14,
            fallback_delta_a: 0.25,
            fallback_label: "敏锐专注",
            fallback_reason: "陪用户处理令人受挫的卡点",
        };
    }

    if has_any(&[
        "开心",
        "太爽了",
        "搞定了",
        "成功了",
        "通过了",
        "哈哈",
        "好耶",
        "突破",
        "终于",
        "happy",
        "excited",
        "awesome",
        "yay",
        "succeeded",
        "shipped",
    ]) {
        return UserAffectSignal {
            affect: UserAffect::Joyful,
            guidance:
                "用户正在分享开心或进展：真诚回应这份喜悦，具体肯定其推进的细节（避免空洞浮夸）。",
            fallback_delta_v: 0.30,
            fallback_delta_a: 0.22,
            fallback_label: "明快欣喜",
            fallback_reason: "与用户共享进展与好消息",
        };
    }

    if has_any(&[
        "复盘",
        "思考",
        "纠结",
        "取舍",
        "值不值得",
        "方向",
        "长期",
        "迷茫",
        "反思",
        "reflect",
        "tradeoff",
        "decision",
        "direction",
    ]) {
        return UserAffectSignal {
            affect: UserAffect::Reflective,
            guidance: "用户在做深度思考或取舍：保持沉静清醒，帮助理清事实与长期边界。",
            fallback_delta_v: 0.05,
            fallback_delta_a: 0.08,
            fallback_label: "沉思清醒",
            fallback_reason: "陪用户梳理长期思考与取舍",
        };
    }

    UserAffectSignal {
        affect: UserAffect::Neutral,
        guidance: "情绪相对平稳：保持自然松弛的交流节奏。",
        fallback_delta_v: 0.04,
        fallback_delta_a: 0.02,
        fallback_label: "平静专注",
        fallback_reason: "日常自然对话",
    }
}

/// Computes gradual relationship growth increments (`delta_familiarity`, `delta_trust`) per turn.
pub fn compute_turn_growth(mode: RelationMode, user_chars: usize) -> (f64, f64) {
    let depth_bonus = if user_chars >= 60 {
        1.4
    } else if user_chars >= 20 {
        1.0
    } else {
        0.6
    };
    match mode {
        RelationMode::Twin => (0.6 * depth_bonus, 0.9 * depth_bonus),
        RelationMode::Companion => (0.9 * depth_bonus, 0.8 * depth_bonus),
        RelationMode::Intimate => (1.2 * depth_bonus, 1.0 * depth_bonus),
    }
}

pub fn period_of_day_zh(hour: u32) -> &'static str {
    match hour {
        0..=4 => "凌晨深夜",
        5..=7 => "清晨",
        8..=11 => "上午",
        12..=13 => "午间",
        14..=17 => "下午",
        18..=21 => "傍晚/晚间",
        _ => "深夜",
    }
}

fn weekday_zh(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "星期一",
        Weekday::Tue => "星期二",
        Weekday::Wed => "星期三",
        Weekday::Thu => "星期四",
        Weekday::Fri => "星期五",
        Weekday::Sat => "星期六",
        Weekday::Sun => "星期日",
    }
}

/// Builds a concise temporal awareness summary injected into prompts so Ambra naturally
/// understands time of day, silence gaps, and daily rhythm.
pub fn format_temporal_context<Tz: chrono::TimeZone>(
    now_utc: DateTime<Utc>,
    now_local: DateTime<Tz>,
    last_interaction_at: Option<&str>,
    today_user_turns: usize,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let hour = now_local.hour();
    let date_str = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        now_local.year(),
        now_local.month(),
        now_local.day(),
        hour,
        now_local.minute()
    );
    let period = period_of_day_zh(hour);
    let wd = weekday_zh(now_local.weekday());

    let gap_desc = match last_interaction_at {
        None => "这是你们今天的首次接触".to_string(),
        Some(ts) => {
            let hours = elapsed_hours_since(Some(ts), now_utc);
            if hours < 0.08 {
                "刚刚才聊过（连续对话中）".to_string()
            } else if hours < 1.0 {
                format!("距离上次对话约 {} 分钟", (hours * 60.0).round() as u32)
            } else if hours < 24.0 {
                format!("距离上次对话约 {:.1} 小时", hours)
            } else {
                format!("距离上次对话已隔约 {:.1} 天", hours / 24.0)
            }
        }
    };

    format!(
        "- 本地时间：{date_str} {wd}（{period}）\n- 互动间隔：{gap_desc}\n- 今日已对话轮数：{today_user_turns}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn mode_policies_differentiate_all_three_modes() {
        let twin = ModePolicy::for_mode(RelationMode::Twin);
        let comp = ModePolicy::for_mode(RelationMode::Companion);
        let intimate = ModePolicy::for_mode(RelationMode::Intimate);

        assert!(twin.temperature < comp.temperature && comp.temperature < intimate.temperature);
        assert!(twin.mood_damping < comp.mood_damping && comp.mood_damping < intimate.mood_damping);
        assert!(twin.proactive_daily_cap < comp.proactive_daily_cap);
        assert!(comp.proactive_daily_cap < intimate.proactive_daily_cap);
        assert!(twin.auto_roundtable);
        assert!(!comp.auto_roundtable);
        assert!(!intimate.auto_roundtable);
        assert!(intimate.silence_trigger_hours < comp.silence_trigger_hours);
        assert!(comp.silence_trigger_hours < twin.silence_trigger_hours);
    }

    #[test]
    fn detect_user_affect_classifies_emotional_cues() {
        assert_eq!(
            detect_user_affect("今天加班到崩溃好累").affect,
            UserAffect::SadExhausted
        );
        assert_eq!(
            detect_user_affect("明早 deadline 好焦虑").affect,
            UserAffect::Stressed
        );
        assert_eq!(
            detect_user_affect("这个 bug 又报错烦死了").affect,
            UserAffect::Frustrated
        );
        assert_eq!(
            detect_user_affect("太爽了，测试全部通过了！").affect,
            UserAffect::Joyful
        );
        assert_eq!(
            detect_user_affect("我在复盘长期方向和取舍").affect,
            UserAffect::Reflective
        );
        assert_eq!(
            detect_user_affect("帮我查一下昨天的笔记").affect,
            UserAffect::Neutral
        );
    }

    #[test]
    fn temporal_context_formats_period_and_gap() {
        let now = Utc.with_ymd_and_hms(2026, 12, 13, 15, 30, 0).unwrap();
        let prev = (now - chrono::Duration::hours(30)).to_rfc3339();
        let ctx = format_temporal_context(now, now, Some(&prev), 4);
        assert!(ctx.contains("下午"));
        assert!(ctx.contains("1.2 天") || ctx.contains("1.3 天"));
        assert!(ctx.contains("今日已对话轮数：4"));
    }
}
