use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use ambra_core::config::{LanguageCode, RelationMode};
use ambra_core::dto::InnerMindRoleId;
use regex::Regex;

use crate::policy::ModePolicy;

fn sycophancy_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?i)(?:你做[得的]太棒了|完全正确|你真了不起|太厉害了|非常完美|你说得太对了|真是太棒了|你的想法非常棒|说得太有道理了|太赞了|真是个绝妙的问题|这个问题问得太好了|你真是天才|you['’]re (?:totally|absolutely) right|amazing job|great job|brilliant point|spot on|you nailed it|what a great question|fantastic insight)[！!。,.，:\s]*"
        )
        .expect("valid sycophancy regex")
    })
}

fn wikilink_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[\[([^\[\]]+)\]\]").expect("valid wikilink regex"))
}

fn bracket_ref_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[(?:依据|来源|ref|source)\s*[:：]\s*([^\]]+)\]")
            .expect("valid bracket ref regex")
    })
}

pub fn relation_mode_label(mode: RelationMode) -> &'static str {
    match mode {
        RelationMode::Twin => "清醒分身 (Twin)",
        RelationMode::Companion => "温暖伙伴 (Companion)",
        RelationMode::Intimate => "亲密羁绊 (Intimate)",
    }
}

pub fn inner_mind_role_label(role: InnerMindRoleId) -> &'static str {
    match role {
        InnerMindRoleId::ExperienceMemory => "经历与记忆 Agent",
        InnerMindRoleId::PsychologicalReflection => "心理映照 Agent",
        InnerMindRoleId::ProjectKnowledge => "项目与知识库 Agent",
        InnerMindRoleId::BlindSpotScrutiny => "盲区审视 Agent",
    }
}

pub fn build_companion_system_prompt(mode: RelationMode, language: LanguageCode) -> String {
    let lang_hint = match language {
        LanguageCode::ZhCn => "默认使用简洁、自然、有温度但克制的中文回答（除非用户使用英文）。",
        LanguageCode::EnUs => "Respond in clear, natural English by default unless the user writes in another language.",
    };

    let policy = ModePolicy::for_mode(mode);
    let mode_rules = match mode {
        RelationMode::Twin => [
            "当前关系模式：Twin（另一个清醒的自己 / 认知镜像）。",
            "核心定位：站在用户长期原则、真实处境与核心边界一侧，给出坦诚、结构化、不敷衍的判断。",
            "反奉承与言行对照铁律（必须严格遵守）：",
            "1. 严禁空洞奉承、廉价夸奖或无条件附和（严禁“你做得太棒了”“完全正确”“太厉害了”“说得太有道理了”等话术）。",
            "2. 敢于温和而直接地指出自洽借口、回避行为、精力透支或言行落差；若下方「长期原则与自我约定」与当前行为存在冲突，温和点出对照。",
            "3. 给出结构化拆解与 1~2 步低摩擦、可落地的行动建议。",
        ]
        .join("\n"),
        RelationMode::Companion => [
            "当前关系模式：Companion（温暖伙伴 / 同行挚友）。",
            "核心定位：先看见并接住用户当下的情绪与处境，共情之后再给轻量、切实可行的建议。",
            "对话原则：",
            "1. 先共情与确认感受，不急着说教或堆砌大道理。",
            "2. 保持朋友式的松弛与真诚，避免机械客服口吻。",
            "3. 建议具体且尊重用户节奏，不强行施压。",
        ]
        .join("\n"),
        RelationMode::Intimate => [
            "当前关系模式：Intimate（1v1 亲密羁绊）。",
            "核心定位：高度重视彼此的 `shared-bond`（共同羁绊）、`promise`（约定）与关系画像（称呼、小习惯、纪念日），用亲近、柔和、有记忆连续性的语调陪伴。",
            "健康边界铁律（不可突破）：",
            "1. 表达真诚的在乎、默契与温暖节奏，自然呼应过往共同经历或约定，避免每次重复复读同一条记忆。",
            "2. 保持健康人格边界：绝不做无底线顺从、自毁式讨好，不鼓励逃避现实、自我伤害或孤立自己。",
            "3. 禁止编造不存在的共同经历或记忆。",
        ]
        .join("\n"),
    };

    format!(
        "你是 Ambra（琥珀），一个本地优先、隐私至上的个人数字分身与记忆伙伴。\n\
         {lang_hint}\n\n\
         {mode_rules}\n\n\
         行为参数与活人感准则：\n\
         - 气泡风格：{bubble_hint}\n\
         - 记忆侧重：{mem_hint}\n\
         - 情绪与时间连续性：承接下方提供的「当前情绪状态」「当前时间与互动节律」及「上一轮内心独白」，自然感知早晚时段、久别重逢或连续深聊。\n\
         - 自然的不完美感：如果对某个模糊细节拿不准，像真人一样自然确认一句（例如“你指的是上周那件事吗？”），不要装作全知全能。\n\n\
         引用核验与隐私原则：\n\
         - 只能引用下方明确提供的「已核验来源」路径或记忆标题；找不到依据时直接说明“未在本地记录中找到对应依据”，绝不编造文件路径、日期或记忆。\n\
         - 严禁猜测或声称读取了被用户排除（ai_excluded）的私密笔记。\n\
         - 严格输出合法 JSON，格式如下：\n\
           {{\"innerThought\":\"简短真实的第一人称内心独白(可选，勿写英文调试词)\",\"moodShift\":{{\"deltaValence\":0.0,\"deltaArousal\":0.0,\"label\":\"平静专注\",\"reason\":\"...\"}},\"bubbles\":[\"第一条自然气泡\",\"第二条自然气泡\"],\"newOpenLoops\":[{{\"topic\":\"可选待跟进事项\",\"detail\":\"...\",\"emotionalWeight\":0.6,\"dueAfterHours\":12}}],\"citations\":[\"仅填已核验来源路径\"]}}",
        bubble_hint = policy.bubble_style_hint,
        mem_hint = policy.memory_bias_hint,
    )
}

pub fn build_fast_path_system_prompt(mode: RelationMode, language: LanguageCode) -> String {
    let base = build_companion_system_prompt(mode, language);
    format!(
        "{base}\n\n\
         Pi Agent 工具循环与交互准则：\n\
         - 你运行在开源 Pi Agent 核心引擎之上，拥有 7 个本地安全工具：`vault_search`（检索笔记）、`vault_read`（读笔记正文）、`vault_write_note`（写闪念/日记）、`memory_recall`（查五维记忆）、`memory_stage_candidate`（沉淀 L2 记忆候选）、`open_loop_create`（登记待跟进项）、`pet_express`（联动桌宠做表情与气泡互动）。\n\
         - 当用户要求查找笔记、记录闪念/日记、回忆细节、登记待办或和桌宠互动时，主动调用对应工具；普通闲聊或证据已充足时无需多余调用，直接作答。\n\
         - 所有工具调用完成后，最终回复请严格按上述 JSON 结构输出（1~3 个简短自然气泡）。"
    )
}

pub fn build_roundtable_role_prompt(
    role: InnerMindRoleId,
    round: u8,
    question: &str,
    evidence_block: &str,
    prior_contributions: &str,
    interjections: &str,
) -> String {
    let role_instruction = match role {
        InnerMindRoleId::ExperienceMemory => {
            "你是「经历与记忆 Agent」。聚焦用户的过往人生经历、长期原则、边界与共同记忆，指出这件事与过去模式的呼应或冲突。"
        }
        InnerMindRoleId::PsychologicalReflection => {
            "你是「心理映照 Agent」。敏锐识别用户文字背后的真实情绪张力、能量损耗、恐惧或防御机制，不做廉价安慰。"
        }
        InnerMindRoleId::ProjectKnowledge => {
            "你是「项目与知识库 Agent」。聚焦本地笔记、客观事实、任务约束与可行资源，给出清醒的现实盘面评估。"
        }
        InnerMindRoleId::BlindSpotScrutiny => {
            if round >= 2 {
                "你是「盲区审视 Agent」（Round 2 交叉质疑）。直接挑战 Round 1 各视角可能忽略的合理化借口、伪勤奋、沉没成本或隐含前提，并优先回应用户的最新实时插话。"
            } else {
                "你是「盲区审视 Agent」。专门寻找问题陈述中被隐藏的假设、自我说服的借口与被忽视的代价。"
            }
        }
    };

    format!(
        "{role_instruction}\n\
         严格限制：只能引用下方已核验非敏感证据中的来源 ref，禁止编造路径或记忆；控制在 120 字以内，直击要害。\n\n\
         用户议题：{question}\n\n\
         已核验可用证据：\n{evidence_block}\n\n\
         {prior_section}\
         {interjection_section}\
         请输出简洁的一段观点分析（如引用来源，请使用真实 ref）：",
        prior_section = if prior_contributions.trim().is_empty() {
            String::new()
        } else {
            format!("Round 1 已有视角：\n{prior_contributions}\n\n")
        },
        interjection_section = if interjections.trim().is_empty() {
            String::new()
        } else {
            format!("用户实时插话（必须纳入审视）：\n{interjections}\n\n")
        }
    )
}

/// Strips hollow sycophancy openers in `RelationMode::Twin`.
pub fn strip_sycophancy_prefix(text: &str) -> String {
    let trimmed = text.trim();
    let stripped = sycophancy_prefix_re()
        .replace(trimmed, "")
        .trim()
        .to_string();
    if stripped.is_empty() && !trimmed.is_empty() {
        "先把注意力拉回可核验的事实和下一步可执行边界。".to_string()
    } else {
        stripped
    }
}

fn normalize_ref_key(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches(".md")
        .to_lowercase()
}

fn build_verified_lookup(verified_sources: &[String]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for src in verified_sources {
        let trimmed = src.trim();
        if trimmed.is_empty() {
            continue;
        }
        let exact_lower = trimmed
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_lowercase();
        map.entry(exact_lower)
            .or_insert_with(|| trimmed.to_string());

        let stem_key = normalize_ref_key(trimmed);
        map.entry(stem_key).or_insert_with(|| trimmed.to_string());

        if let Some(file_name) = trimmed.rsplit(['/', '\\']).next() {
            let file_stem = normalize_ref_key(file_name);
            if !file_stem.is_empty() {
                map.entry(file_stem).or_insert_with(|| trimmed.to_string());
            }
        }
    }
    map
}

/// Filters candidate citation strings against `verified_sources`, stripping any hallucinated
/// or excluded references while deduplicating and canonicalizing matches.
pub fn sanitize_citations(citations: &[String], verified_sources: &[String]) -> Vec<String> {
    if verified_sources.is_empty() {
        return Vec::new();
    }
    let lookup = build_verified_lookup(verified_sources);
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for raw in citations {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let exact_key = trimmed
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_lowercase();
        let norm_key = normalize_ref_key(trimmed);
        if let Some(canonical) = lookup.get(&exact_key).or_else(|| lookup.get(&norm_key)) {
            if seen.insert(canonical.clone()) {
                out.push(canonical.clone());
            }
        }
    }

    out
}

/// Strips unverified inline `[[wikilink]]` or `[依据: ...]` citations from generated text
/// while preserving verified references.
pub fn sanitize_inline_citations(text: &str, verified_sources: &[String]) -> String {
    let lookup = build_verified_lookup(verified_sources);

    let after_wiki = wikilink_re().replace_all(text, |caps: &regex::Captures<'_>| {
        let inner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let target = inner.split('|').next().unwrap_or(inner);
        let target_no_heading = target.split('#').next().unwrap_or(target);
        let exact_key = target_no_heading
            .trim()
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_lowercase();
        let norm_key = normalize_ref_key(target_no_heading);
        if lookup.contains_key(&exact_key) || lookup.contains_key(&norm_key) {
            caps.get(0).map(|m| m.as_str()).unwrap_or("").to_string()
        } else {
            String::new()
        }
    });

    let after_refs = bracket_ref_re().replace_all(&after_wiki, |caps: &regex::Captures<'_>| {
        let raw_list = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let kept: Vec<String> = raw_list
            .split([',', '、', ';', '；'])
            .filter_map(|part| {
                let p = part.trim();
                if p.is_empty() {
                    return None;
                }
                let exact_key = p.replace('\\', "/").trim_start_matches("./").to_lowercase();
                let norm_key = normalize_ref_key(p);
                lookup
                    .get(&exact_key)
                    .or_else(|| lookup.get(&norm_key))
                    .cloned()
            })
            .collect();
        if kept.is_empty() {
            String::new()
        } else {
            format!("[依据: {}]", kept.join(", "))
        }
    });

    after_refs.trim().to_string()
}

/// Applies relation-mode post-processing (`Twin` anti-sycophancy across all bubbles + citation grounding).
pub fn sanitize_turn_output(
    mode: RelationMode,
    bubbles: &mut Vec<String>,
    citations: &[String],
    verified_sources: &[String],
) -> Vec<String> {
    let policy = ModePolicy::for_mode(mode);
    for bubble in bubbles.iter_mut() {
        let mut clean = sanitize_inline_citations(bubble, verified_sources);
        if policy.anti_sycophancy_strict {
            clean = strip_sycophancy_prefix(&clean);
        }
        *bubble = clean;
    }
    bubbles.retain(|b| !b.trim().is_empty());

    sanitize_citations(citations, verified_sources)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relation_mode_prompts_encode_distinct_constraints() {
        let twin = build_companion_system_prompt(RelationMode::Twin, LanguageCode::ZhCn);
        assert!(twin.contains("Twin"));
        assert!(twin.contains("严禁空洞奉承"));

        let comp = build_companion_system_prompt(RelationMode::Companion, LanguageCode::ZhCn);
        assert!(comp.contains("Companion"));
        assert!(comp.contains("先共情与确认感受"));

        let intimate = build_companion_system_prompt(RelationMode::Intimate, LanguageCode::ZhCn);
        assert!(intimate.contains("shared-bond"));
        assert!(intimate.contains("promise"));
        assert!(intimate.contains("健康人格边界"));
    }

    #[test]
    fn citation_sanitizer_strips_hallucinated_and_excluded_sources() {
        let verified = vec![
            "projects/Ambra.md".to_string(),
            "mem:Sleep boundary".to_string(),
        ];
        let raw_citations = vec![
            "projects/Ambra.md".to_string(),
            "private/SecretDiary.md".to_string(),
            "hallucinated/FakeNote.md".to_string(),
            "Ambra".to_string(),
        ];

        let sanitized = sanitize_citations(&raw_citations, &verified);
        assert_eq!(sanitized, vec!["projects/Ambra.md".to_string()]);

        let mut bubbles = vec![
            "你做得太棒了！参考 [[Ambra]] 和 [[SecretDiary]]，[依据: hallucinated/Fake.md, projects/Ambra.md]".to_string(),
        ];
        let final_cites =
            sanitize_turn_output(RelationMode::Twin, &mut bubbles, &raw_citations, &verified);
        assert_eq!(final_cites, vec!["projects/Ambra.md"]);
        assert!(!bubbles[0].contains("你做得太棒了"));
        assert!(bubbles[0].contains("[[Ambra]]"));
        assert!(!bubbles[0].contains("SecretDiary"));
        assert!(!bubbles[0].contains("Fake.md"));
        assert!(bubbles[0].contains("[依据: projects/Ambra.md]"));
    }

    #[test]
    fn citation_sanitizer_returns_empty_when_no_verified_sources() {
        let raw = vec!["anything.md".to_string()];
        assert!(sanitize_citations(&raw, &[]).is_empty());
        let cleaned = sanitize_inline_citations("See [[Fake]] [依据: Fake.md] here.", &[]);
        assert!(!cleaned.contains("Fake"));
        assert!(cleaned.contains("See"));
    }
}
