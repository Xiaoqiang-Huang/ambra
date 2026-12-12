use std::path::Path;

use ambra_ai::{AiClient, AiSlotKind, ChatCompletionRequest, ChatMessageInput};
use ambra_core::config::{AiProviderKind, AiSlotConfig, LanguageCode};
use ambra_core::dto::{DailyDraftReceipt, ScreenActivityBlockDto};
use ambra_core::{redact_secrets, resolve_safe_vault_path, AmbraError};
use ambra_db::repos::{ScreenRepo, VaultRepo};

pub async fn generate_evening_diary_draft(
    date: &str,
    screen_repo: &ScreenRepo,
    vault_repo: &VaultRepo,
    vault_root: &Path,
    ai_client: &dyn AiClient,
    ai_slot: Option<(&AiSlotConfig, AiSlotKind, Option<&str>)>,
    language: LanguageCode,
) -> Result<DailyDraftReceipt, AmbraError> {
    let blocks = screen_repo.list_by_date(date.to_string()).await?;
    let docs = vault_repo.list_documents().await?;

    let mut note_snippets: Vec<(String, String)> = Vec::new();
    for doc in docs
        .into_iter()
        .filter(|d| !d.ai_excluded)
        .filter(|d| is_todays_capture_or_daily(&d.path, date))
        .take(5)
    {
        if let Ok(full_path) = resolve_safe_vault_path(vault_root, &doc.path) {
            if let Ok(raw) = std::fs::read_to_string(&full_path) {
                let truncated: String = redact_secrets(&raw).chars().take(1200).collect();
                note_snippets.push((doc.path, truncated));
            }
        }
    }

    let suggested_path = resolve_suggested_daily_path(vault_root, date, language);

    if let Some((slot, slot_kind, api_key)) = ai_slot {
        if slot.enabled
            && slot.provider != AiProviderKind::Disabled
            && !slot.model.trim().is_empty()
        {
            let prompt = build_diary_prompt(date, &blocks, &note_snippets, language);
            let req = ChatCompletionRequest {
                slot: slot_kind,
                messages: vec![
                    ChatMessageInput::text(
                        "system",
                        "You are Ambra, a calm personal companion helping the user draft a concise, grounded evening reflection diary in Markdown based strictly on today's activity blocks and quick captures. Never invent facts.",
                    ),
                    ChatMessageInput::text("user", prompt),
                ],
                temperature: Some(0.4),
                max_tokens: Some(900),
                json_mode: false,
                tools: Vec::new(),
            };

            if let Ok(resp) = ai_client.complete_chat(slot, api_key, req).await {
                let text = resp.content.trim();
                if !text.is_empty() {
                    return Ok(DailyDraftReceipt {
                        markdown: text.to_string(),
                        suggested_path,
                    });
                }
            }
        }
    }

    let markdown = build_deterministic_diary_markdown(date, &blocks, &note_snippets, language);
    Ok(DailyDraftReceipt {
        markdown,
        suggested_path,
    })
}

fn resolve_suggested_daily_path(vault_root: &Path, date: &str, language: LanguageCode) -> String {
    if vault_root.join("日记").is_dir() {
        return format!("日记/{date}.md");
    }
    if vault_root.join("Daily").is_dir() {
        return format!("Daily/{date}.md");
    }
    match language {
        LanguageCode::ZhCn => format!("日记/{date}.md"),
        LanguageCode::EnUs => format!("Daily/{date}.md"),
    }
}

fn is_todays_capture_or_daily(path: &str, date: &str) -> bool {
    let lower = path.to_lowercase();
    path.contains(date)
        && (lower.contains("quickcapture")
            || lower.contains("inbox")
            || lower.contains("daily")
            || path.contains("日记")
            || lower.contains("stream"))
}

fn build_diary_prompt(
    date: &str,
    blocks: &[ScreenActivityBlockDto],
    note_snippets: &[(String, String)],
    language: LanguageCode,
) -> String {
    let lang = match language {
        LanguageCode::ZhCn => "简体中文",
        LanguageCode::EnUs => "English",
    };

    let timeline_text = if blocks.is_empty() {
        "No screen activity blocks recorded today.".to_string()
    } else {
        blocks
            .iter()
            .map(|b| {
                format!(
                    "- [{} .. {}] ({}, focus={}): {} — {}",
                    b.start_at, b.end_at, b.category, b.focus_score, b.topic, b.summary
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let notes_text = if note_snippets.is_empty() {
        "No quick captures recorded today.".to_string()
    } else {
        note_snippets
            .iter()
            .map(|(p, c)| format!("### {p}\n{c}"))
            .collect::<Vec<_>>()
            .join("\n\n")
    };

    format!(
        "Language: {lang}\nDate: {date}\n\nToday's Screen Activity Timeline:\n{timeline_text}\n\nToday's Quick Captures & Notes:\n{notes_text}\n\nWrite a clean Markdown evening diary draft with sections for Summary, Key Focus Blocks, Quick Notes, and Tomorrow's Next Step."
    )
}

fn build_deterministic_diary_markdown(
    date: &str,
    blocks: &[ScreenActivityBlockDto],
    note_snippets: &[(String, String)],
    language: LanguageCode,
) -> String {
    let total_mins: u32 = blocks.iter().map(|b| b.duration_sec).sum::<u32>() / 60;

    match language {
        LanguageCode::ZhCn => {
            let mut out = format!("# {date} 晚间回顾草稿\n\n");
            out.push_str(&format!(
                "- 记录活动块数：{}\n- 累计有效专注时长：约 {total_mins} 分钟\n\n",
                blocks.len()
            ));
            out.push_str("## 今日活动脉络\n\n");
            if blocks.is_empty() {
                out.push_str("- 今日暂无屏幕感知活动记录。\n");
            } else {
                for b in blocks {
                    let mins = (b.duration_sec / 60).max(1);
                    out.push_str(&format!(
                        "- **[{} · {}m · 专注 {}]** {} — {}\n",
                        b.category, mins, b.focus_score, b.topic, b.summary
                    ));
                }
            }
            out.push_str("\n## 今日速记摘录\n\n");
            if note_snippets.is_empty() {
                out.push_str("- 今日暂无速记或日记摘录。\n");
            } else {
                for (path, content) in note_snippets {
                    let preview: String = content.lines().take(4).collect::<Vec<_>>().join(" ");
                    out.push_str(&format!("- `{path}`: {preview}\n"));
                }
            }
            out.push_str("\n## 明日微步\n\n- [ ] \n");
            out
        }
        LanguageCode::EnUs => {
            let mut out = format!("# {date} Evening Reflection Draft\n\n");
            out.push_str(&format!(
                "- Activity blocks: {}\n- Active focus time: ~{total_mins} min\n\n",
                blocks.len()
            ));
            out.push_str("## Activity Timeline\n\n");
            if blocks.is_empty() {
                out.push_str("- No screen activity blocks recorded today.\n");
            } else {
                for b in blocks {
                    let mins = (b.duration_sec / 60).max(1);
                    out.push_str(&format!(
                        "- **[{} · {}m · focus {}]** {} — {}\n",
                        b.category, mins, b.focus_score, b.topic, b.summary
                    ));
                }
            }
            out.push_str("\n## Quick Captures\n\n");
            if note_snippets.is_empty() {
                out.push_str("- No quick captures recorded today.\n");
            } else {
                for (path, content) in note_snippets {
                    let preview: String = content.lines().take(4).collect::<Vec<_>>().join(" ");
                    out.push_str(&format!("- `{path}`: {preview}\n"));
                }
            }
            out.push_str("\n## Tomorrow's Next Step\n\n- [ ] \n");
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::dto::ScreenAnalysisMode;
    use ambra_db::repos::screen_repo::NewScreenActivityBlock;
    use ambra_db::repos::vault_repo::UpsertDocumentInput;
    use ambra_db::DbHandle;
    use tempfile::tempdir;

    #[tokio::test]
    async fn generates_deterministic_evening_diary_draft_and_excludes_sensitive_notes() {
        let tmp = tempdir().unwrap();
        let vault_root = tmp.path().join("Vault");
        std::fs::create_dir_all(vault_root.join("Inbox")).unwrap();
        std::fs::create_dir_all(vault_root.join("Daily")).unwrap();
        std::fs::write(
            vault_root.join("Inbox/QuickCapture-2026-12-12.md"),
            "- Captured idea about screen sense",
        )
        .unwrap();
        std::fs::write(
            vault_root.join("Inbox/QuickCapture-2026-12-12-secret.md"),
            "TOP SECRET EXCLUDED NOTE",
        )
        .unwrap();

        let db = DbHandle::open_in_memory().unwrap();
        db.screen()
            .insert_block(NewScreenActivityBlock {
                id: None,
                date: "2026-12-12".to_string(),
                start_at: "2026-12-12T09:00:00Z".to_string(),
                end_at: "2026-12-12T09:30:00Z".to_string(),
                duration_sec: 1800,
                category: "coding".to_string(),
                topic: "Ambra Vision".to_string(),
                summary: "Built privacy filter and dHash dedup".to_string(),
                matched_doc_path: None,
                focus_score: 88,
                stuck_signal: false,
                stuck_hint: None,
                apps: vec!["Code.exe".to_string()],
                keywords: vec!["rust".to_string()],
                analysis_mode: ScreenAnalysisMode::L0TextFallback,
            })
            .await
            .unwrap();

        db.vault()
            .upsert_document(UpsertDocumentInput {
                path: "Inbox/QuickCapture-2026-12-12.md".to_string(),
                title: "Quick Capture".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec![],
                ai_excluded: false,
                word_count: 6,
                content_hash: "h1".to_string(),
                mtime_ms: 100,
                chunks: vec![],
                links: vec![],
            })
            .await
            .unwrap();

        db.vault()
            .upsert_document(UpsertDocumentInput {
                path: "Inbox/QuickCapture-2026-12-12-secret.md".to_string(),
                title: "Secret Capture".to_string(),
                frontmatter_json: "{}".to_string(),
                tags: vec![],
                ai_excluded: true,
                word_count: 4,
                content_hash: "h2".to_string(),
                mtime_ms: 100,
                chunks: vec![],
                links: vec![],
            })
            .await
            .unwrap();

        let mock_ai = MockAiClient::new();
        let draft = generate_evening_diary_draft(
            "2026-12-12",
            &db.screen(),
            &db.vault(),
            &vault_root,
            &mock_ai,
            None,
            LanguageCode::EnUs,
        )
        .await
        .unwrap();

        assert_eq!(draft.suggested_path, "Daily/2026-12-12.md");
        assert!(draft.markdown.contains("Ambra Vision"));
        assert!(draft.markdown.contains("Captured idea about screen sense"));
        assert!(!draft.markdown.contains("TOP SECRET EXCLUDED NOTE"));
    }
}
