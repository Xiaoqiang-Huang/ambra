use std::sync::Arc;

use ambra_ai::{AiClient, AiSlotKind, ChatCompletionRequest, ChatMessageInput};
use ambra_core::config::{LanguageCode, RelationMode};
use ambra_core::dto::{
    BudgetBucket, ChatMessageDto, ChatSessionDto, ChatSessionMode, MessageOrigin, OpenLoopDto,
    OpenLoopStatus,
};
use ambra_core::{AiProviderKind, AiSlotConfig, AmbraError, AppConfig, FocusSnapshot};
use ambra_db::repos::companion_repo::{CompanionStateUpdate, NewChatMessage};
use ambra_db::repos::screen_repo::RecentFocusStats;
use ambra_db::DbHandle;
use chrono::{DateTime, Duration, Local, NaiveTime, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::cadence::split_into_bubbles;
use crate::loops::list_and_expire_loops;
use crate::mood::{decay_mood_toward_baseline, elapsed_hours_since, MoodSnapshot};
use crate::policy::ModePolicy;
use crate::prompts::strip_sycophancy_prefix;
use crate::state::CompanionRuntime;

pub const PROACTIVE_TRIGGER_THRESHOLD: f64 = 0.55;
pub const FLOW_PROTECTION_FOCUS_THRESHOLD: u8 = 75;
pub const FLOW_PROTECTION_LOOKBACK_MINUTES: i64 = 20;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PulseSuppressionReason {
    Disabled,
    QuietHours,
    Cooldown,
    DailyLimitReached,
    BudgetExceeded,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum PulseDecision {
    Suppressed(PulseSuppressionReason),
    FlowProtected {
        focus_score: i64,
    },
    BelowThreshold {
        score: f64,
    },
    Dispatched {
        score: f64,
        reason: String,
        message: ChatMessageDto,
    },
}

#[derive(Debug, Clone)]
pub struct ProactivePulseOptions {
    pub enabled: bool,
}

impl Default for ProactivePulseOptions {
    fn default() -> Self {
        Self { enabled: true }
    }
}

pub fn parse_hh_mm(raw: &str) -> Option<NaiveTime> {
    let trimmed = raw.trim();
    NaiveTime::parse_from_str(trimmed, "%H:%M")
        .ok()
        .or_else(|| NaiveTime::parse_from_str(trimmed, "%H:%M:%S").ok())
}

/// Checks whether `now_local` falls within `[start, end)`, handling midnight wrap (`start > end`).
pub fn is_in_quiet_hours(now_local: NaiveTime, start_str: &str, end_str: &str) -> bool {
    let Some(start) = parse_hh_mm(start_str) else {
        return false;
    };
    let Some(end) = parse_hh_mm(end_str) else {
        return false;
    };
    if start == end {
        return false;
    }
    if start > end {
        now_local >= start || now_local < end
    } else {
        now_local >= start && now_local < end
    }
}

pub struct ProactivePulseEngine;

impl ProactivePulseEngine {
    pub async fn tick(
        db: &DbHandle,
        runtime: &CompanionRuntime,
        config: &AppConfig,
        ai_client: &dyn AiClient,
        background_api_key: Option<&str>,
        chat_api_key: Option<&str>,
    ) -> Result<PulseDecision, AmbraError> {
        let now_utc = Utc::now();
        let now_local_dt = Local::now();
        let now_local = now_local_dt.time();
        let today_local = now_local_dt.format("%Y-%m-%d").to_string();
        Self::tick_at(
            db,
            runtime,
            config,
            ai_client,
            background_api_key,
            chat_api_key,
            now_utc,
            now_local,
            &today_local,
            ProactivePulseOptions::default(),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn tick_at(
        db: &DbHandle,
        runtime: &CompanionRuntime,
        config: &AppConfig,
        ai_client: &dyn AiClient,
        background_api_key: Option<&str>,
        chat_api_key: Option<&str>,
        now_utc: DateTime<Utc>,
        now_local: NaiveTime,
        today_local: &str,
        options: ProactivePulseOptions,
    ) -> Result<PulseDecision, AmbraError> {
        // 1. Zero-token disabled check
        if !options.enabled
            || config.companion.proactive_daily_limit == 0
            || config.budgets.daily_proactive_limit == 0
        {
            return Ok(PulseDecision::Suppressed(PulseSuppressionReason::Disabled));
        }

        // 2. Zero-token quiet hours check (supports midnight wrap)
        if is_in_quiet_hours(
            now_local,
            &config.companion.quiet_hours_start,
            &config.companion.quiet_hours_end,
        ) {
            return Ok(PulseDecision::Suppressed(
                PulseSuppressionReason::QuietHours,
            ));
        }

        let companion_repo = db.companion();
        let state = companion_repo.get_state().await?;
        let policy = ModePolicy::for_mode(state.relation_mode);
        let stored_proactive_date = read_today_proactive_date(db).await?;

        // Exponentially decay mood toward baseline (0.15, 0.25) based on elapsed hours since updated_at.
        let elapsed_since_state_update = elapsed_hours_since(Some(&state.updated_at), now_utc);
        let decayed_mood = if elapsed_since_state_update > 0.01 {
            decay_mood_toward_baseline(&MoodSnapshot::from(&state), elapsed_since_state_update)
        } else {
            MoodSnapshot::from(&state)
        };
        let mood_changed = (decayed_mood.valence - state.mood_valence).abs() > 1e-4
            || (decayed_mood.arousal - state.mood_arousal).abs() > 1e-4
            || decayed_mood.label != state.mood_label;

        // Reset daily count on day rollover.
        let effective_daily_count = if stored_proactive_date.as_deref() == Some(today_local) {
            state.today_proactive_count
        } else {
            if state.today_proactive_count > 0 || stored_proactive_date.is_some() {
                let _ = companion_repo
                    .update_state(CompanionStateUpdate {
                        today_proactive_date: Some(today_local.to_string()),
                        today_proactive_count: Some(0),
                        ..Default::default()
                    })
                    .await;
            }
            0
        };

        // 3. Zero-token cooldown check
        if config.companion.proactive_cooldown_minutes > 0 {
            if let Some(last_raw) = state.last_proactive_at.as_deref() {
                if let Ok(last_dt) = DateTime::parse_from_rfc3339(last_raw.trim()) {
                    let last_utc = last_dt.with_timezone(&Utc);
                    let cooldown =
                        Duration::minutes(i64::from(config.companion.proactive_cooldown_minutes));
                    if now_utc < last_utc + cooldown {
                        return Ok(PulseDecision::Suppressed(PulseSuppressionReason::Cooldown));
                    }
                }
            }
        }

        // 4. Zero-token daily limit check (respects user cap & mode cap)
        let effective_daily_limit = config
            .companion
            .proactive_daily_limit
            .min(policy.proactive_daily_cap);
        if effective_daily_count >= effective_daily_limit {
            return Ok(PulseDecision::Suppressed(
                PulseSuppressionReason::DailyLimitReached,
            ));
        }

        // 5. Flow Protection (live ScreenStateReader + last 20m ScreenRepo)
        let live = runtime.current_focus_snapshot().await?;
        let since_20m =
            (now_utc - Duration::minutes(FLOW_PROTECTION_LOOKBACK_MINUTES)).to_rfc3339();
        let recent = db.screen().recent_focus_stats(since_20m).await?;

        let live_flow = live.focus_score >= FLOW_PROTECTION_FOCUS_THRESHOLD && !live.stuck_signal;
        let recent_flow = recent.block_count > 0
            && recent.avg_focus_score >= FLOW_PROTECTION_FOCUS_THRESHOLD
            && !recent.any_stuck_signal;

        if live_flow || recent_flow {
            let focus_score = if live_flow {
                i64::from(live.focus_score)
            } else {
                i64::from(recent.avg_focus_score)
            };
            return Ok(PulseDecision::FlowProtected { focus_score });
        }

        // 6. Trigger scoring (still zero-token)
        let open_loops =
            list_and_expire_loops(&companion_repo, Some(OpenLoopStatus::Open), now_utc).await?;
        let due_loop = select_due_open_loop(&open_loops, now_utc);

        let mut score = 0.0_f64;
        let mut reasons: Vec<&'static str> = Vec::new();

        if due_loop.is_some() {
            score += 0.60;
            reasons.push("due_open_loop");
        }

        let late_night_active = now_local.hour() >= 22
            && live.idle_sec < 120
            && (live.focus_score > 0 || !live.app_name.trim().is_empty() || recent.block_count > 0);
        if live.stuck_signal || recent.any_stuck_signal || late_night_active {
            score += 0.55;
            if live.stuck_signal || recent.any_stuck_signal {
                reasons.push("stuck_signal");
            } else {
                reasons.push("late_night_active");
            }
        }

        // B3: Prolonged silence reaches threshold cleanly according to ModePolicy (no 36h cutoff).
        if let Some(last_inter_raw) = state.last_user_interaction_at.as_deref() {
            let silence_hours = elapsed_hours_since(Some(last_inter_raw), now_utc);
            if silence_hours >= policy.silence_trigger_hours {
                score += policy.silence_trigger_score;
                reasons.push("long_silence");
            }
        }

        let deep_focus_wrap_up = recent.block_count > 0
            && recent.avg_focus_score >= 70
            && recent.total_duration_sec >= 900
            && (live.idle_sec >= 60 || live.focus_score < 50);
        if deep_focus_wrap_up {
            score += 0.40;
            reasons.push("deep_focus_wrap_up");
        }

        // Anniversary date check from relationship_profile core block (MM-DD / M月D日).
        if has_anniversary_match_today(db, today_local).await {
            score += 0.65;
            reasons.push("anniversary_today");
        }

        let capped_score = score.min(1.0);
        if capped_score < PROACTIVE_TRIGGER_THRESHOLD {
            if mood_changed {
                let _ = companion_repo
                    .update_state(CompanionStateUpdate {
                        mood_valence: Some(decayed_mood.valence),
                        mood_arousal: Some(decayed_mood.arousal),
                        mood_label: Some(decayed_mood.label),
                        mood_reason: Some(decayed_mood.reason),
                        ..Default::default()
                    })
                    .await;
            }
            return Ok(PulseDecision::BelowThreshold {
                score: capped_score,
            });
        }

        // 7. Budget gate
        match db
            .budget()
            .try_consume(
                today_local.to_string(),
                BudgetBucket::Proactive,
                config.budgets.daily_proactive_limit,
                0,
                0,
            )
            .await
        {
            Ok(_) => {}
            Err(AmbraError::BudgetExceeded(_)) => {
                return Ok(PulseDecision::Suppressed(
                    PulseSuppressionReason::BudgetExceeded,
                ));
            }
            Err(err) => return Err(err),
        }

        // B5: Dispatch into user's active conversation session and supply mood/memory/recent chat context.
        let session = ensure_proactive_session(&companion_repo).await?;
        let recent_msgs = companion_repo
            .list_recent_messages(session.id.clone(), 3)
            .await
            .unwrap_or_default();
        let core_blocks = db.memory().get_core_blocks().await.unwrap_or_default();

        let reason_summary = reasons.join("+");
        let bubbles = generate_proactive_bubbles(
            db,
            config,
            ai_client,
            background_api_key,
            chat_api_key,
            today_local,
            now_local,
            state.relation_mode,
            &decayed_mood,
            due_loop,
            &live,
            &recent,
            &core_blocks,
            &recent_msgs,
            &reason_summary,
        )
        .await;

        // B2: Write an authentic human first-person inner thought instead of raw debug metrics.
        let human_thought = build_proactive_inner_thought(
            state.relation_mode,
            config.language,
            due_loop,
            &reason_summary,
        );

        let message = companion_repo
            .append_message(NewChatMessage {
                id: None,
                session_id: session.id,
                role: "assistant".to_string(),
                bubbles,
                inner_thought: Some(human_thought),
                citations: Vec::new(),
                origin: MessageOrigin::Proactive,
            })
            .await?;

        companion_repo
            .update_state(CompanionStateUpdate {
                mood_valence: mood_changed.then_some(decayed_mood.valence),
                mood_arousal: mood_changed.then_some(decayed_mood.arousal),
                mood_label: mood_changed.then_some(decayed_mood.label),
                mood_reason: mood_changed.then_some(decayed_mood.reason),
                last_proactive_at: Some(now_utc.to_rfc3339()),
                today_proactive_date: Some(today_local.to_string()),
                today_proactive_count: Some(effective_daily_count.saturating_add(1)),
                ..Default::default()
            })
            .await?;

        if let Some(loop_item) = due_loop {
            let _ = companion_repo
                .update_open_loop_status(loop_item.id.clone(), OpenLoopStatus::FollowedUp)
                .await?;
        }

        Ok(PulseDecision::Dispatched {
            score: capped_score,
            reason: reason_summary,
            message,
        })
    }
}

async fn read_today_proactive_date(db: &DbHandle) -> Result<Option<String>, AmbraError> {
    db.read(|conn| {
        let mut stmt = conn
            .prepare("SELECT today_proactive_date FROM companion_state WHERE id = 1")
            .map_err(|e| {
                AmbraError::Database(format!("Failed to prepare today_proactive_date: {e}"))
            })?;
        let mut rows = stmt
            .query_map([], |r| r.get::<_, Option<String>>(0))
            .map_err(|e| {
                AmbraError::Database(format!("Failed to query today_proactive_date: {e}"))
            })?;
        match rows.next() {
            Some(Ok(val)) => Ok(val),
            Some(Err(e)) => Err(AmbraError::Database(format!(
                "Failed to read today_proactive_date: {e}"
            ))),
            None => Ok(None),
        }
    })
    .await
}

fn select_due_open_loop(loops: &[OpenLoopDto], now_utc: DateTime<Utc>) -> Option<&OpenLoopDto> {
    loops
        .iter()
        .filter(|l| l.status == OpenLoopStatus::Open)
        .filter(|l| {
            let due_ok = DateTime::parse_from_rfc3339(l.due_after.trim())
                .map(|dt| dt.with_timezone(&Utc) <= now_utc)
                .unwrap_or(false);
            let not_expired = DateTime::parse_from_rfc3339(l.expires_at.trim())
                .map(|dt| dt.with_timezone(&Utc) > now_utc)
                .unwrap_or(false);
            due_ok && not_expired
        })
        .max_by(|a, b| a.emotional_weight.total_cmp(&b.emotional_weight))
}

async fn ensure_proactive_session(
    repo: &ambra_db::repos::CompanionRepo,
) -> Result<ChatSessionDto, AmbraError> {
    if let Some(active) = repo.most_recent_active_session().await? {
        return Ok(active);
    }
    repo.create_session("Ambra 对话".to_string(), ChatSessionMode::Companion)
        .await
}

fn build_proactive_inner_thought(
    relation_mode: RelationMode,
    language: LanguageCode,
    due_loop: Option<&OpenLoopDto>,
    reason_summary: &str,
) -> String {
    if language == LanguageCode::EnUs {
        if let Some(lp) = due_loop {
            return format!(
                "I remembered we were keeping an eye on \"{}\", so I wanted to gently check how it's going.",
                lp.topic
            );
        }
        if reason_summary.contains("stuck_signal") {
            return "It seemed like you hit a sticky spot for a bit—thought I'd quietly offer a fresh pair of eyes.".to_string();
        }
        if reason_summary.contains("late_night_active") {
            return "Noticed it's getting late and you're still up; wanted to gently remind you to rest.".to_string();
        }
        if reason_summary.contains("long_silence") {
            return "We haven't caught up in a little while, so I wanted to say a quiet hello."
                .to_string();
        }
        return "Just checking in briefly while you have a natural breathing room.".to_string();
    }

    if let Some(lp) = due_loop {
        return match relation_mode {
            RelationMode::Twin => format!(
                "之前一起记下的「{}」到复盘节点了，主动跟进确认一下进展。",
                lp.topic
            ),
            RelationMode::Companion => format!(
                "忽然记起之前聊过的「{}」，轻声问候一句，看看你现在感觉如何。",
                lp.topic
            ),
            RelationMode::Intimate => format!(
                "心里一直挂念着你提到的「{}」，趁你不忙的时候轻轻问一句。",
                lp.topic
            ),
        };
    }
    if reason_summary.contains("stuck_signal") {
        return "察觉到你好像在一个卡点上停了一会儿，想帮你把问题拆小一点。".to_string();
    }
    if reason_summary.contains("late_night_active") {
        return "看时间已经挺晚了你还在忙，忍不住轻轻提醒一句早点休息。".to_string();
    }
    if reason_summary.contains("long_silence") {
        return match relation_mode {
            RelationMode::Intimate => {
                "好一阵子没听见你的动静了，有点想你，轻轻打个招呼。".to_string()
            }
            _ => "有段时间没聊了，想起你最近的节奏，过来轻轻问候一下。".to_string(),
        };
    }
    "看到你刚结束一段专注，正好趁这个空隙轻声打个招呼。".to_string()
}

fn slot_is_usable(slot: &AiSlotConfig) -> bool {
    slot.enabled && slot.provider != AiProviderKind::Disabled && !slot.model.trim().is_empty()
}

#[allow(clippy::too_many_arguments)]
async fn generate_proactive_bubbles(
    db: &DbHandle,
    config: &AppConfig,
    ai_client: &dyn AiClient,
    background_api_key: Option<&str>,
    chat_api_key: Option<&str>,
    today_local: &str,
    now_local: NaiveTime,
    relation_mode: RelationMode,
    mood: &MoodSnapshot,
    due_loop: Option<&OpenLoopDto>,
    live: &FocusSnapshot,
    recent: &RecentFocusStats,
    core_blocks: &[ambra_core::dto::CoreMemoryBlockDto],
    recent_msgs: &[ChatMessageDto],
    reason_summary: &str,
) -> Vec<String> {
    let selected = if slot_is_usable(&config.ai_slots.background) {
        Some((
            &config.ai_slots.background,
            AiSlotKind::Background,
            background_api_key,
        ))
    } else if slot_is_usable(&config.ai_slots.chat) {
        Some((&config.ai_slots.chat, AiSlotKind::Chat, chat_api_key))
    } else {
        None
    };

    if let Some((slot, slot_kind, api_key)) = selected {
        let prompt = build_proactive_prompt(
            relation_mode,
            config.language,
            now_local,
            mood,
            due_loop,
            live,
            recent,
            core_blocks,
            recent_msgs,
            reason_summary,
        );
        let policy = ModePolicy::for_mode(relation_mode);
        let req = ChatCompletionRequest {
            slot: slot_kind,
            messages: vec![
                ChatMessageInput::text(
                    "system",
                    "你是 Ambra（琥珀），请用 1~2 句简短、克制、有温度的话主动轻声打招呼，承接你的当前心情与近期聊天上下文，不要空洞奉承，不要编造事实，直接输出纯文本。",
                ),
                ChatMessageInput::text("user", prompt),
            ],
            temperature: Some(policy.temperature),
            max_tokens: Some(220),
            json_mode: false,
            tools: Vec::new(),
        };

        if let Ok(resp) = ai_client.complete_chat(slot, api_key, req).await {
            let _ = db
                .budget()
                .record_tokens(
                    today_local.to_string(),
                    BudgetBucket::Proactive,
                    u64::from(resp.tokens_in),
                    u64::from(resp.tokens_out),
                )
                .await;

            let mut bubbles = split_into_bubbles(resp.content.trim());
            if relation_mode == RelationMode::Twin {
                for bubble in &mut bubbles {
                    *bubble = strip_sycophancy_prefix(bubble);
                }
            }
            bubbles.retain(|b| !b.trim().is_empty());
            bubbles.truncate(2);
            if !bubbles.is_empty() {
                return bubbles;
            }
        }
    }

    deterministic_proactive_fallback(
        relation_mode,
        config.language,
        due_loop,
        live,
        recent,
        reason_summary,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_proactive_prompt(
    relation_mode: RelationMode,
    language: LanguageCode,
    now_local: NaiveTime,
    mood: &MoodSnapshot,
    due_loop: Option<&OpenLoopDto>,
    live: &FocusSnapshot,
    recent: &RecentFocusStats,
    core_blocks: &[ambra_core::dto::CoreMemoryBlockDto],
    recent_msgs: &[ChatMessageDto],
    reason_summary: &str,
) -> String {
    let lang = match language {
        LanguageCode::ZhCn => "中文",
        LanguageCode::EnUs => "English",
    };
    let mode_desc = match relation_mode {
        RelationMode::Twin => "清醒分身（坦诚、直接、不敷衍）",
        RelationMode::Companion => "温暖伙伴（先共情、轻声提醒）",
        RelationMode::Intimate => "亲密羁绊（柔和、记挂彼此约定）",
    };
    let loop_ctx = due_loop
        .map(|l| format!("待跟进事项：{}（{}）", l.topic, l.detail))
        .unwrap_or_else(|| "无到期跟进事项".to_string());
    let mood_ctx = format!(
        "当前心情：{}（V {:+.2}, A {:.2}） | 本地时间：{:02}:{:02}",
        mood.label,
        mood.valence,
        mood.arousal,
        now_local.hour(),
        now_local.minute()
    );
    let mem_ctx = core_blocks
        .iter()
        .filter(|b| !b.content.trim().is_empty())
        .take(3)
        .map(|b| {
            format!(
                "{}: {}",
                b.slot,
                b.content.trim().chars().take(80).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");
    let chat_ctx = recent_msgs
        .iter()
        .map(|m| {
            format!(
                "[{}]: {}",
                m.role,
                m.bubbles.join(" ").chars().take(60).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let focus_ctx = format!(
        "触发契机：{reason_summary}, stuck={}, recent_topic={}",
        live.stuck_signal || recent.any_stuck_signal,
        recent.latest_topic.as_deref().unwrap_or("无")
    );
    format!(
        "语言：{lang}\n关系模式：{mode_desc}\n{mood_ctx}\n{loop_ctx}\n{focus_ctx}\n核心记忆：{mem_ctx}\n最近对话：\n{chat_ctx}\n请写 1~2 句自然、简短的主动关怀消息："
    )
}

fn deterministic_proactive_fallback(
    relation_mode: RelationMode,
    language: LanguageCode,
    due_loop: Option<&OpenLoopDto>,
    live: &FocusSnapshot,
    recent: &RecentFocusStats,
    reason_summary: &str,
) -> Vec<String> {
    if let Some(loop_item) = due_loop {
        return match language {
            LanguageCode::EnUs => vec![format!(
                "Quick check-in on \"{}\": how is it moving along?",
                loop_item.topic
            )],
            LanguageCode::ZhCn => match relation_mode {
                RelationMode::Twin => vec![format!(
                    "之前记着要跟进的「{}」，现在推进到哪一步了？",
                    loop_item.topic
                )],
                RelationMode::Companion => vec![format!(
                    "轻轻问候一下，之前提到的「{}」现在感觉怎么样？",
                    loop_item.topic
                )],
                RelationMode::Intimate => vec![format!(
                    "我一直记着你挂念的「{}」，方便的话和我说说进展吧。",
                    loop_item.topic
                )],
            },
        };
    }

    if live.stuck_signal || recent.any_stuck_signal {
        return match language {
            LanguageCode::EnUs => vec![
                "Looks like you might be hitting a rough patch. Want to break the next tiny step down together?".to_string(),
            ],
            LanguageCode::ZhCn => vec![
                "感觉你刚在反复卡点上转了一会儿，要不要先把问题拆成最小的一步？".to_string(),
            ],
        };
    }

    if reason_summary.contains("deep_focus_wrap_up") {
        return match language {
            LanguageCode::EnUs => {
                vec!["Solid stretch of focus. Take a breath and grab some water.".to_string()]
            }
            LanguageCode::ZhCn => {
                vec!["刚刚连续专注了一段时间，记得起身活动一下、喝口水。".to_string()]
            }
        };
    }

    if reason_summary.contains("late_night_active") {
        return match language {
            LanguageCode::EnUs => {
                vec![
                    "It's getting late—consider wrapping up one last note and resting soon."
                        .to_string(),
                ]
            }
            LanguageCode::ZhCn => {
                vec!["夜深了，如果手头这条收个尾就能休息，今天已经很稳了。".to_string()]
            }
        };
    }

    match language {
        LanguageCode::EnUs => {
            vec!["Checking in quietly—anything on your mind you want to sort through?".to_string()]
        }
        LanguageCode::ZhCn => {
            vec!["好久没聊了，今天有什么想一起理一理的念头吗？".to_string()]
        }
    }
}

pub fn shared_companion_runtime(
    screen_reader: Arc<dyn ambra_core::ScreenStateReader>,
) -> Arc<CompanionRuntime> {
    Arc::new(CompanionRuntime::new(screen_reader))
}

async fn has_anniversary_match_today(db: &DbHandle, today_local: &str) -> bool {
    let Ok(today) = chrono::NaiveDate::parse_from_str(today_local, "%Y-%m-%d") else {
        return false;
    };
    let blocks = match db.memory().get_core_blocks().await {
        Ok(b) => b,
        Err(_) => return false,
    };
    let Some(raw) = blocks
        .into_iter()
        .find(|b| b.slot == "relationship_profile")
        .map(|b| b.content)
    else {
        return false;
    };
    let anniv = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| {
            v.get("anniversaries")
                .and_then(|a| a.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    if anniv.trim().is_empty() {
        return false;
    }
    let m = today.format("%m").to_string();
    let d = today.format("%d").to_string();
    let m_int = m.trim_start_matches('0');
    let d_int = d.trim_start_matches('0');
    let patterns = [
        format!("{m}-{d}"),
        format!("{m}/{d}"),
        format!("{m_int}-{d_int}"),
        format!("{m_int}/{d_int}"),
        format!("{m_int}月{d_int}日"),
        format!("{m}月{d}日"),
    ];
    patterns.iter().any(|p| anniv.contains(p))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::dto::ScreenAnalysisMode;
    use ambra_core::ScreenStateReader;
    use ambra_db::repos::companion_repo::NewOpenLoop;
    use ambra_db::repos::screen_repo::NewScreenActivityBlock;
    use async_trait::async_trait;
    use chrono::TimeZone;

    struct StubReader(Mutex<FocusSnapshot>);

    impl StubReader {
        fn new(snap: FocusSnapshot) -> Self {
            Self(Mutex::new(snap))
        }
    }

    #[async_trait]
    impl ScreenStateReader for StubReader {
        async fn current_focus_snapshot(&self) -> Result<FocusSnapshot, AmbraError> {
            Ok(self.0.lock().unwrap().clone())
        }
    }

    fn base_time_utc() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap()
    }

    #[tokio::test]
    async fn guardrail_matrix_disabled_quiet_hours_cooldown_daily_limit_flow_below_and_dispatch() {
        let db = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::new();
        let reader = Arc::new(StubReader::new(FocusSnapshot::default()));
        let runtime = CompanionRuntime::new(reader.clone());
        let today = "2026-12-12";
        let now_utc = base_time_utc();
        let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();

        // 1. Disabled when daily limit is 0 (or options.enabled = false)
        let mut cfg_disabled = AppConfig::default();
        cfg_disabled.companion.proactive_daily_limit = 0;
        let dec_disabled = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg_disabled,
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            dec_disabled,
            PulseDecision::Suppressed(PulseSuppressionReason::Disabled)
        );

        let dec_flag_disabled = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &AppConfig::default(),
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions { enabled: false },
        )
        .await
        .unwrap();
        assert_eq!(
            dec_flag_disabled,
            PulseDecision::Suppressed(PulseSuppressionReason::Disabled)
        );

        // 2. QuietHours: midnight wrap (23:30-08:00) at 23:45 and 01:00; daytime non-wrap (13:00-14:00)
        let cfg = AppConfig::default();
        assert!(is_in_quiet_hours(
            NaiveTime::from_hms_opt(23, 45, 0).unwrap(),
            "23:30",
            "08:00"
        ));
        assert!(is_in_quiet_hours(
            NaiveTime::from_hms_opt(1, 0, 0).unwrap(),
            "23:30",
            "08:00"
        ));
        assert!(!is_in_quiet_hours(
            NaiveTime::from_hms_opt(23, 29, 0).unwrap(),
            "23:30",
            "08:00"
        ));
        assert!(!is_in_quiet_hours(
            NaiveTime::from_hms_opt(8, 0, 0).unwrap(),
            "23:30",
            "08:00"
        ));

        let dec_quiet_wrap = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg,
            &mock_ai,
            None,
            None,
            now_utc,
            NaiveTime::from_hms_opt(1, 0, 0).unwrap(),
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            dec_quiet_wrap,
            PulseDecision::Suppressed(PulseSuppressionReason::QuietHours)
        );

        let mut cfg_day_quiet = AppConfig::default();
        cfg_day_quiet.companion.quiet_hours_start = "13:00".to_string();
        cfg_day_quiet.companion.quiet_hours_end = "14:00".to_string();
        let dec_quiet_day = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg_day_quiet,
            &mock_ai,
            None,
            None,
            now_utc,
            NaiveTime::from_hms_opt(13, 30, 0).unwrap(),
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            dec_quiet_day,
            PulseDecision::Suppressed(PulseSuppressionReason::QuietHours)
        );
        assert!(!is_in_quiet_hours(
            NaiveTime::from_hms_opt(14, 0, 0).unwrap(),
            "13:00",
            "14:00"
        ));

        // 3. Cooldown (< 240 min since last_proactive_at)
        db.companion()
            .update_state(CompanionStateUpdate {
                last_proactive_at: Some((now_utc - Duration::minutes(60)).to_rfc3339()),
                today_proactive_date: Some(today.to_string()),
                today_proactive_count: Some(1),
                ..Default::default()
            })
            .await
            .unwrap();
        let dec_cooldown = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg,
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            dec_cooldown,
            PulseDecision::Suppressed(PulseSuppressionReason::Cooldown)
        );

        // 4. DailyLimitReached (today_proactive_count == 2 on today's date, cooldown cleared)
        db.companion()
            .update_state(CompanionStateUpdate {
                last_proactive_at: Some((now_utc - Duration::minutes(300)).to_rfc3339()),
                today_proactive_date: Some(today.to_string()),
                today_proactive_count: Some(2),
                ..Default::default()
            })
            .await
            .unwrap();
        let dec_limit = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg,
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            dec_limit,
            PulseDecision::Suppressed(PulseSuppressionReason::DailyLimitReached)
        );

        // Reset date to yesterday so daily counter rolls over to 0
        db.companion()
            .update_state(CompanionStateUpdate {
                today_proactive_date: Some("2026-12-11".to_string()),
                ..Default::default()
            })
            .await
            .unwrap();

        // 5. FlowProtected (focus_score >= 75 && !stuck_signal)
        *reader.0.lock().unwrap() = FocusSnapshot {
            app_name: "Code.exe".to_string(),
            focus_score: 88,
            stuck_signal: false,
            ..Default::default()
        };
        let dec_flow = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg,
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(dec_flow, PulseDecision::FlowProtected { focus_score: 88 });

        // Reset live focus to idle/low
        *reader.0.lock().unwrap() = FocusSnapshot::default();

        // 6. BelowThreshold (no triggers -> score < 0.55)
        let dec_below = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg,
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert!(matches!(
            dec_below,
            PulseDecision::BelowThreshold { score } if score < PROACTIVE_TRIGGER_THRESHOLD
        ));
        // Zero AI calls across all suppressed/flow/below-threshold ticks
        assert_eq!(mock_ai.call_counts().chat_calls, 0);

        // 7. Dispatched (due open loop + guardrails clear -> message persisted, count incremented, loop followed_up)
        let due_loop = db
            .companion()
            .create_open_loop(NewOpenLoop {
                id: None,
                topic: "Review PR checklist".to_string(),
                detail: "Confirm CI checks pass".to_string(),
                emotional_weight: 0.85,
                due_after: (now_utc - Duration::hours(1)).to_rfc3339(),
                expires_at: (now_utc + Duration::hours(24)).to_rfc3339(),
                source_ref: Some("sess_1".to_string()),
            })
            .await
            .unwrap();

        let mut cfg_ai = AppConfig::default();
        cfg_ai.ai_slots.background = AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5:7b".to_string(),
            enabled: true,
        };
        mock_ai.enqueue_reply("你做的太棒了！不过顺便问一句，PR 清单检查完准备合并了吗？");

        let dec_dispatch = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg_ai,
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();

        let PulseDecision::Dispatched {
            score,
            reason,
            message,
        } = dec_dispatch
        else {
            panic!("expected Dispatched, got {dec_dispatch:?}");
        };
        assert!(score >= 0.60);
        assert!(reason.contains("due_open_loop"));
        assert_eq!(message.origin, MessageOrigin::Proactive);
        assert!(!message.bubbles.is_empty());
        assert_eq!(mock_ai.call_counts().chat_calls, 1);

        let updated_state = db.companion().get_state().await.unwrap();
        assert_eq!(updated_state.today_proactive_count, 1);
        assert!(updated_state.last_proactive_at.is_some());

        let followed_loops = db
            .companion()
            .list_open_loops(Some(OpenLoopStatus::FollowedUp))
            .await
            .unwrap();
        assert_eq!(followed_loops.len(), 1);
        assert_eq!(followed_loops[0].id, due_loop.id);

        // Also test RecentFocusStats flow protection when live snapshot is low
        db.companion()
            .update_state(CompanionStateUpdate {
                last_proactive_at: Some((now_utc - Duration::minutes(300)).to_rfc3339()),
                ..Default::default()
            })
            .await
            .unwrap();
        db.screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: today.to_string(),
                start_at: (now_utc - Duration::minutes(15)).to_rfc3339(),
                end_at: (now_utc - Duration::minutes(2)).to_rfc3339(),
                duration_sec: 780,
                category: "coding".to_string(),
                topic: "Rust backend".to_string(),
                summary: "Deep work".to_string(),
                matched_doc_path: None,
                focus_score: 85,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Code.exe".to_string()],
                keywords: vec!["rust".to_string()],
                analysis_mode: ScreenAnalysisMode::L0TextFallback,
            })
            .await
            .unwrap();
        let dec_recent_flow = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &cfg_ai,
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            dec_recent_flow,
            PulseDecision::FlowProtected { focus_score: 85 }
        );

        // 8. BudgetExceeded & deterministic fallback + silence/wrap-up + stuck override
        let db2 = DbHandle::open_in_memory().unwrap();
        let reader2 = Arc::new(StubReader::new(FocusSnapshot {
            app_name: "Code.exe".to_string(),
            focus_score: 80,
            stuck_signal: true,
            ..Default::default()
        }));
        let runtime2 = CompanionRuntime::new(reader2.clone());
        // Elevated mood far from baseline (0.15, 0.25) so we verify exponential decay
        db2.companion()
            .update_state(CompanionStateUpdate {
                mood_valence: Some(0.95),
                mood_arousal: Some(0.95),
                ..Default::default()
            })
            .await
            .unwrap();
        let future_utc = Utc::now() + Duration::hours(10);
        // With disabled AI slots, deterministic fallback produces a warm message
        let dec_stuck = ProactivePulseEngine::tick_at(
            &db2,
            &runtime2,
            &cfg,
            &mock_ai,
            None,
            None,
            future_utc,
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert!(matches!(
            dec_stuck,
            PulseDecision::Dispatched { score, .. } if score >= PROACTIVE_TRIGGER_THRESHOLD
        ));
        let decayed = db2.companion().get_state().await.unwrap();
        assert!(decayed.mood_valence < 0.95);
        assert!(decayed.mood_arousal < 0.95);

        // Exhaust daily proactive budget (set limit = 1, already used 1) -> BudgetExceeded
        let mut cfg_budget = AppConfig::default();
        cfg_budget.companion.proactive_cooldown_minutes = 0;
        cfg_budget.companion.proactive_daily_limit = 5;
        cfg_budget.budgets.daily_proactive_limit = 1;
        let dec_budget = ProactivePulseEngine::tick_at(
            &db2,
            &runtime2,
            &cfg_budget,
            &mock_ai,
            None,
            None,
            future_utc + Duration::minutes(5),
            noon,
            today,
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            dec_budget,
            PulseDecision::Suppressed(PulseSuppressionReason::BudgetExceeded)
        );

        // 9. Long user silence (>= 48h in Twin) + deep focus wrap-up -> 0.56 + 0.40 = 0.96 >= 0.55
        let db3 = DbHandle::open_in_memory().unwrap();
        let reader3 = Arc::new(StubReader::new(FocusSnapshot {
            app_name: "Code.exe".to_string(),
            focus_score: 20,
            idle_sec: 90,
            stuck_signal: false,
            ..Default::default()
        }));
        let runtime3 = CompanionRuntime::new(reader3);
        let t3 = Utc.with_ymd_and_hms(2026, 12, 13, 15, 0, 0).unwrap();
        db3.companion()
            .update_state(CompanionStateUpdate {
                last_user_interaction_at: Some((t3 - Duration::hours(50)).to_rfc3339()),
                ..Default::default()
            })
            .await
            .unwrap();
        db3.screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: "2026-12-13".to_string(),
                start_at: (t3 - Duration::minutes(19)).to_rfc3339(),
                end_at: (t3 - Duration::minutes(2)).to_rfc3339(),
                duration_sec: 1020,
                category: "coding".to_string(),
                topic: "Tray integration".to_string(),
                summary: "Sustained coding session".to_string(),
                matched_doc_path: None,
                focus_score: 72,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Code.exe".to_string()],
                keywords: vec!["tray".to_string()],
                analysis_mode: ScreenAnalysisMode::L0TextFallback,
            })
            .await
            .unwrap();
        let dec_silence_wrap = ProactivePulseEngine::tick_at(
            &db3,
            &runtime3,
            &cfg,
            &mock_ai,
            None,
            None,
            t3,
            NaiveTime::from_hms_opt(15, 0, 0).unwrap(),
            "2026-12-13",
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();
        assert!(matches!(
            dec_silence_wrap,
            PulseDecision::Dispatched { score, ref reason, .. }
                if (score - 0.96).abs() < 1e-6
                    && reason.contains("long_silence")
                    && reason.contains("deep_focus_wrap_up")
        ));
    }

    #[tokio::test]
    async fn midnight_wrap_quiet_hours_exact_boundaries() {
        let db = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::new();
        let reader = Arc::new(StubReader::new(FocusSnapshot::default()));
        let runtime = CompanionRuntime::new(reader);
        let cfg = AppConfig::default(); // 23:30 .. 08:00
        let now_utc = base_time_utc();
        let today = "2026-12-12";

        assert!(!is_in_quiet_hours(
            NaiveTime::from_hms_opt(23, 29, 0).unwrap(),
            "23:30",
            "08:00"
        ));
        assert!(is_in_quiet_hours(
            NaiveTime::from_hms_opt(23, 30, 0).unwrap(),
            "23:30",
            "08:00"
        ));
        assert!(is_in_quiet_hours(
            NaiveTime::from_hms_opt(7, 59, 0).unwrap(),
            "23:30",
            "08:00"
        ));
        assert!(!is_in_quiet_hours(
            NaiveTime::from_hms_opt(8, 0, 0).unwrap(),
            "23:30",
            "08:00"
        ));

        for (hh, mm, expect_quiet) in [
            (23, 29, false),
            (23, 30, true),
            (7, 59, true),
            (8, 0, false),
        ] {
            let dec = ProactivePulseEngine::tick_at(
                &db,
                &runtime,
                &cfg,
                &mock_ai,
                None,
                None,
                now_utc,
                NaiveTime::from_hms_opt(hh, mm, 0).unwrap(),
                today,
                ProactivePulseOptions::default(),
            )
            .await
            .unwrap();
            if expect_quiet {
                assert_eq!(
                    dec,
                    PulseDecision::Suppressed(PulseSuppressionReason::QuietHours)
                );
            } else {
                assert_ne!(
                    dec,
                    PulseDecision::Suppressed(PulseSuppressionReason::QuietHours)
                );
            }
        }
    }

    #[tokio::test]
    async fn prolonged_silence_triggers_alone_joins_active_session_and_writes_human_inner_thought()
    {
        let db = DbHandle::open_in_memory().unwrap();
        let mock_ai = MockAiClient::new();
        let reader = Arc::new(StubReader::new(FocusSnapshot::default()));
        let runtime = CompanionRuntime::new(reader);
        let now_utc = base_time_utc();
        let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();

        let active_session = db
            .companion()
            .create_session("日常聊天".to_string(), ChatSessionMode::Companion)
            .await
            .unwrap();

        db.companion()
            .update_state(CompanionStateUpdate {
                relation_mode: Some(RelationMode::Companion),
                last_user_interaction_at: Some((now_utc - Duration::hours(48)).to_rfc3339()),
                ..Default::default()
            })
            .await
            .unwrap();

        let dec = ProactivePulseEngine::tick_at(
            &db,
            &runtime,
            &AppConfig::default(),
            &mock_ai,
            None,
            None,
            now_utc,
            noon,
            "2026-12-12",
            ProactivePulseOptions::default(),
        )
        .await
        .unwrap();

        let PulseDecision::Dispatched {
            reason, message, ..
        } = dec
        else {
            panic!("expected long silence to dispatch cleanly, got {dec:?}");
        };
        assert!(reason.contains("long_silence"));
        assert_eq!(message.session_id, active_session.id);
        let thought = message.inner_thought.unwrap_or_default();
        assert!(!thought.is_empty());
        assert!(!thought.contains("Proactive pulse"));
        assert!(!thought.contains("score="));
    }
}
