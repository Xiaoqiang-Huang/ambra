use std::collections::HashSet;

use ambra_core::dto::{InnerMindRoleId, MemoryRole};
use ambra_core::AmbraError;
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::prompts::{inner_mind_role_label, sanitize_citations};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EvidenceSourceKind {
    PersonaMemory,
    VaultDocument,
    ActiveDocument,
    ScreenActivity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlackboardEvidenceItem {
    pub ref_id: String,
    pub title: String,
    pub excerpt: String,
    pub source_kind: EvidenceSourceKind,
    pub memory_role: Option<MemoryRole>,
    pub ai_excluded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlackboardContribution {
    pub id: String,
    pub role: InnerMindRoleId,
    pub role_label: String,
    pub round: u8,
    pub stance: String,
    pub citations: Vec<String>,
    pub challenges_role: Option<InnerMindRoleId>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInterjection {
    pub text: String,
    pub at: String,
}

#[derive(Debug, Clone)]
pub struct InnerMindBlackboard {
    pub session_id: String,
    pub turn_id: String,
    pub topic: String,
    evidence_pool: Vec<BlackboardEvidenceItem>,
    contributions: Vec<BlackboardContribution>,
    user_interjections: Vec<UserInterjection>,
    synthesis: Option<String>,
    contribution_seq: usize,
}

impl InnerMindBlackboard {
    pub fn new(
        session_id: impl Into<String>,
        turn_id: impl Into<String>,
        topic: impl Into<String>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            turn_id: turn_id.into(),
            topic: topic.into().trim().to_string(),
            evidence_pool: Vec::new(),
            contributions: Vec::new(),
            user_interjections: Vec::new(),
            synthesis: None,
            contribution_seq: 0,
        }
    }

    /// Adds evidence to the blackboard. Once a `ref_id` is marked `ai_excluded = true`,
    /// subsequent additions for the same `ref_id` can never downgrade it to non-excluded,
    /// and excluded excerpts are scrubbed from memory.
    pub fn add_evidence(&mut self, mut item: BlackboardEvidenceItem) {
        let clean_ref = item.ref_id.trim().to_string();
        if clean_ref.is_empty() {
            return;
        }
        item.ref_id = clean_ref.clone();
        if item.title.trim().is_empty() {
            item.title = clean_ref.clone();
        }
        if item.ai_excluded {
            item.excerpt.clear();
        }

        if let Some(existing) = self
            .evidence_pool
            .iter_mut()
            .find(|e| e.ref_id.eq_ignore_ascii_case(&clean_ref))
        {
            let excluded = existing.ai_excluded || item.ai_excluded;
            *existing = BlackboardEvidenceItem {
                ai_excluded: excluded,
                excerpt: if excluded {
                    String::new()
                } else {
                    item.excerpt
                },
                ..item
            };
            return;
        }

        self.evidence_pool.push(item);
    }

    /// Returns only evidence items allowed to enter AI prompts (`!ai_excluded`).
    pub fn safe_evidence_pool(&self) -> Vec<&BlackboardEvidenceItem> {
        self.evidence_pool
            .iter()
            .filter(|e| !e.ai_excluded)
            .collect()
    }

    pub fn safe_evidence_refs(&self) -> Vec<String> {
        self.safe_evidence_pool()
            .into_iter()
            .map(|e| e.ref_id.clone())
            .collect()
    }

    pub fn excluded_count(&self) -> usize {
        self.evidence_pool.iter().filter(|e| e.ai_excluded).count()
    }

    pub fn add_contribution(
        &mut self,
        role: InnerMindRoleId,
        round: u8,
        stance: impl Into<String>,
        raw_citations: &[String],
        challenges_role: Option<InnerMindRoleId>,
    ) -> Result<BlackboardContribution, AmbraError> {
        let clean_stance = stance.into().trim().to_string();
        if clean_stance.is_empty() {
            return Err(AmbraError::Validation(
                "Blackboard contribution stance cannot be empty".to_string(),
            ));
        }

        self.contribution_seq += 1;
        let safe_refs = self.safe_evidence_refs();
        let citations = sanitize_citations(raw_citations, &safe_refs);

        let entry = BlackboardContribution {
            id: format!("bb_{}_r{}_{}", self.turn_id, round, self.contribution_seq),
            role,
            role_label: inner_mind_role_label(role).to_string(),
            round,
            stance: clean_stance,
            citations,
            challenges_role,
            created_at: Utc::now().to_rfc3339(),
        };
        self.contributions.push(entry.clone());
        Ok(entry)
    }

    pub fn contributions(&self, round: Option<u8>) -> Vec<&BlackboardContribution> {
        self.contributions
            .iter()
            .filter(|c| round.is_none_or(|r| c.round == r))
            .collect()
    }

    pub fn interject(&mut self, text: impl Into<String>) -> Option<UserInterjection> {
        let clean = text.into().trim().to_string();
        if clean.is_empty() {
            return None;
        }
        let entry = UserInterjection {
            text: clean,
            at: Utc::now().to_rfc3339(),
        };
        self.user_interjections.push(entry.clone());
        Some(entry)
    }

    pub fn interjections(&self) -> &[UserInterjection] {
        &self.user_interjections
    }

    pub fn set_synthesis(&mut self, text: impl Into<String>) {
        let clean = text.into().trim().to_string();
        if !clean.is_empty() {
            self.synthesis = Some(clean);
        }
    }

    pub fn synthesis(&self) -> Option<&str> {
        self.synthesis.as_deref()
    }

    /// Returns deduplicated citations verified against the non-excluded evidence pool.
    pub fn verified_citations(&self) -> Vec<String> {
        let safe_refs = self.safe_evidence_refs();
        let safe_set: HashSet<&str> = safe_refs.iter().map(String::as_str).collect();
        let mut out = Vec::new();
        let mut seen = HashSet::new();

        for contrib in &self.contributions {
            for cite in &contrib.citations {
                if safe_set.contains(cite.as_str()) && seen.insert(cite.clone()) {
                    out.push(cite.clone());
                }
            }
        }

        if out.is_empty() {
            safe_refs
        } else {
            out
        }
    }

    pub fn format_safe_evidence_for_prompt(&self) -> String {
        let safe = self.safe_evidence_pool();
        if safe.is_empty() {
            return "- （暂无本地非敏感关联证据）".to_string();
        }
        safe.iter()
            .map(|item| {
                let role_tag = match item.memory_role {
                    Some(MemoryRole::Boundary) => " [boundary]",
                    Some(MemoryRole::SharedBond) => " [shared-bond]",
                    Some(MemoryRole::Promise) => " [promise]",
                    Some(MemoryRole::SelfRole) | None => "",
                };
                format!(
                    "- [ref: {}]{} {} — {}",
                    item.ref_id,
                    role_tag,
                    item.title,
                    truncate_chars(&item.excerpt, 320)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blackboard_never_exposes_ai_excluded_evidence_or_citations() {
        let mut bb = InnerMindBlackboard::new("sess_1", "turn_1", "取舍纠结");
        bb.add_evidence(BlackboardEvidenceItem {
            ref_id: "notes/PublicPlan.md".to_string(),
            title: "Public Plan".to_string(),
            excerpt: "Ship core desktop client first.".to_string(),
            source_kind: EvidenceSourceKind::VaultDocument,
            memory_role: None,
            ai_excluded: false,
        });
        bb.add_evidence(BlackboardEvidenceItem {
            ref_id: "private/Secret.md".to_string(),
            title: "Secret".to_string(),
            excerpt: "Must never appear in prompt!".to_string(),
            source_kind: EvidenceSourceKind::ActiveDocument,
            memory_role: None,
            ai_excluded: true,
        });
        // Attempting to re-add the same ref as non-excluded cannot downgrade protection.
        bb.add_evidence(BlackboardEvidenceItem {
            ref_id: "private/Secret.md".to_string(),
            title: "Secret".to_string(),
            excerpt: "Leak attempt".to_string(),
            source_kind: EvidenceSourceKind::VaultDocument,
            memory_role: None,
            ai_excluded: false,
        });

        assert_eq!(bb.safe_evidence_pool().len(), 1);
        assert_eq!(bb.excluded_count(), 1);
        let prompt_block = bb.format_safe_evidence_for_prompt();
        assert!(prompt_block.contains("notes/PublicPlan.md"));
        assert!(!prompt_block.contains("Secret.md"));
        assert!(!prompt_block.contains("Leak attempt"));

        let contrib = bb
            .add_contribution(
                InnerMindRoleId::ProjectKnowledge,
                1,
                "Focus on core milestone.",
                &[
                    "notes/PublicPlan.md".to_string(),
                    "private/Secret.md".to_string(),
                    "fake/NonExistent.md".to_string(),
                ],
                None,
            )
            .unwrap();
        assert_eq!(contrib.citations, vec!["notes/PublicPlan.md"]);
        assert_eq!(bb.verified_citations(), vec!["notes/PublicPlan.md"]);
    }
}
