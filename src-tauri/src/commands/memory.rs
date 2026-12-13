use std::collections::HashSet;

use ambra_core::dto::{
    CandidateEdits, CandidateStatus, ExportOverviewReceipt, MemoryCandidateDto,
    MemoryCandidatesUpdatedPayload, MemoryHorizon, MemoryRole, MemoryStatus, MentalModelDto,
    OpenLoopStatus, PersonaDimension, PersonaMemoryDto, VaultIndexUpdatedPayload,
};
use ambra_core::AmbraError;
use ambra_db::repos::companion_repo::NewOpenLoop;
use ambra_db::repos::memory_repo::NewPersonaMemory;
use ambra_memory::{build_mental_model_dto, export_self_overview_md, ConsolidationPipeline};
use ambra_vault::parse_document;
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, State};

use crate::state::{parsed_to_upsert_input, AppState};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LifeInterviewPayload {
    pub nickname: String,
    pub life_stage: String,
    pub self_intro: String,
    pub important_people: Vec<String>,
    pub important_people_note: String,
    pub goals: Vec<String>,
    pub goal_detail: String,
    pub stressors: Vec<String>,
    pub stressor_detail: String,
    pub core_values: Vec<String>,
    pub personal_principle: String,
    pub interests: Vec<String>,
    pub dream_idea: String,
    pub support_style: String,
    pub peak_energy: String,
    pub boundaries: Vec<String>,
    pub boundary_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifeInterviewReceipt {
    pub saved_memories: usize,
    pub updated_core_blocks: usize,
    pub open_loop_created: bool,
    pub saved_ids: Vec<String>,
}

#[tauri::command]
pub async fn memory_list(
    state: State<'_, AppState>,
    dimension: Option<PersonaDimension>,
    status: Option<MemoryStatus>,
    role: Option<MemoryRole>,
    query: Option<String>,
) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
    state.memory_list(dimension, status, role, query).await
}

#[tauri::command]
pub async fn memory_list_candidates(
    state: State<'_, AppState>,
    status: Option<String>,
) -> Result<Vec<MemoryCandidateDto>, AmbraError> {
    state.memory_list_candidates(status).await
}

#[tauri::command]
pub async fn memory_promote_candidate(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
    edits: Option<CandidateEdits>,
) -> Result<PersonaMemoryDto, AmbraError> {
    state.memory_promote_candidate(id, edits, Some(&app)).await
}

#[tauri::command]
pub async fn memory_reject_candidate(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> Result<(), AmbraError> {
    state.memory_reject_candidate(id, Some(&app)).await
}

#[tauri::command]
pub async fn memory_forget(state: State<'_, AppState>, id: String) -> Result<(), AmbraError> {
    state.memory_forget(id).await
}

#[tauri::command]
pub async fn memory_get_evolution_chain(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
    state.memory_get_evolution_chain(id).await
}

#[tauri::command]
pub async fn memory_get_mental_model(
    state: State<'_, AppState>,
) -> Result<MentalModelDto, AmbraError> {
    state.memory_get_mental_model().await
}

#[tauri::command]
pub async fn memory_export_overview_md(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ExportOverviewReceipt, AmbraError> {
    state.memory_export_overview_md(Some(&app)).await
}

#[tauri::command]
pub async fn onboarding_save_life_interview(
    state: State<'_, AppState>,
    payload: LifeInterviewPayload,
) -> Result<LifeInterviewReceipt, AmbraError> {
    state.save_life_interview(payload).await
}

fn parse_candidate_status_filter(
    status: Option<&str>,
) -> Result<Option<CandidateStatus>, AmbraError> {
    match status.map(str::trim) {
        None | Some("") | Some("pending") => Ok(Some(CandidateStatus::Pending)),
        Some("all") => Ok(None),
        Some("promoted") => Ok(Some(CandidateStatus::Promoted)),
        Some("rejected") => Ok(Some(CandidateStatus::Rejected)),
        Some(other) => Err(AmbraError::Validation(format!(
            "Invalid candidate status filter '{other}'; expected one of: pending, promoted, rejected, all"
        ))),
    }
}

impl AppState {
    pub async fn memory_list(
        &self,
        dimension: Option<PersonaDimension>,
        status: Option<MemoryStatus>,
        role: Option<MemoryRole>,
        query: Option<String>,
    ) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        runtime
            .db
            .memory()
            .list_memories(dimension, status, role, query)
            .await
    }

    pub async fn memory_list_candidates(
        &self,
        status: Option<String>,
    ) -> Result<Vec<MemoryCandidateDto>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let parsed = parse_candidate_status_filter(status.as_deref())?;
        runtime.db.memory().list_candidates(parsed).await
    }

    pub async fn memory_promote_candidate(
        &self,
        id: String,
        edits: Option<CandidateEdits>,
        app_handle: Option<&AppHandle>,
    ) -> Result<PersonaMemoryDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let pipeline = ConsolidationPipeline::new(runtime.db.clone());
        let promoted = pipeline.promote_candidate(&id, edits).await?;

        self.emit_candidates_updated(&runtime.db, app_handle).await;
        self.spawn_background_embedding(&runtime.db);
        Ok(promoted)
    }

    pub async fn memory_reject_candidate(
        &self,
        id: String,
        app_handle: Option<&AppHandle>,
    ) -> Result<(), AmbraError> {
        let runtime = self.require_active_vault().await?;
        let pipeline = ConsolidationPipeline::new(runtime.db.clone());
        pipeline.reject_candidate(&id).await?;

        self.emit_candidates_updated(&runtime.db, app_handle).await;
        Ok(())
    }

    pub async fn memory_forget(&self, id: String) -> Result<(), AmbraError> {
        let runtime = self.require_active_vault().await?;
        let pipeline = ConsolidationPipeline::new(runtime.db.clone());
        pipeline.forget_memory(&id).await
    }

    pub async fn memory_get_evolution_chain(
        &self,
        id: String,
    ) -> Result<Vec<PersonaMemoryDto>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        runtime.db.memory().get_evolution_chain(id).await
    }

    pub async fn memory_get_mental_model(&self) -> Result<MentalModelDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        build_mental_model_dto(&runtime.db.memory()).await
    }

    pub async fn memory_export_overview_md(
        &self,
        app_handle: Option<&AppHandle>,
    ) -> Result<ExportOverviewReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let config = self.get_config().await;
        let receipt = export_self_overview_md(
            &runtime.vault,
            &runtime.db.memory(),
            &config.memory.self_overview_path,
        )
        .await?;

        // Keep Vault index synchronized (parsed as ai_excluded = true due to ai_processing: false).
        if let Ok((content, mtime_ms)) = runtime.vault.read_raw(&receipt.exported_path) {
            if let Ok(all_paths) = runtime.vault.list_markdown_paths() {
                let parsed = parse_document(&receipt.exported_path, &content, mtime_ms, &all_paths);
                let _ = runtime
                    .db
                    .vault()
                    .upsert_document(parsed_to_upsert_input(parsed))
                    .await;
            }
        }

        if let Some(handle) = app_handle {
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths: vec![receipt.exported_path.clone()],
                    removed_paths: Vec::new(),
                },
            );
        }

        Ok(receipt)
    }

    pub(crate) async fn emit_candidates_updated(
        &self,
        db: &ambra_db::DbHandle,
        app_handle: Option<&AppHandle>,
    ) {
        if let Some(handle) = app_handle {
            let pending_count = db
                .memory()
                .list_candidates(Some(CandidateStatus::Pending))
                .await
                .map(|v| v.len())
                .unwrap_or(0);
            let _ = handle.emit(
                "memory:candidates-updated",
                MemoryCandidatesUpdatedPayload { pending_count },
            );
        }
    }

    pub async fn save_life_interview(
        &self,
        payload: LifeInterviewPayload,
    ) -> Result<LifeInterviewReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let mem = runtime.db.memory();

        let nickname = clean_short(&payload.nickname, 40);
        let life_stage = clean_short(&payload.life_stage, 120);
        let self_intro = clean_long(&payload.self_intro, 600);
        let important_people = clean_list(&payload.important_people, 12, 48);
        let important_people_note = clean_long(&payload.important_people_note, 500);
        let goals = clean_list(&payload.goals, 12, 64);
        let goal_detail = clean_long(&payload.goal_detail, 600);
        let stressors = clean_list(&payload.stressors, 12, 64);
        let stressor_detail = clean_long(&payload.stressor_detail, 600);
        let core_values = clean_list(&payload.core_values, 12, 48);
        let personal_principle = clean_long(&payload.personal_principle, 600);
        let interests = clean_list(&payload.interests, 12, 48);
        let dream_idea = clean_long(&payload.dream_idea, 600);
        let support_style = clean_short(&payload.support_style, 160);
        let peak_energy = clean_short(&payload.peak_energy, 120);
        let boundaries = clean_list(&payload.boundaries, 12, 80);
        let boundary_note = clean_long(&payload.boundary_note, 500);

        let mut specs: Vec<InterviewMemorySpec> = Vec::new();

        // 1. 01-profile-relations: Basic identity & life stage
        {
            let mut parts = Vec::new();
            if !nickname.is_empty() {
                parts.push(format!("希望被称呼为：{nickname}"));
            }
            if !life_stage.is_empty() {
                parts.push(format!("当前人生阶段：{life_stage}"));
            }
            if !self_intro.is_empty() {
                parts.push(format!("自我介绍：{self_intro}"));
            }
            if !parts.is_empty() {
                specs.push(InterviewMemorySpec {
                    slot_key: "profile-identity",
                    dimension: PersonaDimension::ProfileRelations,
                    memory_role: MemoryRole::SelfRole,
                    horizon: MemoryHorizon::LongTerm,
                    title: "个人身份与当下人生阶段".to_string(),
                    content: parts.join("；"),
                    weight: 0.95,
                    salience: 0.9,
                    tags: vec!["life-interview".to_string(), "profile".to_string()],
                });
            }
        }

        // 2. 01-profile-relations: Important people & social circle
        if !important_people.is_empty() || !important_people_note.is_empty() {
            let mut parts = Vec::new();
            if !important_people.is_empty() {
                parts.push(format!(
                    "生活中最重要的人际圈：{}",
                    important_people.join("、")
                ));
            }
            if !important_people_note.is_empty() {
                parts.push(format!("补充说明：{important_people_note}"));
            }
            specs.push(InterviewMemorySpec {
                slot_key: "important-people",
                dimension: PersonaDimension::ProfileRelations,
                memory_role: MemoryRole::SelfRole,
                horizon: MemoryHorizon::LongTerm,
                title: "重要人际关系与牵挂".to_string(),
                content: parts.join("；"),
                weight: 0.9,
                salience: 0.85,
                tags: vec!["life-interview".to_string(), "relations".to_string()],
            });
        }

        // 3. 02-life-episodes: Current goals & active main quest
        if !goals.is_empty() || !goal_detail.is_empty() {
            let mut parts = Vec::new();
            if !goals.is_empty() {
                parts.push(format!("近期最想推进的主线：{}", goals.join("、")));
            }
            if !goal_detail.is_empty() {
                parts.push(format!("具体目标与期待：{goal_detail}"));
            }
            specs.push(InterviewMemorySpec {
                slot_key: "active-goals",
                dimension: PersonaDimension::LifeEpisodes,
                memory_role: MemoryRole::SelfRole,
                horizon: MemoryHorizon::Phase,
                title: "近期主线目标与正在发生的事".to_string(),
                content: parts.join("；"),
                weight: 0.92,
                salience: 0.92,
                tags: vec!["life-interview".to_string(), "goals".to_string()],
            });
        }

        // 4. 02-life-episodes: Stressors & bottlenecks
        if !stressors.is_empty() || !stressor_detail.is_empty() {
            let mut parts = Vec::new();
            if !stressors.is_empty() {
                parts.push(format!("近期主要压力与卡点：{}", stressors.join("、")));
            }
            if !stressor_detail.is_empty() {
                parts.push(format!("具体困扰：{stressor_detail}"));
            }
            specs.push(InterviewMemorySpec {
                slot_key: "current-stressors",
                dimension: PersonaDimension::LifeEpisodes,
                memory_role: MemoryRole::SelfRole,
                horizon: MemoryHorizon::Phase,
                title: "当下的压力源与现实困扰".to_string(),
                content: parts.join("；"),
                weight: 0.88,
                salience: 0.9,
                tags: vec!["life-interview".to_string(), "stress".to_string()],
            });
        }

        // 5. 03-principles-lessons: Core values & personal principles
        if !core_values.is_empty() || !personal_principle.is_empty() {
            let mut parts = Vec::new();
            if !core_values.is_empty() {
                parts.push(format!("最看重的价值观：{}", core_values.join("、")));
            }
            if !personal_principle.is_empty() {
                parts.push(format!("信奉的人生原则：{personal_principle}"));
            }
            specs.push(InterviewMemorySpec {
                slot_key: "core-values",
                dimension: PersonaDimension::PrinciplesLessons,
                memory_role: MemoryRole::SelfRole,
                horizon: MemoryHorizon::LongTerm,
                title: "核心价值观与做人做事原则".to_string(),
                content: parts.join("；"),
                weight: 0.95,
                salience: 0.88,
                tags: vec!["life-interview".to_string(), "values".to_string()],
            });
        }

        // 6. 04-ideas-questions: Passions, hobbies & wild ideas
        if !interests.is_empty() || !dream_idea.is_empty() {
            let mut parts = Vec::new();
            if !interests.is_empty() {
                parts.push(format!("真正热爱的领域与兴趣：{}", interests.join("、")));
            }
            if !dream_idea.is_empty() {
                parts.push(format!("一直想做或反复思考的点子：{dream_idea}"));
            }
            specs.push(InterviewMemorySpec {
                slot_key: "interests-dreams",
                dimension: PersonaDimension::IdeasQuestions,
                memory_role: MemoryRole::SelfRole,
                horizon: MemoryHorizon::LongTerm,
                title: "热爱方向与长期构想".to_string(),
                content: parts.join("；"),
                weight: 0.86,
                salience: 0.82,
                tags: vec!["life-interview".to_string(), "ideas".to_string()],
            });
        }

        // 7. 05-psychology-patterns: Support preference & energy rhythm
        if !support_style.is_empty() || !peak_energy.is_empty() {
            let mut parts = Vec::new();
            if !support_style.is_empty() {
                parts.push(format!("低谷或焦虑时希望得到的回应方式：{support_style}"));
            }
            if !peak_energy.is_empty() {
                parts.push(format!("精力节律与高效时段：{peak_energy}"));
            }
            specs.push(InterviewMemorySpec {
                slot_key: "psychology-support",
                dimension: PersonaDimension::PsychologyPatterns,
                memory_role: MemoryRole::SelfRole,
                horizon: MemoryHorizon::LongTerm,
                title: "情绪支持偏好与日常精力节律".to_string(),
                content: parts.join("；"),
                weight: 0.94,
                salience: 0.9,
                tags: vec!["life-interview".to_string(), "psychology".to_string()],
            });
        }

        // 8. 03-principles-lessons (Boundary): Personal boundaries & dislikes
        if !boundaries.is_empty() || !boundary_note.is_empty() {
            let mut parts = Vec::new();
            if !boundaries.is_empty() {
                parts.push(format!("明确的相处边界与雷区：{}", boundaries.join("、")));
            }
            if !boundary_note.is_empty() {
                parts.push(format!("补充边界：{boundary_note}"));
            }
            specs.push(InterviewMemorySpec {
                slot_key: "personal-boundaries",
                dimension: PersonaDimension::PrinciplesLessons,
                memory_role: MemoryRole::Boundary,
                horizon: MemoryHorizon::LongTerm,
                title: "对话与陪伴的个人边界".to_string(),
                content: parts.join("；"),
                weight: 0.98,
                salience: 0.95,
                tags: vec!["life-interview".to_string(), "boundary".to_string()],
            });
        }

        let mut saved_ids = Vec::new();
        for spec in &specs {
            let slot_ref = format!("onboarding:life-interview:{}", spec.slot_key);
            let existing_list = mem
                .list_memories(Some(spec.dimension), Some(MemoryStatus::Active), None, None)
                .await?;
            let existing = existing_list
                .into_iter()
                .find(|m| m.source_refs.iter().any(|r| r == &slot_ref));

            let fp = interview_fingerprint(spec.slot_key, &spec.content);
            let input = NewPersonaMemory {
                id: None,
                dimension: spec.dimension,
                memory_role: spec.memory_role,
                title: spec.title.clone(),
                content: spec.content.clone(),
                horizon: spec.horizon,
                confidence: 0.98,
                weight: spec.weight,
                salience: spec.salience,
                valid_at: None,
                evolution_prev_id: None,
                evolution_reason: None,
                scene_id: None,
                source_refs: vec!["onboarding:life-interview".to_string(), slot_ref],
                tags: spec.tags.clone(),
                fingerprint: fp,
            };

            let saved = match existing {
                Some(prev) if prev.content == spec.content => prev,
                Some(prev) => {
                    mem.supersede_memory(
                        prev.id,
                        input,
                        "用户重新填写人生初遇深访并更新了回答".to_string(),
                    )
                    .await?
                }
                None => mem.insert_memory(input).await?,
            };
            saved_ids.push(saved.id);
        }

        // Update Core Memory Blocks for immediate companion awareness
        let mut updated_core_blocks = 0usize;
        {
            let mut profile_lines = Vec::new();
            if !nickname.is_empty() {
                profile_lines.push(format!("称呼：{nickname}"));
            }
            if !life_stage.is_empty() {
                profile_lines.push(format!("阶段：{life_stage}"));
            }
            if !self_intro.is_empty() {
                profile_lines.push(format!("简介：{self_intro}"));
            }
            if !important_people.is_empty() {
                profile_lines.push(format!("重要关系：{}", important_people.join("、")));
            }
            if !goals.is_empty() {
                profile_lines.push(format!("近期主线：{}", goals.join("、")));
            }
            if !interests.is_empty() {
                profile_lines.push(format!("热爱：{}", interests.join("、")));
            }
            if !profile_lines.is_empty() {
                mem.upsert_core_block(
                    "user_profile".to_string(),
                    profile_lines.join("\n"),
                    Some(1500),
                )
                .await?;
                updated_core_blocks += 1;
            }
        }

        if !boundaries.is_empty() || !boundary_note.is_empty() {
            let mut lines = Vec::new();
            if !boundaries.is_empty() {
                lines.push(format!("硬边界：{}", boundaries.join("；")));
            }
            if !boundary_note.is_empty() {
                lines.push(format!("补充：{boundary_note}"));
            }
            mem.upsert_core_block(
                "active_boundaries".to_string(),
                lines.join("\n"),
                Some(1000),
            )
            .await?;
            updated_core_blocks += 1;
        }

        if !core_values.is_empty() || !support_style.is_empty() || !peak_energy.is_empty() {
            let mut lines = vec!["[初遇深访基线]".to_string()];
            if !core_values.is_empty() {
                lines.push(format!("核心价值：{}", core_values.join("、")));
            }
            if !personal_principle.is_empty() {
                lines.push(format!("原则：{personal_principle}"));
            }
            if !support_style.is_empty() {
                lines.push(format!("低谷陪伴偏好：{support_style}"));
            }
            if !peak_energy.is_empty() {
                lines.push(format!("精力节律：{peak_energy}"));
            }
            mem.upsert_core_block(
                "mental_model_digest".to_string(),
                lines.join("\n"),
                Some(1500),
            )
            .await?;
            updated_core_blocks += 1;
        }

        // Ensure persona_identity L0 block is seeded when empty.
        let has_persona_identity = mem.get_core_blocks().await.ok().is_some_and(|blocks| {
            blocks
                .iter()
                .any(|b| b.slot == "persona_identity" && !b.content.trim().is_empty())
        });
        if !has_persona_identity {
            let cfg_now = self.get_config().await;
            let identity_text = match cfg_now.companion.relation_mode {
                ambra_core::RelationMode::Twin => {
                    "当前关系模式：清醒分身（Twin）— 坦诚直率、不谄媚，结合本地知识库与五维记忆给出冷静洞察。"
                }
                ambra_core::RelationMode::Companion => {
                    "当前关系模式：温暖伙伴（Companion）— 先共情理解，再以温和自然的节奏陪伴。"
                }
                ambra_core::RelationMode::Intimate => {
                    "当前关系模式：深度亲密（Intimate）— 珍惜共同记忆与约定，在健康边界内真诚相伴。"
                }
            };
            let _ = mem
                .upsert_core_block(
                    "persona_identity".to_string(),
                    identity_text.to_string(),
                    Some(600),
                )
                .await;
        }

        // Sync nickname into RelationshipProfile if provided
        if !nickname.is_empty() {
            let mut rel = self
                .companion_get_relationship_profile()
                .await
                .unwrap_or_default();
            rel.user_nickname = nickname.clone();
            let _ = self.companion_save_relationship_profile(rel).await;
        }

        // Seed one initial OpenLoop if user shared an active goal (avoid duplicate active interview loop)
        let mut open_loop_created = false;
        let loop_topic = if !goal_detail.is_empty() {
            goal_detail.chars().take(80).collect::<String>()
        } else if !goals.is_empty() {
            goals.join(" / ")
        } else {
            String::new()
        };
        if !loop_topic.is_empty() {
            let existing_loops = runtime
                .db
                .companion()
                .list_open_loops(Some(OpenLoopStatus::Open))
                .await?;
            let has_interview_loop = existing_loops
                .iter()
                .any(|l| l.source_ref.as_deref() == Some("onboarding:life-interview"));
            if !has_interview_loop {
                let now = Utc::now();
                let detail = if !goal_detail.is_empty() {
                    goal_detail.clone()
                } else {
                    format!("初遇深访中提到近期想推进：{}", goals.join("、"))
                };
                runtime
                    .db
                    .companion()
                    .create_open_loop(NewOpenLoop {
                        id: None,
                        topic: format!("主线推进：{loop_topic}"),
                        detail,
                        emotional_weight: 0.72,
                        due_after: (now + Duration::days(3)).to_rfc3339(),
                        expires_at: (now + Duration::days(30)).to_rfc3339(),
                        source_ref: Some("onboarding:life-interview".to_string()),
                    })
                    .await?;
                open_loop_created = true;
            }
        }

        // Mark interview completed & trigger background embeddings
        self.update_config_with_patch(serde_json::json!({
            "lifeInterviewCompleted": true
        }))
        .await?;
        self.spawn_background_embedding(&runtime.db);

        Ok(LifeInterviewReceipt {
            saved_memories: saved_ids.len(),
            updated_core_blocks,
            open_loop_created,
            saved_ids,
        })
    }
}

struct InterviewMemorySpec {
    slot_key: &'static str,
    dimension: PersonaDimension,
    memory_role: MemoryRole,
    horizon: MemoryHorizon,
    title: String,
    content: String,
    weight: f64,
    salience: f64,
    tags: Vec<String>,
}

fn clean_short(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

fn clean_long(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

fn clean_list(items: &[String], max_items: usize, max_chars: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in items {
        let cleaned = clean_short(raw, max_chars);
        if !cleaned.is_empty() && seen.insert(cleaned.clone()) {
            out.push(cleaned);
            if out.len() >= max_items {
                break;
            }
        }
    }
    out
}

fn interview_fingerprint(slot_key: &str, content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"ambra-life-interview-v1:");
    hasher.update(slot_key.as_bytes());
    hasher.update(b":");
    hasher.update(content.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    format!("life_interview_{slot_key}_{hex}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_core::AppPaths;
    use tempfile::tempdir;

    #[tokio::test]
    async fn save_life_interview_persists_all_five_dimensions_and_evolves_on_rerun() {
        let tmp = tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let vault_dir = tmp.path().join("vault");
        let paths = AppPaths::resolve(tmp.path(), &data_dir, &data_dir);
        let state = AppState::load_or_init(paths).unwrap();
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        let payload = LifeInterviewPayload {
            nickname: "小强".to_string(),
            life_stage: "正在打造自己的开源项目与职业跃迁期".to_string(),
            self_intro: "喜欢把抽象想法落地成优雅软件的工程师".to_string(),
            important_people: vec!["家人".to_string(), "挚友".to_string()],
            important_people_note: "每周尽量和父母通一次视频".to_string(),
            goals: vec![
                "完成 Ambra 1.0 开源发布".to_string(),
                "保持规律运动".to_string(),
            ],
            goal_detail: "今年把琥珀打磨成真正顺手的个人知识与记忆伴侣".to_string(),
            stressors: vec!["时间碎片化".to_string(), "偶尔熬夜".to_string()],
            stressor_detail: "主业和业余创造之间容易精力拉扯".to_string(),
            core_values: vec![
                "真诚".to_string(),
                "长期主义".to_string(),
                "自由".to_string(),
            ],
            personal_principle: "先跑通真实价值，再追求完美细节".to_string(),
            interests: vec!["AI Agent".to_string(), "摄影".to_string()],
            dream_idea: "做一个能陪人走过十年的数字时间胶囊".to_string(),
            support_style: "先听我说完、共情接住情绪，再帮我拆解行动".to_string(),
            peak_energy: "晚上 21:00 - 00:30 灵感最旺".to_string(),
            boundaries: vec![
                "不要居高临下说教".to_string(),
                "不要随意泄露隐私".to_string(),
            ],
            boundary_note: "提醒我早睡可以温柔一点".to_string(),
        };

        let receipt = state.save_life_interview(payload.clone()).await.unwrap();
        assert_eq!(receipt.saved_memories, 8);
        assert_eq!(receipt.updated_core_blocks, 3);
        assert!(receipt.open_loop_created);

        let all_active = state
            .memory_list(None, Some(MemoryStatus::Active), None, None)
            .await
            .unwrap();
        assert_eq!(all_active.len(), 8);
        assert!(all_active
            .iter()
            .any(|m| m.dimension == PersonaDimension::ProfileRelations));
        assert!(all_active
            .iter()
            .any(|m| m.dimension == PersonaDimension::LifeEpisodes));
        assert!(all_active
            .iter()
            .any(|m| m.dimension == PersonaDimension::PrinciplesLessons
                && m.memory_role == MemoryRole::Boundary));
        assert!(all_active
            .iter()
            .any(|m| m.dimension == PersonaDimension::IdeasQuestions));
        assert!(all_active
            .iter()
            .any(|m| m.dimension == PersonaDimension::PsychologyPatterns));

        let rel = state.companion_get_relationship_profile().await.unwrap();
        assert_eq!(rel.user_nickname, "小强");
        assert!(state.get_config().await.life_interview_completed);

        // Re-run with an updated goal -> should supersede only the changed slot and stay 8 active memories
        let mut updated = payload;
        updated.goal_detail = "年底前发布 Ambra v0.2 并收获 1000 Star".to_string();
        let receipt2 = state.save_life_interview(updated).await.unwrap();
        assert_eq!(receipt2.saved_memories, 8);
        assert!(!receipt2.open_loop_created);

        let active_after = state
            .memory_list(None, Some(MemoryStatus::Active), None, None)
            .await
            .unwrap();
        assert_eq!(active_after.len(), 8);
        let superseded = state
            .memory_list(None, Some(MemoryStatus::Superseded), None, None)
            .await
            .unwrap();
        assert_eq!(superseded.len(), 1);
        assert!(superseded[0].title.contains("近期主线目标"));
    }
}
