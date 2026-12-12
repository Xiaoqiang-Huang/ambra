pub mod budget_repo;
pub mod companion_repo;
pub mod memory_repo;
pub mod screen_repo;
pub mod vault_repo;

pub use budget_repo::BudgetRepo;
pub use companion_repo::CompanionRepo;
pub use memory_repo::MemoryRepo;
pub use screen_repo::ScreenRepo;
pub use vault_repo::VaultRepo;

use ambra_core::config::RelationMode;
use ambra_core::dto::{
    BudgetBucket, CandidateStatus, ChatSessionMode, MemoryHorizon, MemoryRole, MemoryStatus,
    MessageOrigin, OpenLoopStatus, PersonaDimension, ScreenAnalysisMode,
};
use ambra_core::AmbraError;
use sha2::{Digest, Sha256};

pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    hex::encode(digest)
}

/// Normalizes text for tombstone matching: lowercase, collapse whitespace, strip punctuation.
pub fn normalize_text_for_tombstone(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut prev_space = true;

    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                normalized.push(lower);
            }
            prev_space = false;
        } else if !prev_space {
            normalized.push(' ');
            prev_space = true;
        }
    }

    normalized.trim().to_string()
}

pub fn normalized_content_hash(text: &str) -> String {
    sha256_hex(&normalize_text_for_tombstone(text))
}

pub(crate) fn dimension_to_str(d: PersonaDimension) -> &'static str {
    match d {
        PersonaDimension::ProfileRelations => "01-profile-relations",
        PersonaDimension::LifeEpisodes => "02-life-episodes",
        PersonaDimension::PrinciplesLessons => "03-principles-lessons",
        PersonaDimension::IdeasQuestions => "04-ideas-questions",
        PersonaDimension::PsychologyPatterns => "05-psychology-patterns",
    }
}

pub(crate) fn str_to_dimension(s: &str) -> Result<PersonaDimension, AmbraError> {
    match s {
        "01-profile-relations" => Ok(PersonaDimension::ProfileRelations),
        "02-life-episodes" => Ok(PersonaDimension::LifeEpisodes),
        "03-principles-lessons" => Ok(PersonaDimension::PrinciplesLessons),
        "04-ideas-questions" => Ok(PersonaDimension::IdeasQuestions),
        "05-psychology-patterns" => Ok(PersonaDimension::PsychologyPatterns),
        other => Err(AmbraError::Database(format!(
            "Unknown persona dimension '{other}'"
        ))),
    }
}

pub(crate) fn role_to_str(r: MemoryRole) -> &'static str {
    match r {
        MemoryRole::SelfRole => "self",
        MemoryRole::SharedBond => "shared-bond",
        MemoryRole::Promise => "promise",
        MemoryRole::Boundary => "boundary",
    }
}

pub(crate) fn str_to_role(s: &str) -> Result<MemoryRole, AmbraError> {
    match s {
        "self" => Ok(MemoryRole::SelfRole),
        "shared-bond" => Ok(MemoryRole::SharedBond),
        "promise" => Ok(MemoryRole::Promise),
        "boundary" => Ok(MemoryRole::Boundary),
        other => Err(AmbraError::Database(format!(
            "Unknown memory_role '{other}'"
        ))),
    }
}

pub(crate) fn horizon_to_str(h: MemoryHorizon) -> &'static str {
    match h {
        MemoryHorizon::Session => "session",
        MemoryHorizon::Phase => "phase",
        MemoryHorizon::LongTerm => "long-term",
    }
}

pub(crate) fn str_to_horizon(s: &str) -> Result<MemoryHorizon, AmbraError> {
    match s {
        "session" => Ok(MemoryHorizon::Session),
        "phase" => Ok(MemoryHorizon::Phase),
        "long-term" => Ok(MemoryHorizon::LongTerm),
        other => Err(AmbraError::Database(format!(
            "Unknown memory horizon '{other}'"
        ))),
    }
}

pub(crate) fn memory_status_to_str(s: MemoryStatus) -> &'static str {
    match s {
        MemoryStatus::Active => "active",
        MemoryStatus::Superseded => "superseded",
        MemoryStatus::Expired => "expired",
        MemoryStatus::Forgotten => "forgotten",
    }
}

pub(crate) fn str_to_memory_status(s: &str) -> Result<MemoryStatus, AmbraError> {
    match s {
        "active" => Ok(MemoryStatus::Active),
        "superseded" => Ok(MemoryStatus::Superseded),
        "expired" => Ok(MemoryStatus::Expired),
        "forgotten" => Ok(MemoryStatus::Forgotten),
        other => Err(AmbraError::Database(format!(
            "Unknown memory status '{other}'"
        ))),
    }
}

pub(crate) fn candidate_status_to_str(s: CandidateStatus) -> &'static str {
    match s {
        CandidateStatus::Pending => "pending",
        CandidateStatus::Promoted => "promoted",
        CandidateStatus::Rejected => "rejected",
    }
}

pub(crate) fn str_to_candidate_status(s: &str) -> Result<CandidateStatus, AmbraError> {
    match s {
        "pending" => Ok(CandidateStatus::Pending),
        "promoted" => Ok(CandidateStatus::Promoted),
        "rejected" => Ok(CandidateStatus::Rejected),
        other => Err(AmbraError::Database(format!(
            "Unknown candidate status '{other}'"
        ))),
    }
}

pub(crate) fn relation_mode_to_str(m: RelationMode) -> &'static str {
    match m {
        RelationMode::Twin => "twin",
        RelationMode::Companion => "companion",
        RelationMode::Intimate => "intimate",
    }
}

pub(crate) fn str_to_relation_mode(s: &str) -> Result<RelationMode, AmbraError> {
    match s {
        "twin" => Ok(RelationMode::Twin),
        "companion" => Ok(RelationMode::Companion),
        "intimate" => Ok(RelationMode::Intimate),
        other => Err(AmbraError::Database(format!(
            "Unknown relation_mode '{other}'"
        ))),
    }
}

pub(crate) fn open_loop_status_to_str(s: OpenLoopStatus) -> &'static str {
    match s {
        OpenLoopStatus::Open => "open",
        OpenLoopStatus::FollowedUp => "followed_up",
        OpenLoopStatus::Resolved => "resolved",
        OpenLoopStatus::Expired => "expired",
    }
}

pub(crate) fn str_to_open_loop_status(s: &str) -> Result<OpenLoopStatus, AmbraError> {
    match s {
        "open" => Ok(OpenLoopStatus::Open),
        "followed_up" => Ok(OpenLoopStatus::FollowedUp),
        "resolved" => Ok(OpenLoopStatus::Resolved),
        "expired" => Ok(OpenLoopStatus::Expired),
        other => Err(AmbraError::Database(format!(
            "Unknown open_loop status '{other}'"
        ))),
    }
}

pub(crate) fn chat_session_mode_to_str(m: ChatSessionMode) -> &'static str {
    match m {
        ChatSessionMode::Companion => "companion",
        ChatSessionMode::Roundtable => "roundtable",
        ChatSessionMode::Proactive => "proactive",
    }
}

pub(crate) fn str_to_chat_session_mode(s: &str) -> Result<ChatSessionMode, AmbraError> {
    match s {
        "companion" => Ok(ChatSessionMode::Companion),
        "roundtable" => Ok(ChatSessionMode::Roundtable),
        "proactive" => Ok(ChatSessionMode::Proactive),
        other => Err(AmbraError::Database(format!(
            "Unknown chat_session mode '{other}'"
        ))),
    }
}

pub(crate) fn message_origin_to_str(o: MessageOrigin) -> &'static str {
    match o {
        MessageOrigin::Dialogue => "dialogue",
        MessageOrigin::Roundtable => "roundtable",
        MessageOrigin::Proactive => "proactive",
    }
}

pub(crate) fn str_to_message_origin(s: &str) -> Result<MessageOrigin, AmbraError> {
    match s {
        "dialogue" => Ok(MessageOrigin::Dialogue),
        "roundtable" => Ok(MessageOrigin::Roundtable),
        "proactive" => Ok(MessageOrigin::Proactive),
        other => Err(AmbraError::Database(format!(
            "Unknown message origin '{other}'"
        ))),
    }
}

pub(crate) fn screen_analysis_mode_to_str(m: ScreenAnalysisMode) -> &'static str {
    match m {
        ScreenAnalysisMode::VlmGrid => "vlm-grid",
        ScreenAnalysisMode::L0TextFallback => "l0-text-fallback",
    }
}

pub(crate) fn str_to_screen_analysis_mode(s: &str) -> Result<ScreenAnalysisMode, AmbraError> {
    match s {
        "vlm-grid" => Ok(ScreenAnalysisMode::VlmGrid),
        "l0-text-fallback" => Ok(ScreenAnalysisMode::L0TextFallback),
        other => Err(AmbraError::Database(format!(
            "Unknown analysis_mode '{other}'"
        ))),
    }
}

pub(crate) fn budget_bucket_to_str(b: BudgetBucket) -> &'static str {
    match b {
        BudgetBucket::ScreenVlm => "screen_vlm",
        BudgetBucket::Proactive => "proactive",
        BudgetBucket::Rumination => "rumination",
        BudgetBucket::Embedding => "embedding",
    }
}

pub(crate) fn parse_json_vec(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}
