use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::Ordering;

use ambra_core::dto::{
    AttachmentReceipt, DocumentDetail, ImportLegacyReceipt, RenameReceipt, SearchHit, SearchMode,
    VaultGraphDto, VaultIndexUpdatedPayload, VaultInfo, VaultNode, WriteReceipt,
};
use ambra_core::{AiProviderKind, AmbraError};
use ambra_db::vec::{current_embedding_dim, vector_table_exists, VEC_DOC_CHUNKS};
use ambra_memory::import_legacy_vault;
use ambra_vault::parse_document;
use base64::Engine as _;
use tauri::{AppHandle, Emitter, State};

use crate::secrets::slot_secret_account;
use crate::state::{parsed_to_upsert_input, AppState};

#[tauri::command]
pub async fn vault_open_or_create(
    state: State<'_, AppState>,
    app: AppHandle,
    path: String,
    create_if_missing: bool,
) -> Result<VaultInfo, AmbraError> {
    state
        .open_vault_runtime(Path::new(&path), create_if_missing, Some(&app))
        .await
}

#[tauri::command]
pub async fn vault_get_tree(state: State<'_, AppState>) -> Result<Vec<VaultNode>, AmbraError> {
    state.vault_get_tree().await
}

#[tauri::command]
pub async fn vault_read_doc(
    state: State<'_, AppState>,
    path: String,
) -> Result<DocumentDetail, AmbraError> {
    state.vault_read_doc(&path).await
}

#[tauri::command]
pub async fn vault_write_doc(
    state: State<'_, AppState>,
    app: AppHandle,
    path: String,
    content: String,
) -> Result<WriteReceipt, AmbraError> {
    state.vault_write_doc(path, content, Some(&app)).await
}

#[tauri::command]
pub async fn vault_create_doc(
    state: State<'_, AppState>,
    app: AppHandle,
    path: String,
    initial_content: Option<String>,
) -> Result<WriteReceipt, AmbraError> {
    state
        .vault_create_doc(path, initial_content, Some(&app))
        .await
}

#[tauri::command]
pub async fn vault_delete_doc(
    state: State<'_, AppState>,
    app: AppHandle,
    path: String,
) -> Result<(), AmbraError> {
    state.vault_delete_doc(path, Some(&app)).await
}

#[tauri::command]
pub async fn vault_rename_doc(
    state: State<'_, AppState>,
    app: AppHandle,
    old_path: String,
    new_path: String,
    update_backlinks: bool,
) -> Result<RenameReceipt, AmbraError> {
    state
        .vault_rename_doc(old_path, new_path, update_backlinks, Some(&app))
        .await
}

#[tauri::command]
pub async fn vault_create_folder(
    state: State<'_, AppState>,
    app: AppHandle,
    path: String,
) -> Result<String, AmbraError> {
    state.vault_create_folder(path, Some(&app)).await
}

#[tauri::command]
pub async fn vault_rename_folder(
    state: State<'_, AppState>,
    app: AppHandle,
    old_path: String,
    new_path: String,
    update_backlinks: Option<bool>,
) -> Result<RenameReceipt, AmbraError> {
    state
        .vault_rename_folder(
            old_path,
            new_path,
            update_backlinks.unwrap_or(true),
            Some(&app),
        )
        .await
}

#[tauri::command]
pub async fn vault_save_attachment(
    state: State<'_, AppState>,
    doc_path: String,
    file_name: String,
    bytes_base64: String,
) -> Result<AttachmentReceipt, AmbraError> {
    state
        .vault_save_attachment(&doc_path, &file_name, &bytes_base64)
        .await
}

#[tauri::command]
pub async fn vault_search_hybrid(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
    mode: Option<SearchMode>,
) -> Result<Vec<SearchHit>, AmbraError> {
    state.vault_search_hybrid(query, limit, mode).await
}

#[tauri::command]
pub async fn vault_get_graph(
    state: State<'_, AppState>,
    center_path: Option<String>,
    depth: Option<u8>,
) -> Result<VaultGraphDto, AmbraError> {
    state.vault_get_graph(center_path, depth).await
}

#[tauri::command]
pub async fn editor_set_active_doc(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<(), AmbraError> {
    state.set_active_doc(path).await
}

#[tauri::command]
pub async fn vault_import_legacy(
    state: State<'_, AppState>,
    app: AppHandle,
    source_path: String,
) -> Result<ImportLegacyReceipt, AmbraError> {
    state.vault_import_legacy(source_path, Some(&app)).await
}

impl AppState {
    pub async fn vault_get_tree(&self) -> Result<Vec<VaultNode>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        runtime.vault.list_tree()
    }

    pub async fn vault_read_doc(&self, rel_path: &str) -> Result<DocumentDetail, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let (content, mtime_ms) = runtime.vault.read_raw(rel_path)?;
        let normalized_key = normalize_rel_path(rel_path);

        if let Some(record) = runtime
            .db
            .vault()
            .get_document_detail(normalized_key.clone())
            .await?
        {
            return Ok(DocumentDetail {
                path: record.path,
                title: record.title,
                content,
                frontmatter: record.frontmatter,
                tags: record.tags,
                ai_excluded: record.ai_excluded,
                word_count: record.word_count,
                mtime_ms,
                backlinks: record.backlinks,
                outlinks: record.outlinks,
            });
        }

        let all_paths = runtime.vault.list_markdown_paths()?;
        let parsed = parse_document(&normalized_key, &content, mtime_ms, &all_paths);
        let frontmatter = serde_json::from_str(&parsed.frontmatter_json)
            .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
        let outlinks = parsed
            .links
            .iter()
            .map(|l| ambra_core::dto::OutlinkRef {
                target_raw: l.target_raw.clone(),
                target_path: l.target_path.clone(),
                alias: l.alias.clone(),
            })
            .collect();

        Ok(DocumentDetail {
            path: parsed.path,
            title: parsed.title,
            content,
            frontmatter,
            tags: parsed.tags,
            ai_excluded: parsed.ai_excluded,
            word_count: parsed.word_count,
            mtime_ms,
            backlinks: Vec::new(),
            outlinks,
        })
    }

    pub async fn vault_write_doc(
        &self,
        path: String,
        content: String,
        app_handle: Option<&AppHandle>,
    ) -> Result<WriteReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let receipt = runtime.vault.write_atomic(&path, &content)?;
        let all_paths = runtime.vault.list_markdown_paths()?;
        let parsed = parse_document(&receipt.path, &content, receipt.mtime_ms, &all_paths);
        let doc_path = parsed.path.clone();
        let ai_excluded = parsed.ai_excluded;

        runtime
            .db
            .vault()
            .upsert_document(parsed_to_upsert_input(parsed))
            .await?;

        {
            let active = self.active_doc_path.read().await;
            let normalized_input = normalize_rel_path(&path);
            let normalized_doc = normalize_rel_path(&doc_path);
            if active.as_deref() == Some(normalized_doc.as_str())
                || active.as_deref() == Some(normalized_input.as_str())
                || active.as_deref() == Some(path.as_str())
            {
                self.active_doc_ai_excluded
                    .store(ai_excluded, Ordering::Relaxed);
            }
        }

        if let Some(handle) = app_handle {
            self.set_app_handle(handle);
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths: vec![doc_path],
                    removed_paths: Vec::new(),
                },
            );
        }

        self.spawn_background_embedding(&runtime.db);
        Ok(receipt)
    }

    pub async fn vault_create_doc(
        &self,
        path: String,
        initial_content: Option<String>,
        app_handle: Option<&AppHandle>,
    ) -> Result<WriteReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let receipt = runtime
            .vault
            .create_doc(&path, initial_content.as_deref())?;
        let (content, mtime_ms) = runtime.vault.read_raw(&receipt.path)?;
        let all_paths = runtime.vault.list_markdown_paths()?;
        let parsed = parse_document(&receipt.path, &content, mtime_ms, &all_paths);
        let doc_path = parsed.path.clone();

        runtime
            .db
            .vault()
            .upsert_document(parsed_to_upsert_input(parsed))
            .await?;

        if let Some(stem) = Path::new(&doc_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
        {
            let _ = runtime
                .db
                .vault()
                .update_doc_links_for_target(stem.to_string(), doc_path.clone())
                .await;
        }

        if let Some(handle) = app_handle {
            self.set_app_handle(handle);
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths: vec![doc_path],
                    removed_paths: Vec::new(),
                },
            );
        }

        self.spawn_background_embedding(&runtime.db);
        Ok(receipt)
    }

    pub async fn vault_delete_doc(
        &self,
        path: String,
        app_handle: Option<&AppHandle>,
    ) -> Result<(), AmbraError> {
        let runtime = self.require_active_vault().await?;
        let normalized = normalize_rel_path(&path);
        runtime.vault.delete_to_trash(&path)?;
        runtime
            .db
            .vault()
            .delete_document(normalized.clone())
            .await?;

        {
            let mut active = self.active_doc_path.write().await;
            if active.as_deref() == Some(normalized.as_str())
                || active.as_deref() == Some(path.as_str())
            {
                *active = None;
                self.active_doc_ai_excluded.store(false, Ordering::Relaxed);
            }
        }

        if let Some(handle) = app_handle {
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths: Vec::new(),
                    removed_paths: vec![normalized],
                },
            );
        }

        Ok(())
    }

    pub async fn vault_rename_doc(
        &self,
        old_path: String,
        new_path: String,
        update_backlinks: bool,
        app_handle: Option<&AppHandle>,
    ) -> Result<RenameReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let rewrite =
            runtime
                .vault
                .rename_doc_with_backlinks(&old_path, &new_path, update_backlinks)?;

        let all_paths = runtime.vault.list_markdown_paths()?;
        let norm_old = rewrite.receipt.old_path.clone();
        let norm_new = rewrite.receipt.new_path.clone();

        let (new_content, new_mtime) = runtime.vault.read_raw(&norm_new)?;
        let parsed_new = parse_document(&norm_new, &new_content, new_mtime, &all_paths);
        let new_title = parsed_new.title.clone();

        if runtime
            .db
            .vault()
            .rename_document_path(norm_old.clone(), norm_new.clone(), Some(new_title))
            .await
            .is_err()
        {
            runtime
                .db
                .vault()
                .upsert_document(parsed_to_upsert_input(parsed_new))
                .await?;
        }

        let mut changed_set: HashSet<String> = HashSet::new();
        changed_set.insert(norm_new.clone());

        for (mod_path, mod_content, mod_mtime) in rewrite.modified_contents {
            let parsed = parse_document(&mod_path, &mod_content, mod_mtime, &all_paths);
            changed_set.insert(parsed.path.clone());
            runtime
                .db
                .vault()
                .upsert_document(parsed_to_upsert_input(parsed))
                .await?;
        }

        {
            let mut active = self.active_doc_path.write().await;
            if active.as_deref() == Some(norm_old.as_str())
                || active.as_deref() == Some(old_path.as_str())
            {
                *active = Some(norm_new.clone());
            }
        }

        if let Some(handle) = app_handle {
            self.set_app_handle(handle);
            let mut changed_paths: Vec<String> = changed_set.into_iter().collect();
            changed_paths.sort();
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths,
                    removed_paths: vec![norm_old],
                },
            );
        }

        self.spawn_background_embedding(&runtime.db);
        Ok(rewrite.receipt)
    }

    pub async fn vault_create_folder(
        &self,
        rel_path: String,
        app_handle: Option<&AppHandle>,
    ) -> Result<String, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let created = runtime.vault.create_folder(&rel_path)?;
        if let Some(handle) = app_handle {
            self.set_app_handle(handle);
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths: Vec::new(),
                    removed_paths: Vec::new(),
                },
            );
        }
        Ok(created)
    }

    pub async fn vault_rename_folder(
        &self,
        old_path: String,
        new_path: String,
        update_backlinks: bool,
        app_handle: Option<&AppHandle>,
    ) -> Result<RenameReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let (rewrite, moved_docs) =
            runtime
                .vault
                .rename_folder_with_backlinks(&old_path, &new_path, update_backlinks)?;
        let all_paths = runtime.vault.list_markdown_paths()?;

        let mut changed_set: HashSet<String> = HashSet::new();
        let mut removed_paths: Vec<String> = Vec::new();
        for (old_doc, new_doc) in &moved_docs {
            removed_paths.push(old_doc.clone());
            changed_set.insert(new_doc.clone());
            if let Ok((content, mtime)) = runtime.vault.read_raw(new_doc) {
                let parsed = parse_document(new_doc, &content, mtime, &all_paths);
                let title = parsed.title.clone();
                if runtime
                    .db
                    .vault()
                    .rename_document_path(old_doc.clone(), new_doc.clone(), Some(title))
                    .await
                    .is_err()
                {
                    let _ = runtime
                        .db
                        .vault()
                        .upsert_document(parsed_to_upsert_input(parsed))
                        .await;
                }
            }
        }
        for (mod_path, mod_content, mod_mtime) in rewrite.modified_contents {
            let parsed = parse_document(&mod_path, &mod_content, mod_mtime, &all_paths);
            changed_set.insert(parsed.path.clone());
            runtime
                .db
                .vault()
                .upsert_document(parsed_to_upsert_input(parsed))
                .await?;
        }

        {
            let mut active = self.active_doc_path.write().await;
            if let Some(curr) = active.clone() {
                if let Some((_, next_doc)) = moved_docs.iter().find(|(o, _)| o == &curr) {
                    *active = Some(next_doc.clone());
                }
            }
        }

        if let Some(handle) = app_handle {
            self.set_app_handle(handle);
            let mut changed_paths: Vec<String> = changed_set.into_iter().collect();
            changed_paths.sort();
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths,
                    removed_paths,
                },
            );
        }

        self.spawn_background_embedding(&runtime.db);
        Ok(rewrite.receipt)
    }

    pub async fn vault_save_attachment(
        &self,
        doc_path: &str,
        file_name: &str,
        bytes_base64: &str,
    ) -> Result<AttachmentReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let trimmed = bytes_base64.trim();
        let encoded = trimmed
            .split_once(";base64,")
            .map(|(_, data)| data)
            .unwrap_or(trimmed);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|e| {
                AmbraError::Validation(format!("Invalid base64 attachment payload: {e}"))
            })?;

        runtime.vault.save_attachment(doc_path, file_name, &bytes)
    }

    pub async fn vault_search_hybrid(
        &self,
        query: String,
        limit: Option<usize>,
        mode: Option<SearchMode>,
    ) -> Result<Vec<SearchHit>, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let limit = limit.unwrap_or(20).clamp(1, 100);
        let requested_mode = mode.unwrap_or(SearchMode::Hybrid);

        if requested_mode == SearchMode::Fts {
            return runtime
                .db
                .vault()
                .search_chunks(query, None, limit, SearchMode::Fts, false)
                .await;
        }

        let config = self.get_config().await;
        let embedding_slot = &config.ai_slots.embedding;
        let vec_ready = runtime
            .db
            .read(|conn| {
                let exists = vector_table_exists(conn, VEC_DOC_CHUNKS)?;
                let dim = current_embedding_dim(conn)?;
                Ok(exists && dim.is_some())
            })
            .await?;

        if embedding_slot.enabled
            && embedding_slot.provider != AiProviderKind::Disabled
            && !embedding_slot.model.trim().is_empty()
            && vec_ready
        {
            let api_key = slot_secret_account("embedding")
                .ok()
                .and_then(|acc| self.secret_store.get_secret(&acc).ok().flatten());

            if let Ok(mut vectors) = self
                .ai_client
                .embed(embedding_slot, api_key.as_deref(), vec![query.clone()])
                .await
            {
                if let Some(query_vec) = vectors.pop() {
                    if !query_vec.is_empty() {
                        if let Ok(hits) = runtime
                            .db
                            .vault()
                            .search_chunks(
                                query.clone(),
                                Some(query_vec),
                                limit,
                                requested_mode,
                                false,
                            )
                            .await
                        {
                            return Ok(hits);
                        }
                    }
                }
            }
        }

        runtime
            .db
            .vault()
            .search_chunks(query, None, limit, SearchMode::Fts, false)
            .await
    }

    pub async fn vault_get_graph(
        &self,
        center_path: Option<String>,
        depth: Option<u8>,
    ) -> Result<VaultGraphDto, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let normalized_center = center_path.map(|p| normalize_rel_path(&p));
        runtime
            .db
            .vault()
            .get_graph(normalized_center, depth.unwrap_or(2))
            .await
    }

    pub async fn set_active_doc(&self, path: Option<String>) -> Result<(), AmbraError> {
        match path {
            Some(raw_path) => {
                let runtime = self.require_active_vault().await?;
                let norm = normalize_rel_path(&raw_path);
                let ai_excluded = match runtime.db.vault().get_document_detail(norm.clone()).await?
                {
                    Some(record) => record.ai_excluded,
                    None => {
                        if let Ok((content, mtime_ms)) = runtime.vault.read_raw(&raw_path) {
                            let all_paths = runtime.vault.list_markdown_paths().unwrap_or_default();
                            parse_document(&norm, &content, mtime_ms, &all_paths).ai_excluded
                        } else {
                            false
                        }
                    }
                };
                *self.active_doc_path.write().await = Some(norm);
                self.active_doc_ai_excluded
                    .store(ai_excluded, Ordering::Relaxed);
                Ok(())
            }
            None => {
                *self.active_doc_path.write().await = None;
                self.active_doc_ai_excluded.store(false, Ordering::Relaxed);
                Ok(())
            }
        }
    }

    pub async fn vault_import_legacy(
        &self,
        source_path: String,
        app_handle: Option<&AppHandle>,
    ) -> Result<ImportLegacyReceipt, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let config = self.get_config().await;

        let selected_slot = if config.ai_slots.background.enabled
            && config.ai_slots.background.provider != AiProviderKind::Disabled
            && !config.ai_slots.background.model.trim().is_empty()
        {
            Some(("background", config.ai_slots.background))
        } else if config.ai_slots.chat.enabled
            && config.ai_slots.chat.provider != AiProviderKind::Disabled
            && !config.ai_slots.chat.model.trim().is_empty()
        {
            Some(("chat", config.ai_slots.chat))
        } else {
            None
        };

        let slot_secret = selected_slot.as_ref().and_then(|(slot_name, _)| {
            slot_secret_account(slot_name)
                .ok()
                .and_then(|acc| self.secret_store.get_secret(&acc).ok().flatten())
        });

        let ai_ctx = selected_slot
            .as_ref()
            .map(|(_, slot)| (self.ai_client.as_ref(), slot, slot_secret.as_deref()));

        let receipt =
            import_legacy_vault(Path::new(&source_path), &runtime.vault, &runtime.db, ai_ctx)
                .await?;

        if let Some(handle) = app_handle {
            self.set_app_handle(handle);
            if receipt.imported_docs > 0 {
                let changed_paths: Vec<String> = runtime
                    .vault
                    .list_markdown_paths()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| p.starts_with("Imported/"))
                    .collect();
                let _ = handle.emit(
                    "vault:index-updated",
                    VaultIndexUpdatedPayload {
                        changed_paths,
                        removed_paths: Vec::new(),
                    },
                );
            }
            self.emit_candidates_updated(&runtime.db, Some(handle))
                .await;
        }

        if receipt.imported_docs > 0 {
            self.spawn_background_embedding(&runtime.db);
        }

        Ok(receipt)
    }
}

fn normalize_rel_path(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    replaced.strip_prefix("./").unwrap_or(&replaced).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::AppPaths;
    use std::sync::Arc;
    use tempfile::tempdir;

    use crate::secrets::MemoryKeyringStore;

    #[tokio::test]
    async fn vault_write_doc_refreshes_active_doc_ai_excluded_immediately() {
        let tmp = tempdir().unwrap();
        let exe_dir = tmp.path().join("bin");
        let app_data = tmp.path().join("AppData");
        let local_app_data = tmp.path().join("LocalAppData");
        std::fs::create_dir_all(&exe_dir).unwrap();
        let paths = AppPaths::resolve(&exe_dir, &app_data, &local_app_data);
        let state = AppState::load_or_init_with(
            paths,
            Arc::new(MockAiClient::new()),
            Arc::new(MemoryKeyringStore::new()),
        )
        .unwrap();

        let vault_dir = tmp.path().join("Vault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        state
            .vault_create_doc(
                "notes/ActiveNote.md".to_string(),
                Some("# Active Note\n\nNormal content".to_string()),
                None,
            )
            .await
            .unwrap();
        state
            .set_active_doc(Some("./notes\\ActiveNote.md".to_string()))
            .await
            .unwrap();
        assert!(!state.active_doc_ai_excluded.load(Ordering::Relaxed));

        state
            .vault_write_doc(
                "notes/ActiveNote.md".to_string(),
                "---\nai_processing: false\n---\nPrivate content".to_string(),
                None,
            )
            .await
            .unwrap();
        assert!(state.active_doc_ai_excluded.load(Ordering::Relaxed));

        state
            .vault_write_doc(
                "notes/ActiveNote.md".to_string(),
                "# Active Note\n\nPublic again".to_string(),
                None,
            )
            .await
            .unwrap();
        assert!(!state.active_doc_ai_excluded.load(Ordering::Relaxed));

        state
            .vault_write_doc(
                "notes/Other.md".to_string(),
                "---\nai_processing: false\n---\nOther private".to_string(),
                None,
            )
            .await
            .unwrap();
        assert!(!state.active_doc_ai_excluded.load(Ordering::Relaxed));

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }
}
