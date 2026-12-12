use ambra_core::dto::{
    CandidateEdits, CandidateStatus, ExportOverviewReceipt, MemoryCandidateDto,
    MemoryCandidatesUpdatedPayload, MemoryRole, MemoryStatus, MentalModelDto, PersonaDimension,
    PersonaMemoryDto, VaultIndexUpdatedPayload,
};
use ambra_core::AmbraError;
use ambra_memory::{build_mental_model_dto, export_self_overview_md, ConsolidationPipeline};
use ambra_vault::parse_document;
use tauri::{AppHandle, Emitter, State};

use crate::state::{parsed_to_upsert_input, AppState};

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
}
