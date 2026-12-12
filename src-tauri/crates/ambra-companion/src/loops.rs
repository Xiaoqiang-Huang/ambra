use std::collections::HashSet;

use ambra_core::dto::{OpenLoopDto, OpenLoopStatus};
use ambra_core::AmbraError;
use ambra_db::repos::companion_repo::NewOpenLoop;
use ambra_db::repos::CompanionRepo;
use chrono::{DateTime, Duration, Utc};

use crate::cadence::OpenLoopDraft;

const DEFAULT_DUE_AFTER_HOURS: i64 = 12;
const DEFAULT_EXPIRES_IN_HOURS: i64 = 72;
const MAX_NEW_LOOPS_PER_TURN: usize = 3;

pub fn parse_open_loop_status_filter(
    raw: Option<&str>,
) -> Result<Option<OpenLoopStatus>, AmbraError> {
    match raw.map(str::trim) {
        None | Some("") | Some("all") => Ok(None),
        Some("open") => Ok(Some(OpenLoopStatus::Open)),
        Some("followed_up") | Some("followedUp") => Ok(Some(OpenLoopStatus::FollowedUp)),
        Some("resolved") => Ok(Some(OpenLoopStatus::Resolved)),
        Some("expired") => Ok(Some(OpenLoopStatus::Expired)),
        Some(other) => Err(AmbraError::Validation(format!(
            "Invalid open loop status '{other}'; expected one of: open, followed_up, resolved, expired, all"
        ))),
    }
}

/// Auto-expires any `open` or `followed_up` open loops whose `expires_at <= now`,
/// then returns the requested filtered list.
pub async fn list_and_expire_loops(
    repo: &CompanionRepo,
    status_filter: Option<OpenLoopStatus>,
    now: DateTime<Utc>,
) -> Result<Vec<OpenLoopDto>, AmbraError> {
    let all = repo.list_open_loops(None).await?;
    let mut expired_any = false;

    for item in &all {
        if matches!(
            item.status,
            OpenLoopStatus::Open | OpenLoopStatus::FollowedUp
        ) && is_past_timestamp(&item.expires_at, now)
            && repo
                .update_open_loop_status(item.id.clone(), OpenLoopStatus::Expired)
                .await?
        {
            expired_any = true;
        }
    }

    if !expired_any {
        return Ok(match status_filter {
            Some(target) => all.into_iter().filter(|l| l.status == target).collect(),
            None => all,
        });
    }

    repo.list_open_loops(status_filter).await
}

/// Creates new open loops extracted from a turn, deduplicating against currently open topics
/// and normalizing `due_after` / `expires_at` timestamps.
pub async fn create_loops_from_drafts(
    repo: &CompanionRepo,
    drafts: &[OpenLoopDraft],
    default_source_ref: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Vec<OpenLoopDto>, AmbraError> {
    if drafts.is_empty() {
        return Ok(Vec::new());
    }

    let existing = list_and_expire_loops(repo, Some(OpenLoopStatus::Open), now).await?;
    let mut seen_topics: HashSet<String> = existing
        .into_iter()
        .map(|l| normalize_topic(&l.topic))
        .collect();

    let mut created = Vec::new();
    for draft in drafts.iter().take(MAX_NEW_LOOPS_PER_TURN) {
        let topic = draft.topic.trim();
        if topic.is_empty() {
            continue;
        }
        let norm_topic = normalize_topic(topic);
        if !seen_topics.insert(norm_topic) {
            continue;
        }

        let due_after = resolve_due_after(draft, now);
        let expires_at = resolve_expires_at(draft, due_after, now);
        let emotional_weight = draft.emotional_weight.unwrap_or(0.60).clamp(0.0, 1.0);
        let source_ref = draft
            .source_ref
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(default_source_ref)
            .map(str::to_string);

        let dto = repo
            .create_open_loop(NewOpenLoop {
                id: None,
                topic: topic.to_string(),
                detail: draft.detail.trim().to_string(),
                emotional_weight,
                due_after: due_after.to_rfc3339(),
                expires_at: expires_at.to_rfc3339(),
                source_ref,
            })
            .await?;
        created.push(dto);
    }

    Ok(created)
}

pub async fn resolve_open_loop(
    repo: &CompanionRepo,
    loop_id: &str,
    status: OpenLoopStatus,
) -> Result<(), AmbraError> {
    let trimmed = loop_id.trim();
    if trimmed.is_empty() {
        return Err(AmbraError::Validation(
            "Open loop id cannot be empty".to_string(),
        ));
    }
    let updated = repo
        .update_open_loop_status(trimmed.to_string(), status)
        .await?;
    if !updated {
        return Err(AmbraError::Validation(format!(
            "Open loop '{trimmed}' not found"
        )));
    }
    Ok(())
}

fn normalize_topic(topic: &str) -> String {
    topic
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn is_past_timestamp(raw: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|dt| dt.with_timezone(&Utc) <= now)
        .unwrap_or(false)
}

fn resolve_due_after(draft: &OpenLoopDraft, now: DateTime<Utc>) -> DateTime<Utc> {
    if let Some(raw) = &draft.due_after {
        if let Ok(dt) = DateTime::parse_from_rfc3339(raw.trim()) {
            return dt.with_timezone(&Utc);
        }
    }
    let hours = draft
        .due_after_hours
        .filter(|h| h.is_finite() && *h >= 0.0)
        .unwrap_or(DEFAULT_DUE_AFTER_HOURS as f64);
    now + Duration::seconds((hours * 3600.0).round() as i64)
}

fn resolve_expires_at(
    draft: &OpenLoopDraft,
    due_after: DateTime<Utc>,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    if let Some(raw) = &draft.expires_at {
        if let Ok(dt) = DateTime::parse_from_rfc3339(raw.trim()) {
            let parsed = dt.with_timezone(&Utc);
            return if parsed > due_after {
                parsed
            } else {
                due_after + Duration::hours(24)
            };
        }
    }
    let hours = draft
        .expires_in_hours
        .filter(|h| h.is_finite() && *h >= 1.0)
        .unwrap_or(DEFAULT_EXPIRES_IN_HOURS as f64);
    let candidate = now + Duration::seconds((hours * 3600.0).round() as i64);
    if candidate > due_after {
        candidate
    } else {
        due_after + Duration::hours(24)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_db::DbHandle;

    #[tokio::test]
    async fn creates_deduplicates_resolves_and_auto_expires_open_loops() {
        let db = DbHandle::open_in_memory().unwrap();
        let repo = db.companion();
        let now = Utc::now();

        let created = create_loops_from_drafts(
            &repo,
            &[
                OpenLoopDraft {
                    topic: "Finish release checklist".to_string(),
                    detail: "Check NSIS build".to_string(),
                    emotional_weight: Some(0.8),
                    due_after_hours: Some(6.0),
                    expires_in_hours: Some(48.0),
                    due_after: None,
                    expires_at: None,
                    source_ref: None,
                },
                OpenLoopDraft {
                    topic: "  finish   release checklist ".to_string(),
                    detail: "Duplicate topic".to_string(),
                    emotional_weight: None,
                    due_after_hours: None,
                    expires_in_hours: None,
                    due_after: None,
                    expires_at: None,
                    source_ref: None,
                },
            ],
            Some("sess_1"),
            now,
        )
        .await
        .unwrap();

        assert_eq!(created.len(), 1);
        assert_eq!(created[0].status, OpenLoopStatus::Open);
        assert_eq!(created[0].source_ref.as_deref(), Some("sess_1"));

        // Add an already-expired open loop
        let expired_seed = repo
            .create_open_loop(NewOpenLoop {
                id: None,
                topic: "Old expired reminder".to_string(),
                detail: "Should expire automatically".to_string(),
                emotional_weight: 0.5,
                due_after: (now - Duration::hours(48)).to_rfc3339(),
                expires_at: (now - Duration::hours(1)).to_rfc3339(),
                source_ref: None,
            })
            .await
            .unwrap();

        let open_only = list_and_expire_loops(&repo, Some(OpenLoopStatus::Open), now)
            .await
            .unwrap();
        assert_eq!(open_only.len(), 1);
        assert_eq!(open_only[0].id, created[0].id);

        let expired_only = list_and_expire_loops(&repo, Some(OpenLoopStatus::Expired), now)
            .await
            .unwrap();
        assert_eq!(expired_only.len(), 1);
        assert_eq!(expired_only[0].id, expired_seed.id);

        resolve_open_loop(&repo, &created[0].id, OpenLoopStatus::Resolved)
            .await
            .unwrap();
        let resolved = list_and_expire_loops(&repo, Some(OpenLoopStatus::Resolved), now)
            .await
            .unwrap();
        assert_eq!(resolved.len(), 1);

        assert!(matches!(
            resolve_open_loop(&repo, "missing_loop", OpenLoopStatus::Resolved).await,
            Err(AmbraError::Validation(_))
        ));
    }
}
