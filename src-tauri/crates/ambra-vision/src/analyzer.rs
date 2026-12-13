use std::path::PathBuf;

use ambra_ai::{AiClient, AiSlotKind, BudgetGuard, ChatCompletionRequest, ChatMessageInput};
use ambra_core::config::{AiProviderKind, AiSlotConfig, ScreenSenseConfig, ScreenStorageMode};
use ambra_core::dto::{BudgetBucket, ScreenActivityBlockDto, ScreenAnalysisMode};
use ambra_core::{redact_secrets, AmbraError};
use ambra_db::repos::screen_repo::NewScreenActivityBlock;
use ambra_db::repos::vault_repo::DocumentSummary;
use ambra_db::DbHandle;
use base64::Engine;
use chrono::Utc;
use serde::Deserialize;

use crate::cache::ScreenCacheManager;
use crate::grid::{CapturedFrame, GridComposer};

pub const SEMANTIC_MERGE_WINDOW_SECS: i64 = 20 * 60;
pub const MIN_L0_FALLBACK_ACTIVE_SECS: u32 = 60;

#[derive(Debug, Clone)]
pub struct BatchAnalysisInput {
    pub date: String,
    pub start_at: String,
    pub end_at: String,
    pub active_duration_sec: u32,
    pub l0_apps: Vec<(String, u32)>,
    pub l0_titles: Vec<String>,
    pub focus_score: u8,
    pub stuck_signal: bool,
    pub frames: Vec<CapturedFrame>,
    pub staging_files: Vec<PathBuf>,
    pub prev_block_summary: Option<String>,
    pub recent_vault_docs: Vec<DocumentSummary>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VlmBlockJson {
    category: Option<String>,
    topic: Option<String>,
    summary: Option<String>,
    matched_doc_path: Option<String>,
    focus_score: Option<u8>,
    stuck_signal: Option<bool>,
    stuck_hint: Option<String>,
    keywords: Option<Vec<String>>,
}

pub struct BatchAnalyzer;

impl BatchAnalyzer {
    #[allow(clippy::too_many_arguments)]
    pub async fn analyze_and_commit(
        db: &DbHandle,
        cache: &ScreenCacheManager,
        ai_client: &dyn AiClient,
        budget_guard: &BudgetGuard,
        config: &ScreenSenseConfig,
        vision_slot: &AiSlotConfig,
        vision_api_key: Option<&str>,
        input: BatchAnalysisInput,
    ) -> Result<Option<ScreenActivityBlockDto>, AmbraError> {
        let allowed_docs: Vec<&DocumentSummary> = input
            .recent_vault_docs
            .iter()
            .filter(|d| !d.ai_excluded)
            .collect();

        // Empty batch rule (SPEC §3.4 / §4.4):
        // - N == 0 and active non-blocked L0 time < 60s -> skip DB row
        // - N == 0 and active non-blocked L0 time >= 60s -> emit l0-text-fallback
        if input.frames.is_empty() {
            if input.active_duration_sec < MIN_L0_FALLBACK_ACTIVE_SECS {
                cache.commit_batch_cleanup(
                    config.storage_mode,
                    &input.staging_files,
                    None,
                    config.retention_hours,
                    config.ring_max_mb,
                )?;
                return Ok(None);
            }

            let block = build_l0_fallback_block(&input, &allowed_docs);
            let saved = match db
                .screen()
                .merge_or_insert_block(block, SEMANTIC_MERGE_WINDOW_SECS)
                .await
            {
                Ok(saved) => saved,
                Err(err) => {
                    let _ = cache.commit_batch_cleanup(
                        ScreenStorageMode::BurnAfterAnalysis,
                        &input.staging_files,
                        None,
                        config.retention_hours,
                        config.ring_max_mb,
                    );
                    return Err(err);
                }
            };
            cache.commit_batch_cleanup(
                config.storage_mode,
                &input.staging_files,
                None,
                config.retention_hours,
                config.ring_max_mb,
            )?;
            return Ok(Some(saved));
        }

        // MetadataOnly mode never composes/persists/uploads images.
        if config.storage_mode == ScreenStorageMode::MetadataOnly {
            let block = build_l0_fallback_block(&input, &allowed_docs);
            let saved = match db
                .screen()
                .merge_or_insert_block(block, SEMANTIC_MERGE_WINDOW_SECS)
                .await
            {
                Ok(saved) => saved,
                Err(err) => {
                    let _ = cache.commit_batch_cleanup(
                        ScreenStorageMode::BurnAfterAnalysis,
                        &input.staging_files,
                        None,
                        config.retention_hours,
                        config.ring_max_mb,
                    );
                    return Err(err);
                }
            };
            cache.commit_batch_cleanup(
                config.storage_mode,
                &input.staging_files,
                None,
                config.retention_hours,
                config.ring_max_mb,
            )?;
            return Ok(Some(saved));
        }

        let composed = GridComposer::compose_grid(&input.frames)?;
        let grid_filename = format!("grid_{}.jpg", Utc::now().timestamp_millis());
        let grid_path = cache.write_staging_file(&grid_filename, &composed.jpeg_bytes)?;

        let mut new_block = None;

        if slot_is_usable(vision_slot) && budget_guard.can_execute_slot(AiSlotKind::Vision).is_ok()
        {
            let usage = db
                .budget()
                .get_usage(
                    input.date.clone(),
                    BudgetBucket::ScreenVlm,
                    config.daily_vlm_budget,
                )
                .await;

            match usage {
                Ok(status) if status.calls_used < config.daily_vlm_budget => {
                    let img_b64 =
                        base64::engine::general_purpose::STANDARD.encode(&composed.jpeg_bytes);
                    let prompt = build_vlm_prompt(&input, &allowed_docs);
                    let req = ChatCompletionRequest {
                        slot: AiSlotKind::Vision,
                        messages: vec![
                            ChatMessageInput::text(
                                "system",
                                "You are Ambra's desktop activity analyzer. Inspect the 2x2 chronological screenshot grid and L0 window telemetry, then return ONLY valid JSON with fields: category, topic, summary, matchedDocPath, focusScore (0-100), stuckSignal (bool), stuckHint (string|null), keywords (string[]).",
                            ),
                            ChatMessageInput::with_image("user", prompt, img_b64),
                        ],
                        temperature: Some(0.2),
                        max_tokens: Some(450),
                        json_mode: true,
                        tools: Vec::new(),
                    };

                    match ai_client
                        .complete_chat(vision_slot, vision_api_key, req)
                        .await
                    {
                        Ok(resp) => {
                            budget_guard.record_success(AiSlotKind::Vision);
                            // Consume daily budget only after VLM succeeds (failed/OCR-blocked calls never burn quota).
                            let _ = db
                                .budget()
                                .try_consume(
                                    input.date.clone(),
                                    BudgetBucket::ScreenVlm,
                                    config.daily_vlm_budget,
                                    u64::from(resp.tokens_in),
                                    u64::from(resp.tokens_out),
                                )
                                .await;
                            new_block =
                                Some(parse_vlm_or_fallback(&resp.content, &input, &allowed_docs));
                        }
                        Err(err) => {
                            budget_guard.record_failure(AiSlotKind::Vision, &err.to_string());
                        }
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    let _ = cache.commit_batch_cleanup(
                        ScreenStorageMode::BurnAfterAnalysis,
                        &input.staging_files,
                        Some(&grid_path),
                        config.retention_hours,
                        config.ring_max_mb,
                    );
                    return Err(err);
                }
            }
        }

        let block = new_block.unwrap_or_else(|| build_l0_fallback_block(&input, &allowed_docs));
        let saved = match db
            .screen()
            .merge_or_insert_block(block, SEMANTIC_MERGE_WINDOW_SECS)
            .await
        {
            Ok(saved) => saved,
            Err(err) => {
                let _ = cache.commit_batch_cleanup(
                    ScreenStorageMode::BurnAfterAnalysis,
                    &input.staging_files,
                    Some(&grid_path),
                    config.retention_hours,
                    config.ring_max_mb,
                );
                return Err(err);
            }
        };

        cache.commit_batch_cleanup(
            config.storage_mode,
            &input.staging_files,
            Some(&grid_path),
            config.retention_hours,
            config.ring_max_mb,
        )?;

        Ok(Some(saved))
    }
}

fn slot_is_usable(slot: &AiSlotConfig) -> bool {
    slot.enabled && slot.provider != AiProviderKind::Disabled && !slot.model.trim().is_empty()
}

fn build_vlm_prompt(input: &BatchAnalysisInput, allowed_docs: &[&DocumentSummary]) -> String {
    let apps_desc = if input.l0_apps.is_empty() {
        "none".to_string()
    } else {
        input
            .l0_apps
            .iter()
            .take(6)
            .map(|(app, sec)| format!("{app}: {sec}s"))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let titles_desc = if input.l0_titles.is_empty() {
        "none".to_string()
    } else {
        input
            .l0_titles
            .iter()
            .take(8)
            .map(|t| redact_secrets(t))
            .collect::<Vec<_>>()
            .join(" | ")
    };

    let prev_summary = input
        .prev_block_summary
        .as_deref()
        .map(redact_secrets)
        .unwrap_or_else(|| "none".to_string());

    let docs_desc = if allowed_docs.is_empty() {
        "none".to_string()
    } else {
        allowed_docs
            .iter()
            .take(8)
            .map(|d| format!("{} ({})", d.title, d.path))
            .collect::<Vec<_>>()
            .join(", ")
    };

    format!(
        "Date: {}\nWindow: {} .. {} ({}s active)\nL0 app dwell: {}\nRecent titles: {}\nPrevious batch summary: {}\nRecent Vault notes: {}\nReturn strict JSON.",
        input.date,
        input.start_at,
        input.end_at,
        input.active_duration_sec,
        apps_desc,
        titles_desc,
        prev_summary,
        docs_desc
    )
}

fn parse_vlm_or_fallback(
    raw_content: &str,
    input: &BatchAnalysisInput,
    allowed_docs: &[&DocumentSummary],
) -> NewScreenActivityBlock {
    let fallback = build_l0_fallback_block(input, allowed_docs);
    let cleaned = strip_json_fence(raw_content);
    let Ok(parsed) = serde_json::from_str::<VlmBlockJson>(cleaned) else {
        return NewScreenActivityBlock {
            analysis_mode: ScreenAnalysisMode::VlmGrid,
            summary: if raw_content.trim().is_empty() {
                fallback.summary
            } else {
                redact_secrets(raw_content.trim())
            },
            ..fallback
        };
    };

    let matched_doc_path = parsed.matched_doc_path.and_then(|p| {
        let trimmed = p.trim();
        allowed_docs
            .iter()
            .find(|d| d.path == trimmed)
            .map(|d| d.path.clone())
    });

    let category = parsed
        .category
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback.category);

    let topic = parsed
        .topic
        .map(|s| redact_secrets(s.trim()))
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback.topic);

    let summary = parsed
        .summary
        .map(|s| redact_secrets(s.trim()))
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback.summary);

    let keywords = parsed
        .keywords
        .map(|ks| {
            ks.into_iter()
                .map(|k| redact_secrets(k.trim()))
                .filter(|k| !k.is_empty())
                .take(8)
                .collect::<Vec<_>>()
        })
        .filter(|ks| !ks.is_empty())
        .unwrap_or(fallback.keywords);

    let stuck_signal = parsed.stuck_signal.unwrap_or(input.stuck_signal);
    let stuck_hint = if stuck_signal {
        parsed
            .stuck_hint
            .map(|h| redact_secrets(h.trim()))
            .filter(|h| !h.is_empty())
            .or(fallback.stuck_hint)
    } else {
        None
    };

    NewScreenActivityBlock {
        id: None,
        date: input.date.clone(),
        start_at: input.start_at.clone(),
        end_at: input.end_at.clone(),
        duration_sec: input.active_duration_sec.max(1),
        category,
        topic,
        summary,
        matched_doc_path,
        focus_score: parsed.focus_score.unwrap_or(input.focus_score).min(100),
        stuck_signal,
        stuck_hint,
        apps: fallback.apps,
        keywords,
        analysis_mode: ScreenAnalysisMode::VlmGrid,
    }
}

fn strip_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix("```json") {
        if let Some(body) = after_open.strip_suffix("```") {
            return body.trim();
        }
    } else if let Some(after_open) = trimmed.strip_prefix("```") {
        if let Some(body) = after_open.strip_suffix("```") {
            return body.trim();
        }
    }
    trimmed
}

pub fn build_l0_fallback_block(
    input: &BatchAnalysisInput,
    allowed_docs: &[&DocumentSummary],
) -> NewScreenActivityBlock {
    let mut apps_sorted = input.l0_apps.clone();
    apps_sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let primary_app = apps_sorted
        .first()
        .map(|(app, _)| app.clone())
        .unwrap_or_else(|| "Desktop".to_string());
    let category = infer_category_from_app(&primary_app);

    let clean_titles: Vec<String> = input
        .l0_titles
        .iter()
        .map(|t| redact_secrets(t.trim()))
        .filter(|t| !t.is_empty())
        .collect();

    let topic = clean_titles
        .first()
        .cloned()
        .unwrap_or_else(|| format!("{primary_app} session"));

    let app_breakdown = apps_sorted
        .iter()
        .take(4)
        .map(|(a, sec)| format!("{a} ({sec}s)"))
        .collect::<Vec<_>>()
        .join(", ");

    let summary = if app_breakdown.is_empty() {
        format!("Active desktop session ({}s)", input.active_duration_sec)
    } else {
        format!(
            "Focused in {app_breakdown} for {}s",
            input.active_duration_sec
        )
    };

    let matched_doc_path = allowed_docs
        .iter()
        .find(|doc| {
            let title_lower = doc.title.to_lowercase();
            !title_lower.is_empty()
                && clean_titles
                    .iter()
                    .any(|t| t.to_lowercase().contains(&title_lower))
        })
        .map(|doc| doc.path.clone());

    let apps: Vec<String> = apps_sorted.into_iter().map(|(a, _)| a).take(6).collect();
    let mut keywords: Vec<String> = apps.iter().map(|a| a.to_lowercase()).collect();
    keywords.push(category.clone());
    keywords.dedup();

    NewScreenActivityBlock {
        id: None,
        date: input.date.clone(),
        start_at: input.start_at.clone(),
        end_at: input.end_at.clone(),
        duration_sec: input.active_duration_sec.max(1),
        category,
        topic,
        summary,
        matched_doc_path,
        focus_score: input.focus_score.min(100),
        stuck_signal: input.stuck_signal,
        stuck_hint: input
            .stuck_signal
            .then(|| "Frequent switching detected in L0 window telemetry".to_string()),
        apps,
        keywords,
        analysis_mode: ScreenAnalysisMode::L0TextFallback,
    }
}

fn infer_category_from_app(app: &str) -> String {
    let lower = app.to_lowercase();
    if lower.contains("code")
        || lower.contains("idea")
        || lower.contains("rustrover")
        || lower.contains("terminal")
        || lower.contains("powershell")
        || lower.contains("wezterm")
        || lower.contains("cursor")
    {
        "coding".to_string()
    } else if lower.contains("obsidian")
        || lower.contains("ambra")
        || lower.contains("notion")
        || lower.contains("word")
    {
        "writing".to_string()
    } else if lower.contains("chrome")
        || lower.contains("edge")
        || lower.contains("firefox")
        || lower.contains("arc")
    {
        "research".to_string()
    } else if lower.contains("slack")
        || lower.contains("discord")
        || lower.contains("wechat")
        || lower.contains("feishu")
        || lower.contains("teams")
    {
        "communication".to_string()
    } else {
        "work".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use chrono::Local;
    use image::{DynamicImage, Rgb, RgbImage};
    use tempfile::tempdir;

    fn sample_frame() -> CapturedFrame {
        let img = RgbImage::from_pixel(1280, 720, Rgb([40, 60, 90]));
        CapturedFrame {
            timestamp: Local::now(),
            image: DynamicImage::ImageRgb8(img),
            change_score: 12.0,
        }
    }

    fn enabled_vision_slot() -> AiSlotConfig {
        AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5vl:7b".to_string(),
            enabled: true,
        }
    }

    #[tokio::test]
    async fn empty_batch_skips_afk_and_creates_fallback_for_stationary_active() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache_dir = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        let cache = ScreenCacheManager::new(&vault, &cache_dir).unwrap();
        let mock_ai = MockAiClient::new();
        let guard = BudgetGuard::new();
        let cfg = ScreenSenseConfig::default();
        let slot = enabled_vision_slot();

        // N = 0 and active < 60s -> Ok(None)
        let afk_res = BatchAnalyzer::analyze_and_commit(
            &db,
            &cache,
            &mock_ai,
            &guard,
            &cfg,
            &slot,
            None,
            BatchAnalysisInput {
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T10:00:00Z".to_string(),
                end_at: "2026-12-12T10:15:00Z".to_string(),
                active_duration_sec: 12,
                l0_apps: vec![],
                l0_titles: vec![],
                focus_score: 0,
                stuck_signal: false,
                frames: vec![],
                staging_files: vec![],
                prev_block_summary: None,
                recent_vault_docs: vec![],
            },
        )
        .await
        .unwrap();
        assert!(afk_res.is_none());

        // N = 0 and active >= 60s -> l0-text-fallback with 0 VLM calls
        let static_res = BatchAnalyzer::analyze_and_commit(
            &db,
            &cache,
            &mock_ai,
            &guard,
            &cfg,
            &slot,
            None,
            BatchAnalysisInput {
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T10:15:00Z".to_string(),
                end_at: "2026-12-12T10:30:00Z".to_string(),
                active_duration_sec: 600,
                l0_apps: vec![("Code.exe".to_string(), 600)],
                l0_titles: vec!["Reading SPEC.md".to_string()],
                focus_score: 88,
                stuck_signal: false,
                frames: vec![],
                staging_files: vec![],
                prev_block_summary: None,
                recent_vault_docs: vec![],
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(static_res.analysis_mode, ScreenAnalysisMode::L0TextFallback);
        assert_eq!(mock_ai.call_counts().chat_calls, 0);
    }

    #[tokio::test]
    async fn enforces_daily_vlm_budget_hard_cap_and_20min_semantic_merge() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache_dir = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        let cache = ScreenCacheManager::new(&vault, &cache_dir).unwrap();
        let mock_ai = MockAiClient::new();
        mock_ai.enqueue_reply(
            r#"{"category":"coding","topic":"Rust Vision","summary":"Implementing ambra-vision","focusScore":86,"stuckSignal":false,"keywords":["rust","vision"]}"#,
        );
        mock_ai.enqueue_reply(
            r#"{"category":"coding","topic":"Rust Vision","summary":"Writing tests for ambra-vision","focusScore":90,"stuckSignal":false,"keywords":["rust","tests"]}"#,
        );

        let guard = BudgetGuard::new();
        let cfg = ScreenSenseConfig {
            daily_vlm_budget: 1, // hard cap = 1 VLM call
            ..Default::default()
        };
        let slot = enabled_vision_slot();

        // Batch 1 uses VLM (1/1)
        let f1 = cache.write_staging_file("b1.jpg", &[1u8; 256]).unwrap();
        let b1 = BatchAnalyzer::analyze_and_commit(
            &db,
            &cache,
            &mock_ai,
            &guard,
            &cfg,
            &slot,
            None,
            BatchAnalysisInput {
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T10:00:00Z".to_string(),
                end_at: "2026-12-12T10:15:00Z".to_string(),
                active_duration_sec: 800,
                l0_apps: vec![("Code.exe".to_string(), 800)],
                l0_titles: vec!["Rust Vision".to_string()],
                focus_score: 86,
                stuck_signal: false,
                frames: vec![sample_frame()],
                staging_files: vec![f1],
                prev_block_summary: None,
                recent_vault_docs: vec![],
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(b1.analysis_mode, ScreenAnalysisMode::VlmGrid);
        assert_eq!(b1.merged_batches, 1);
        assert_eq!(mock_ai.call_counts().chat_calls, 1);

        // Batch 2 within 20 min hits daily budget cap -> switches cleanly to l0-text-fallback
        // and merges into Batch 1 (`merged_batches == 2`) because category & topic overlap!
        let f2 = cache.write_staging_file("b2.jpg", &[2u8; 256]).unwrap();
        let b2 = BatchAnalyzer::analyze_and_commit(
            &db,
            &cache,
            &mock_ai,
            &guard,
            &cfg,
            &slot,
            None,
            BatchAnalysisInput {
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T10:20:00Z".to_string(),
                end_at: "2026-12-12T10:35:00Z".to_string(),
                active_duration_sec: 700,
                l0_apps: vec![("Code.exe".to_string(), 700)],
                l0_titles: vec!["Rust Vision - diff.rs".to_string()],
                focus_score: 90,
                stuck_signal: false,
                frames: vec![sample_frame()],
                staging_files: vec![f2],
                prev_block_summary: Some(b1.summary.clone()),
                recent_vault_docs: vec![],
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(b2.analysis_mode, ScreenAnalysisMode::L0TextFallback);
        assert_eq!(b2.merged_batches, 2);
        assert_eq!(b2.id, b1.id);
        assert_eq!(mock_ai.call_counts().chat_calls, 1);
    }

    #[tokio::test]
    async fn metadata_only_writes_zero_bytes_and_circuit_breaker_falls_back() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache_dir = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        let cache = ScreenCacheManager::new(&vault, &cache_dir).unwrap();
        let mock_ai = MockAiClient::new();
        let guard = BudgetGuard::new();
        let slot = enabled_vision_slot();

        // MetadataOnly never touches disk or VLM
        let meta_cfg = ScreenSenseConfig {
            storage_mode: ScreenStorageMode::MetadataOnly,
            ..Default::default()
        };
        let b_meta = BatchAnalyzer::analyze_and_commit(
            &db,
            &cache,
            &mock_ai,
            &guard,
            &meta_cfg,
            &slot,
            None,
            BatchAnalysisInput {
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T11:00:00Z".to_string(),
                end_at: "2026-12-12T11:15:00Z".to_string(),
                active_duration_sec: 500,
                l0_apps: vec![("Obsidian.exe".to_string(), 500)],
                l0_titles: vec!["Daily Notes".to_string()],
                focus_score: 80,
                stuck_signal: false,
                frames: vec![sample_frame()],
                staging_files: vec![],
                prev_block_summary: None,
                recent_vault_docs: vec![],
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(b_meta.analysis_mode, ScreenAnalysisMode::L0TextFallback);
        assert_eq!(mock_ai.call_counts().chat_calls, 0);
        assert_eq!(
            cache
                .get_cache_stats(ScreenStorageMode::MetadataOnly, 300)
                .unwrap()
                .file_count,
            0
        );

        // Open Vision circuit breaker -> RingBuffer falls back cleanly to l0-text-fallback and moves grid to ring/
        for _ in 0..3 {
            guard.record_failure(AiSlotKind::Vision, "503 unavailable");
        }
        let ring_cfg = ScreenSenseConfig {
            storage_mode: ScreenStorageMode::RingBuffer,
            ..Default::default()
        };
        let b_ring = BatchAnalyzer::analyze_and_commit(
            &db,
            &cache,
            &mock_ai,
            &guard,
            &ring_cfg,
            &slot,
            None,
            BatchAnalysisInput {
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T12:00:00Z".to_string(),
                end_at: "2026-12-12T12:15:00Z".to_string(),
                active_duration_sec: 400,
                l0_apps: vec![("Code.exe".to_string(), 400)],
                l0_titles: vec!["main.rs".to_string()],
                focus_score: 75,
                stuck_signal: false,
                frames: vec![sample_frame()],
                staging_files: vec![],
                prev_block_summary: None,
                recent_vault_docs: vec![],
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(b_ring.analysis_mode, ScreenAnalysisMode::L0TextFallback);
        assert_eq!(mock_ai.call_counts().chat_calls, 0);
        let ring_stats = cache
            .get_cache_stats(ScreenStorageMode::RingBuffer, 300)
            .unwrap();
        assert_eq!(ring_stats.file_count, 1);
        assert!(ring_stats.bytes_used > 0);
    }

    #[tokio::test]
    async fn cleans_up_staging_and_grid_when_merge_or_insert_block_fails() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache_dir = tmp.path().join("Cache");
        std::fs::create_dir_all(&vault).unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        db.write(|conn| {
            conn.execute_batch("DROP TABLE screen_activity_blocks;")
                .map_err(|e| AmbraError::Database(e.to_string()))
        })
        .await
        .unwrap();

        let cache = ScreenCacheManager::new(&vault, &cache_dir).unwrap();
        let mock_ai = MockAiClient::new();
        let guard = BudgetGuard::new();
        let cfg = ScreenSenseConfig {
            storage_mode: ScreenStorageMode::RingBuffer,
            ..Default::default()
        };
        let slot = AiSlotConfig::default();

        let f1 = cache
            .write_staging_file("orphan1.jpg", &[1u8; 128])
            .unwrap();
        let f2 = cache
            .write_staging_file("orphan2.jpg", &[2u8; 128])
            .unwrap();
        assert!(f1.exists());
        assert!(f2.exists());

        let err = BatchAnalyzer::analyze_and_commit(
            &db,
            &cache,
            &mock_ai,
            &guard,
            &cfg,
            &slot,
            None,
            BatchAnalysisInput {
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T12:00:00Z".to_string(),
                end_at: "2026-12-12T12:15:00Z".to_string(),
                active_duration_sec: 400,
                l0_apps: vec![("Code.exe".to_string(), 400)],
                l0_titles: vec!["main.rs".to_string()],
                focus_score: 75,
                stuck_signal: false,
                frames: vec![sample_frame()],
                staging_files: vec![f1.clone(), f2.clone()],
                prev_block_summary: None,
                recent_vault_docs: vec![],
            },
        )
        .await
        .unwrap_err();

        assert!(matches!(err, AmbraError::Database(_)));
        assert!(!f1.exists());
        assert!(!f2.exists());
        let stats = cache
            .get_cache_stats(ScreenStorageMode::RingBuffer, 300)
            .unwrap();
        assert_eq!(stats.file_count, 0);
        assert_eq!(stats.bytes_used, 0);
    }
}
