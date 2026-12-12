use serde::{Deserialize, Serialize};

use crate::config::{RelationMode, ScreenStorageMode};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SearchMode {
    Hybrid,
    Fts,
    Vector,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MatchSource {
    Hybrid,
    Fts,
    Vector,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PersonaDimension {
    #[serde(rename = "01-profile-relations")]
    ProfileRelations,
    #[serde(rename = "02-life-episodes")]
    LifeEpisodes,
    #[serde(rename = "03-principles-lessons")]
    PrinciplesLessons,
    #[serde(rename = "04-ideas-questions")]
    IdeasQuestions,
    #[serde(rename = "05-psychology-patterns")]
    PsychologyPatterns,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum MemoryRole {
    #[serde(rename = "self")]
    SelfRole,
    #[serde(rename = "shared-bond")]
    SharedBond,
    #[serde(rename = "promise")]
    Promise,
    #[serde(rename = "boundary")]
    Boundary,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum MemoryHorizon {
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "phase")]
    Phase,
    #[serde(rename = "long-term")]
    LongTerm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MemoryStatus {
    Active,
    Superseded,
    Expired,
    Forgotten,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CandidateStatus {
    Pending,
    Promoted,
    Rejected,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OpenLoopStatus {
    Open,
    FollowedUp,
    Resolved,
    Expired,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChatSessionMode {
    Companion,
    Roundtable,
    Proactive,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChatSendMode {
    Auto,
    Roundtable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MessageOrigin {
    Dialogue,
    Roundtable,
    Proactive,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TurnPhase {
    Thinking,
    Roundtable,
    Reply,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum InnerMindRoleId {
    #[serde(rename = "experience-memory")]
    ExperienceMemory,
    #[serde(rename = "psychological-reflection")]
    PsychologicalReflection,
    #[serde(rename = "project-knowledge")]
    ProjectKnowledge,
    #[serde(rename = "blind-spot-scrutiny")]
    BlindSpotScrutiny,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScreenSenseRunState {
    Off,
    Active,
    Paused,
    Afk,
    PrivacyBlocked,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ScreenAnalysisMode {
    #[serde(rename = "vlm-grid")]
    VlmGrid,
    #[serde(rename = "l0-text-fallback")]
    L0TextFallback,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BudgetBucket {
    ScreenVlm,
    Proactive,
    Rumination,
    Embedding,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultInfo {
    pub vault_id: String,
    pub root_path: String,
    pub name: String,
    pub doc_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<VaultNode>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mtime_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BacklinkHit {
    pub source_path: String,
    pub source_title: String,
    pub target_raw: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutlinkRef {
    pub target_raw: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DocumentDetail {
    pub path: String,
    pub title: String,
    pub content: String,
    pub frontmatter: serde_json::Value,
    pub tags: Vec<String>,
    pub ai_excluded: bool,
    pub word_count: usize,
    pub mtime_ms: i64,
    pub backlinks: Vec<BacklinkHit>,
    pub outlinks: Vec<OutlinkRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WriteReceipt {
    pub path: String,
    pub content_hash: String,
    pub word_count: usize,
    pub mtime_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RenameReceipt {
    pub old_path: String,
    pub new_path: String,
    pub updated_files: Vec<String>,
    pub updated_link_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentReceipt {
    pub rel_path: String,
    pub markdown_link: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub doc_path: String,
    pub title: String,
    pub heading: String,
    pub snippet: String,
    pub score: f64,
    pub match_source: MatchSource,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub degree: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
    pub resolved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultGraphDto {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportLegacyReceipt {
    pub imported_docs: usize,
    pub extracted_candidates: usize,
    pub skipped_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PersonaMemoryDto {
    pub id: String,
    pub dimension: PersonaDimension,
    pub memory_role: MemoryRole,
    pub title: String,
    pub content: String,
    pub horizon: MemoryHorizon,
    pub status: MemoryStatus,
    pub confidence: f64,
    pub weight: f64,
    pub salience: f64,
    pub recall_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_recalled_at: Option<String>,
    pub valid_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid_at: Option<String>,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expired_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evolution_prev_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evolution_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
    pub source_refs: Vec<String>,
    pub tags: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCandidateDto {
    pub id: String,
    pub dimension: PersonaDimension,
    pub memory_role: MemoryRole,
    pub title: String,
    pub content: String,
    pub horizon: MemoryHorizon,
    pub confidence: f64,
    pub salience: f64,
    pub source_refs: Vec<String>,
    pub status: CandidateStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub promoted_memory_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct CandidateEdits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dimension: Option<PersonaDimension>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_role: Option<MemoryRole>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub horizon: Option<MemoryHorizon>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CoreMemoryBlockDto {
    pub slot: String,
    pub content: String,
    pub max_chars: usize,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MentalModelDto {
    pub blocks: Vec<CoreMemoryBlockDto>,
    pub markdown: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportOverviewReceipt {
    pub exported_path: String,
}

fn default_growth_score() -> f64 {
    10.0
}

fn default_pet_affinity() -> u32 {
    14
}

fn default_relationship_stage() -> String {
    "初识".to_string()
}

pub fn compute_relationship_stage(familiarity: f64, trust: f64) -> &'static str {
    let composite = familiarity * 0.55 + trust * 0.45;
    if composite >= 75.0 {
        "深度信赖"
    } else if composite >= 45.0 {
        "默契"
    } else if composite >= 20.0 {
        "熟稔"
    } else {
        "初识"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RelationshipProfileDto {
    pub user_nickname: String,
    pub companion_name: String,
    pub shared_inside_jokes: String,
    pub anniversaries: String,
    pub intimate_boundary_ack: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CompanionStateDto {
    pub relation_mode: RelationMode,
    pub mood_valence: f64,
    pub mood_arousal: f64,
    pub mood_label: String,
    pub mood_reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_user_interaction_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_proactive_at: Option<String>,
    pub today_proactive_count: u32,
    #[serde(default = "default_growth_score")]
    pub familiarity_score: f64,
    #[serde(default = "default_growth_score")]
    pub trust_score: f64,
    #[serde(default = "default_pet_affinity")]
    pub pet_affinity: u32,
    #[serde(default = "default_relationship_stage")]
    pub relationship_stage: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenLoopDto {
    pub id: String,
    pub topic: String,
    pub detail: String,
    pub emotional_weight: f64,
    pub due_after: String,
    pub expires_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<String>,
    pub status: OpenLoopStatus,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSessionDto {
    pub id: String,
    pub title: String,
    pub mode: ChatSessionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_summary: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageDto {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub bubbles: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inner_thought: Option<String>,
    pub citations: Vec<String>,
    pub origin: MessageOrigin,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendMessageReceipt {
    pub turn_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickCaptureReceipt {
    pub path: String,
    pub saved_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TurnDeltaPayload {
    pub turn_id: String,
    pub delta: String,
    pub phase: TurnPhase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<InnerMindRoleId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssistantTurnPayload {
    pub turn_id: String,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inner_thought: Option<String>,
    pub bubbles: Vec<String>,
    pub mood_label: String,
    pub mood_valence: f64,
    pub mood_arousal: f64,
    pub citations: Vec<String>,
    pub new_open_loops: Vec<OpenLoopDto>,
    pub used_fast_path: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TurnErrorDetail {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TurnErrorPayload {
    pub turn_id: String,
    pub session_id: String,
    pub error: TurnErrorDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TurnCancelledPayload {
    pub turn_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProactiveMessagePayload {
    pub session_id: String,
    pub message: ChatMessageDto,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCacheStatsDto {
    pub bytes_used: u64,
    pub file_count: usize,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetStatusDto {
    pub date: String,
    pub bucket: BudgetBucket,
    pub calls_used: u32,
    pub limit: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScreenSenseStatusDto {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_until: Option<String>,
    pub state: ScreenSenseRunState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_app: Option<String>,
    pub cache_stats: ScreenCacheStatsDto,
    pub budget: BudgetStatusDto,
    pub storage_mode: ScreenStorageMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScreenActivityBlockDto {
    pub id: String,
    pub date: String,
    pub start_at: String,
    pub end_at: String,
    pub duration_sec: u32,
    pub category: String,
    pub topic: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_doc_path: Option<String>,
    pub focus_score: u8,
    pub stuck_signal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stuck_hint: Option<String>,
    pub apps: Vec<String>,
    pub keywords: Vec<String>,
    pub analysis_mode: ScreenAnalysisMode,
    pub merged_batches: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DailyDraftReceipt {
    pub markdown: String,
    pub suggested_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiTestConnectionReceipt {
    pub ok: bool,
    pub latency_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModelInfo {
    pub name: String,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OllamaDetectReceipt {
    pub running: bool,
    pub models: Vec<OllamaModelInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BridgeConnectionInfo {
    pub running: bool,
    pub endpoint: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BridgeTokenReceipt {
    pub endpoint: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultIndexUpdatedPayload {
    pub changed_paths: Vec<String>,
    pub removed_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCandidatesUpdatedPayload {
    pub pending_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppHealthDto {
    pub version: String,
    pub is_portable: bool,
    pub has_active_vault: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_vault_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AmbraError;

    #[test]
    fn dtos_serialize_in_camel_case() {
        let info = VaultInfo {
            vault_id: "0123456789abcdef".to_string(),
            root_path: "D:\\Vault".to_string(),
            name: "MyVault".to_string(),
            doc_count: 12,
        };
        let v = serde_json::to_value(&info).unwrap();
        assert_eq!(v["vaultId"], "0123456789abcdef");
        assert_eq!(v["rootPath"], "D:\\Vault");
        assert_eq!(v["docCount"], 12);
        assert!(v.get("vault_id").is_none());

        let turn = AssistantTurnPayload {
            turn_id: "turn_1".to_string(),
            session_id: "sess_1".to_string(),
            inner_thought: Some("thinking".to_string()),
            bubbles: vec!["hi".to_string()],
            mood_label: "calm".to_string(),
            mood_valence: 0.15,
            mood_arousal: 0.25,
            citations: vec![],
            new_open_loops: vec![],
            used_fast_path: true,
        };
        let tv = serde_json::to_value(&turn).unwrap();
        assert_eq!(tv["turnId"], "turn_1");
        assert_eq!(tv["sessionId"], "sess_1");
        assert_eq!(tv["innerThought"], "thinking");
        assert_eq!(tv["usedFastPath"], true);
    }

    #[test]
    fn error_serializes_with_code_and_message() {
        let err = AmbraError::PathSecurityViolation("bad path".to_string());
        let val = serde_json::to_value(&err).unwrap();
        assert_eq!(val["code"], "PathSecurityViolation");
        assert_eq!(val["message"], "bad path");
    }
}
