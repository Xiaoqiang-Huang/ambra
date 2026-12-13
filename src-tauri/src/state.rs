use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ambra_ai::{
    default_ocr_engine, AiClient, ChatCompletionRequest, ChatCompletionResponse,
    ConnectionTestResult, HttpAiClient, OllamaModelInfo,
};
use ambra_companion::CompanionRuntime;
use ambra_core::config::{compute_vault_id, ScreenStorageMode};
use ambra_core::dto::{
    AppHealthDto, BudgetBucket, BudgetStatusDto, ScreenCacheStatsDto, ScreenSenseRunState,
    ScreenSenseStatusDto, VaultIndexUpdatedPayload, VaultInfo,
};
use ambra_core::{
    validate_cache_isolation, AiProviderKind, AiSlotConfig, AmbraError, AppConfig, AppPaths,
    PrivacyRedactionConfig, PrivacyShield,
};
use ambra_db::repos::vault_repo::{DocChunkInput, DocLinkInput, UpsertDocumentInput};
use ambra_db::DbHandle;
use ambra_vault::{
    parse_document, start_vault_watcher, ParsedVaultDoc, VaultEngine, VaultWatchEvent,
    VaultWatcherHandle,
};
use ambra_vision::{OsScreenSource, OsWindowSource, ScreenSenseEngine, VisionStateService};
use chrono::{DateTime, Duration as ChronoDuration, Local, Utc};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, RwLock};
use tokio::task::AbortHandle;

use crate::secrets::{slot_secret_account, OsKeyringStore, SecretStore};

#[derive(Clone)]
pub struct SharedAiClient(pub Arc<dyn AiClient>);

impl AiClient for SharedAiClient {
    fn complete_chat<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        slot: &'life1 AiSlotConfig,
        api_key: Option<&'life2 str>,
        req: ChatCompletionRequest,
    ) -> Pin<
        Box<dyn Future<Output = Result<ChatCompletionResponse, AmbraError>> + Send + 'async_trait>,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        self.0.complete_chat(slot, api_key, req)
    }

    fn complete_chat_stream<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        slot: &'life1 AiSlotConfig,
        api_key: Option<&'life2 str>,
        req: ChatCompletionRequest,
        on_delta: mpsc::UnboundedSender<String>,
    ) -> Pin<
        Box<dyn Future<Output = Result<ChatCompletionResponse, AmbraError>> + Send + 'async_trait>,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        self.0.complete_chat_stream(slot, api_key, req, on_delta)
    }

    fn embed<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        slot: &'life1 AiSlotConfig,
        api_key: Option<&'life2 str>,
        inputs: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Vec<f32>>, AmbraError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        self.0.embed(slot, api_key, inputs)
    }

    fn test_connection<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        slot: &'life1 AiSlotConfig,
        api_key: Option<&'life2 str>,
    ) -> Pin<Box<dyn Future<Output = ConnectionTestResult> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        self.0.test_connection(slot, api_key)
    }

    fn detect_local_ollama<'life0, 'life1, 'async_trait>(
        &'life0 self,
        base_url: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OllamaModelInfo>, AmbraError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.0.detect_local_ollama(base_url)
    }
}

const MAX_RECENT_VAULTS: usize = 10;
const EMBEDDING_BATCH_SIZE: usize = 32;
const MAX_EMBEDDING_BATCHES_PER_RUN: usize = 32;

const STARTER_WELCOME_MD: &str = r#"---
title: Welcome to Ambra
tags: [ambra, welcome]
---

# Welcome to Ambra (琥珀)

Your local-first knowledge vault and AI companion workspace is ready.

- Create notes or link ideas with `[[wikilinks]]`.
- Mark private notes with `ai_processing: false` in frontmatter or `#private` / `#绝密` to exclude them from AI indexing and screen sense.
"#;

#[derive(Debug)]
pub struct ActiveTurnHandle {
    pub session_id: String,
    pub abort_handle: Option<AbortHandle>,
    pub interjection_tx: Option<mpsc::Sender<String>>,
    pub pi_queue: Option<ambra_pi_agent::PiQueue>,
}

#[derive(Debug, Default)]
pub struct TurnRegistry {
    turns: Mutex<HashMap<String, ActiveTurnHandle>>,
}

impl TurnRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, turn_id: String, handle: ActiveTurnHandle) {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        guard.insert(turn_id, handle);
    }

    pub fn remove(&self, turn_id: &str) -> Option<ActiveTurnHandle> {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        guard.remove(turn_id)
    }

    pub fn interject(&self, turn_id: &str, text: String) -> Result<(), AmbraError> {
        let tx = {
            let guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
            guard
                .get(turn_id)
                .and_then(|h| h.interjection_tx.clone())
                .ok_or_else(|| {
                    AmbraError::Validation(format!(
                        "Active roundtable turn '{turn_id}' not found or does not accept interjections"
                    ))
                })?
        };
        tx.try_send(text).map_err(|e| {
            AmbraError::Validation(format!("Failed to queue interjection for '{turn_id}': {e}"))
        })
    }

    pub fn steer(&self, turn_id: &str, text: String) -> Result<(), AmbraError> {
        let (pi_queue, interjection_tx) = {
            let guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
            let handle = guard.get(turn_id).ok_or_else(|| {
                AmbraError::Validation(format!("Active turn '{turn_id}' not found"))
            })?;
            (handle.pi_queue.clone(), handle.interjection_tx.clone())
        };
        if let Some(queue) = pi_queue {
            queue.steer(text);
            return Ok(());
        }
        if let Some(tx) = interjection_tx {
            return tx.try_send(text).map_err(|e| {
                AmbraError::Validation(format!("Failed to steer turn '{turn_id}': {e}"))
            });
        }
        Err(AmbraError::Validation(format!(
            "Turn '{turn_id}' does not support live steering"
        )))
    }

    pub fn follow_up(&self, turn_id: &str, text: String) -> Result<(), AmbraError> {
        let pi_queue = {
            let guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
            guard
                .get(turn_id)
                .and_then(|h| h.pi_queue.clone())
                .ok_or_else(|| {
                    AmbraError::Validation(format!(
                        "Active Pi Agent turn '{turn_id}' not found for follow-up"
                    ))
                })?
        };
        pi_queue.follow_up(text);
        Ok(())
    }

    pub fn cancel(&self, turn_id: &str) -> bool {
        self.cancel_with_session(turn_id).is_some()
    }

    pub fn cancel_with_session(&self, turn_id: &str) -> Option<String> {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        if let Some(handle) = guard.remove(turn_id) {
            if let Some(abort) = handle.abort_handle {
                abort.abort();
            }
            return Some(handle.session_id);
        }
        None
    }

    pub fn cancel_all(&self) -> usize {
        let mut guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        let count = guard.len();
        for (_, handle) in guard.drain() {
            if let Some(abort) = handle.abort_handle {
                abort.abort();
            }
        }
        count
    }

    pub fn active_count(&self) -> usize {
        let guard = self.turns.lock().expect("TurnRegistry mutex poisoned");
        guard.len()
    }
}

#[derive(Clone)]
pub struct ActiveVaultRuntime {
    pub vault_id: String,
    pub root_path: PathBuf,
    pub db_path: PathBuf,
    pub screen_cache_dir: PathBuf,
    pub db: DbHandle,
    pub vault: VaultEngine,
    pub watcher_handle: Arc<Mutex<Option<VaultWatcherHandle>>>,
    pub watcher_task: Option<AbortHandle>,
    pub scheduler_task: Option<AbortHandle>,
    pub screen_engine:
        Option<Arc<ScreenSenseEngine<OsWindowSource, OsScreenSource, SharedAiClient>>>,
    pub screen_task: Option<AbortHandle>,
}

impl std::fmt::Debug for ActiveVaultRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveVaultRuntime")
            .field("vault_id", &self.vault_id)
            .field("root_path", &self.root_path)
            .field("db_path", &self.db_path)
            .field("screen_cache_dir", &self.screen_cache_dir)
            .field("has_watcher_task", &self.watcher_task.is_some())
            .field("has_scheduler_task", &self.scheduler_task.is_some())
            .field("has_screen_engine", &self.screen_engine.is_some())
            .field("has_screen_task", &self.screen_task.is_some())
            .finish()
    }
}

impl ActiveVaultRuntime {
    pub fn shutdown(&mut self) {
        if let Some(abort) = self.screen_task.take() {
            abort.abort();
        }
        if let Some(abort) = self.scheduler_task.take() {
            abort.abort();
        }
        if let Some(abort) = self.watcher_task.take() {
            abort.abort();
        }
        if let Ok(mut guard) = self.watcher_handle.lock() {
            if let Some(mut handle) = guard.take() {
                handle.shutdown();
            }
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub paths: AppPaths,
    pub config: Arc<RwLock<AppConfig>>,
    pub active_vault: Arc<RwLock<Option<ActiveVaultRuntime>>>,
    pub turn_registry: Arc<TurnRegistry>,
    pub active_doc_path: Arc<RwLock<Option<String>>>,
    pub active_doc_ai_excluded: Arc<AtomicBool>,
    pub screen_paused_until: Arc<RwLock<Option<DateTime<Utc>>>>,
    pub screen_reader: Arc<VisionStateService>,
    pub companion: Arc<CompanionRuntime>,
    pub ai_client: Arc<dyn AiClient>,
    pub privacy_shield: Arc<PrivacyShield>,
    pub privacy_config: Arc<std::sync::RwLock<PrivacyRedactionConfig>>,
    pub secret_store: Arc<dyn SecretStore>,
    pub bridge: Arc<crate::bridge::BridgeRuntime>,
    pub app_handle: Arc<Mutex<Option<AppHandle>>>,
}

impl AppState {
    pub fn load_or_init(paths: AppPaths) -> Result<Self, AmbraError> {
        let config = load_config_from_disk(&paths.config_path)?;
        let privacy_shield = Arc::new(PrivacyShield::new());
        let privacy_config = Arc::new(std::sync::RwLock::new(config.privacy.clone()));
        let ai_client: Arc<dyn AiClient> = Arc::new(HttpAiClient::with_privacy(
            std::time::Duration::from_secs(120),
            privacy_shield.clone(),
            privacy_config.clone(),
            default_ocr_engine(),
        )?);
        let secret_store: Arc<dyn SecretStore> = Arc::new(OsKeyringStore::new());
        Self::load_or_init_full(
            paths,
            config,
            ai_client,
            privacy_shield,
            privacy_config,
            secret_store,
        )
    }

    pub fn load_or_init_with(
        paths: AppPaths,
        ai_client: Arc<dyn AiClient>,
        secret_store: Arc<dyn SecretStore>,
    ) -> Result<Self, AmbraError> {
        let config = load_config_from_disk(&paths.config_path)?;
        let privacy_shield = Arc::new(PrivacyShield::new());
        let privacy_config = Arc::new(std::sync::RwLock::new(config.privacy.clone()));
        Self::load_or_init_full(
            paths,
            config,
            ai_client,
            privacy_shield,
            privacy_config,
            secret_store,
        )
    }

    fn load_or_init_full(
        paths: AppPaths,
        config: AppConfig,
        ai_client: Arc<dyn AiClient>,
        privacy_shield: Arc<PrivacyShield>,
        privacy_config: Arc<std::sync::RwLock<PrivacyRedactionConfig>>,
        secret_store: Arc<dyn SecretStore>,
    ) -> Result<Self, AmbraError> {
        let screen_reader = Arc::new(VisionStateService::default());
        let companion = Arc::new(CompanionRuntime::new(screen_reader.clone()));
        let bridge = Arc::new(crate::bridge::BridgeRuntime::new(
            config.browser_bridge.port,
        ));
        Ok(Self {
            paths,
            config: Arc::new(RwLock::new(config)),
            active_vault: Arc::new(RwLock::new(None)),
            turn_registry: Arc::new(TurnRegistry::new()),
            active_doc_path: Arc::new(RwLock::new(None)),
            active_doc_ai_excluded: Arc::new(AtomicBool::new(false)),
            screen_paused_until: Arc::new(RwLock::new(None)),
            screen_reader,
            companion,
            ai_client,
            privacy_shield,
            privacy_config,
            secret_store,
            bridge,
            app_handle: Arc::new(Mutex::new(None)),
        })
    }

    pub fn set_app_handle(&self, handle: &AppHandle) {
        let mut guard = self
            .app_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(handle.clone());
    }

    pub async fn get_config(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    pub async fn update_config_with_patch(
        &self,
        patch: serde_json::Value,
    ) -> Result<AppConfig, AmbraError> {
        let app_handle = self
            .app_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();

        let (prev_bridge, next) = {
            let mut cfg = self.config.write().await;
            let prev_bridge = cfg.browser_bridge.clone();
            let prev_shortcut = cfg.global_capture_shortcut.clone();
            let prev_launch_on_startup = cfg.launch_on_startup;

            let mut next = cfg.clone();
            next.apply_settings_patch(patch)?;

            if let Some(ref handle) = app_handle {
                if prev_shortcut.trim() != next.global_capture_shortcut.trim() {
                    crate::tray::rebind_global_capture_shortcut(
                        handle,
                        &prev_shortcut,
                        &next.global_capture_shortcut,
                    )
                    .map_err(AmbraError::Validation)?;
                }
                if prev_launch_on_startup != next.launch_on_startup {
                    crate::autostart::sync_current_exe_autostart(next.launch_on_startup)?;
                }
            }

            save_config_to_disk(&self.paths.config_path, &next)?;
            *cfg = next.clone();
            if let Ok(mut pcfg) = self.privacy_config.write() {
                *pcfg = next.privacy.clone();
            }
            (prev_bridge, next)
        };

        if prev_bridge != next.browser_bridge {
            let _ = self.start_or_restart_bridge(None).await;
        }

        Ok(next)
    }

    pub async fn require_active_vault(&self) -> Result<ActiveVaultRuntime, AmbraError> {
        self.active_vault
            .read()
            .await
            .clone()
            .ok_or_else(|| AmbraError::VaultIo("No active vault opened".to_string()))
    }

    pub async fn open_vault_runtime(
        &self,
        vault_root: &Path,
        create_if_missing: bool,
        app_handle: Option<&tauri::AppHandle>,
    ) -> Result<VaultInfo, AmbraError> {
        if let Some(handle) = app_handle {
            self.set_app_handle(handle);
        }

        if create_if_missing {
            if !vault_root.exists() {
                std::fs::create_dir_all(vault_root).map_err(|e| {
                    AmbraError::VaultIo(format!(
                        "Failed to create vault directory '{}': {e}",
                        vault_root.display()
                    ))
                })?;
            } else if !vault_root.is_dir() {
                return Err(AmbraError::VaultIo(format!(
                    "Vault path exists and is not a directory: '{}'",
                    vault_root.display()
                )));
            }
        } else if !vault_root.exists() || !vault_root.is_dir() {
            return Err(AmbraError::VaultIo(format!(
                "Vault directory does not exist: '{}'",
                vault_root.display()
            )));
        }

        let canonical_root = std::fs::canonicalize(vault_root).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to canonicalize vault root '{}': {e}",
                vault_root.display()
            ))
        })?;

        if create_if_missing {
            let is_empty = std::fs::read_dir(&canonical_root)
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(false);
            if is_empty {
                let welcome_path = canonical_root.join("Welcome.md");
                std::fs::write(&welcome_path, STARTER_WELCOME_MD).map_err(|e| {
                    AmbraError::VaultIo(format!(
                        "Failed to write starter Welcome.md '{}': {e}",
                        welcome_path.display()
                    ))
                })?;
            }
        }

        let vault_id = compute_vault_id(&canonical_root);
        let db_path = self.paths.vault_db_path(&vault_id);
        let screen_cache_dir = self.paths.screen_cache_dir(&vault_id);

        validate_cache_isolation(&canonical_root, &screen_cache_dir)?;

        // Atomically tear down previous vault runtime and cancel any active turns.
        self.turn_registry.cancel_all();
        {
            let mut active_doc = self.active_doc_path.write().await;
            *active_doc = None;
            self.active_doc_ai_excluded.store(false, Ordering::Relaxed);
        }
        let previous_runtime = {
            let mut runtime_guard = self.active_vault.write().await;
            runtime_guard.take()
        };
        if let Some(mut prev) = previous_runtime {
            prev.shutdown();
            let _ = prev.db.flush().await;
        }

        let db = DbHandle::open(&db_path)?;
        let vault = VaultEngine::new(canonical_root.clone())?;

        // Initial vault scan/index into DbHandle (skipping unchanged docs via content_hash).
        let all_paths = vault.list_markdown_paths()?;
        let all_path_set: HashSet<&str> = all_paths.iter().map(String::as_str).collect();
        let existing_docs = db.vault().list_documents().await?;
        let mut existing_hashes: HashMap<String, String> =
            HashMap::with_capacity(existing_docs.len());

        for doc in existing_docs {
            if !all_path_set.contains(doc.path.as_str()) {
                db.vault().delete_document(doc.path).await?;
            } else {
                existing_hashes.insert(doc.path, doc.content_hash);
            }
        }

        let mut indexed_changes: Vec<String> = Vec::new();
        for rel_path in &all_paths {
            let (content, mtime_ms) = vault.read_raw(rel_path)?;
            let parsed = parse_document(rel_path, &content, mtime_ms, &all_paths);
            if existing_hashes.get(rel_path) == Some(&parsed.content_hash) {
                continue;
            }
            db.vault()
                .upsert_document(parsed_to_upsert_input(parsed))
                .await?;
            indexed_changes.push(rel_path.clone());
        }

        let doc_count = all_paths.len();

        // Start VaultWatcher background task.
        let (watch_tx, mut watch_rx) = mpsc::unbounded_channel::<VaultWatchEvent>();
        let watcher_handle = start_vault_watcher(canonical_root.clone(), watch_tx)?;

        let watcher_vault = vault.clone();
        let watcher_db = db.clone();
        let watcher_config = self.config.clone();
        let watcher_ai = self.ai_client.clone();
        let watcher_secrets = self.secret_store.clone();
        let watcher_app_handle = app_handle.cloned();

        let watcher_join = tokio::spawn(async move {
            while let Some(event) = watch_rx.recv().await {
                let mut changed_paths = Vec::new();
                let mut removed_paths = Vec::new();

                for removed in event.removed_paths {
                    if matches!(
                        watcher_db.vault().delete_document(removed.clone()).await,
                        Ok(true)
                    ) {
                        removed_paths.push(removed);
                    }
                }

                if !event.changed_paths.is_empty() {
                    if let Ok(current_paths) = watcher_vault.list_markdown_paths() {
                        let existing_hashes: HashMap<String, String> = watcher_db
                            .vault()
                            .list_documents()
                            .await
                            .unwrap_or_default()
                            .into_iter()
                            .map(|d| (d.path, d.content_hash))
                            .collect();
                        for changed in event.changed_paths {
                            let Ok((content, mtime_ms)) = watcher_vault.read_raw(&changed) else {
                                continue;
                            };
                            let parsed =
                                parse_document(&changed, &content, mtime_ms, &current_paths);
                            let doc_path = parsed.path.clone();
                            if existing_hashes.get(&doc_path).map(String::as_str)
                                == Some(parsed.content_hash.as_str())
                            {
                                continue;
                            }
                            if watcher_db
                                .vault()
                                .upsert_document(parsed_to_upsert_input(parsed))
                                .await
                                .is_ok()
                            {
                                changed_paths.push(doc_path);
                            }
                        }
                    }
                }

                if !changed_paths.is_empty() || !removed_paths.is_empty() {
                    let has_changes = !changed_paths.is_empty();
                    if let Some(ref handle) = watcher_app_handle {
                        let _ = handle.emit(
                            "vault:index-updated",
                            VaultIndexUpdatedPayload {
                                changed_paths,
                                removed_paths,
                            },
                        );
                    }
                    if has_changes {
                        spawn_background_embedding_task(
                            watcher_config.clone(),
                            watcher_ai.clone(),
                            watcher_secrets.clone(),
                            watcher_db.clone(),
                            watcher_app_handle.clone(),
                        );
                    }
                }
            }
        });

        let scheduler_task = crate::scheduler::spawn_vault_scheduler(
            db.clone(),
            vault.clone(),
            self.config.clone(),
            self.companion.clone(),
            self.ai_client.clone(),
            self.secret_store.clone(),
            app_handle.cloned(),
        );

        let cfg_snapshot = self.config.read().await.clone();
        let (screen_engine, screen_task) = if cfg_snapshot.screen_sense.enabled
            && cfg_snapshot.screen_sense.consent_version.unwrap_or(0) >= 1
        {
            let engine = Arc::new(ScreenSenseEngine::with_os_sources(
                db.clone(),
                canonical_root.clone(),
                &screen_cache_dir,
                SharedAiClient(self.ai_client.clone()),
                (*self.screen_reader).clone(),
            )?);
            let active_pause =
                (*self.screen_paused_until.read().await).filter(|dt| *dt > Utc::now());
            if active_pause.is_some() {
                engine.set_paused_until(active_pause).await;
            }
            if let Err(err) = engine.sweep_cache(&cfg_snapshot.screen_sense) {
                eprintln!("[Ambra] Startup screen cache sweep warning: {err}");
            }
            let task = crate::scheduler::spawn_screen_sense_loop(
                engine.clone(),
                db.clone(),
                self.ai_client.clone(),
                self.config.clone(),
                self.active_doc_ai_excluded.clone(),
                self.secret_store.clone(),
                app_handle.cloned(),
            );
            (Some(engine), Some(task))
        } else {
            (None, None)
        };

        let runtime = ActiveVaultRuntime {
            vault_id: vault_id.clone(),
            root_path: canonical_root.clone(),
            db_path,
            screen_cache_dir,
            db: db.clone(),
            vault,
            watcher_handle: Arc::new(Mutex::new(Some(watcher_handle))),
            watcher_task: Some(watcher_join.abort_handle()),
            scheduler_task: Some(scheduler_task),
            screen_engine,
            screen_task,
        };

        {
            let mut runtime_guard = self.active_vault.write().await;
            *runtime_guard = Some(runtime);
        }

        let root_str = canonical_root.to_string_lossy().into_owned();
        {
            let mut cfg = self.config.write().await;
            cfg.vault_path = Some(root_str.clone());
            update_recent_vaults(&mut cfg.recent_vaults, &root_str);
            save_config_to_disk(&self.paths.config_path, &cfg)?;
        }

        if let Some(handle) = app_handle {
            // Allow WebView asset protocol to render Vault images/attachments (e.g. Attachments/*.png)
            if let Err(err) = handle
                .asset_protocol_scope()
                .allow_directory(&canonical_root, true)
            {
                eprintln!("[Ambra] Vault asset scope allow_directory warning: {err}");
            }
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths: if indexed_changes.is_empty() {
                        all_paths
                    } else {
                        indexed_changes
                    },
                    removed_paths: Vec::new(),
                },
            );
        }

        self.spawn_background_embedding(&db);

        let name = canonical_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "AmbraVault".to_string());

        Ok(VaultInfo {
            vault_id,
            root_path: root_str,
            name,
            doc_count,
        })
    }

    pub fn spawn_background_embedding(&self, db: &DbHandle) {
        let app_handle = self
            .app_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        spawn_background_embedding_task(
            self.config.clone(),
            self.ai_client.clone(),
            self.secret_store.clone(),
            db.clone(),
            app_handle,
        );
    }

    pub async fn embed_pending_memories_now(&self, batch_size: usize) -> Result<usize, AmbraError> {
        let runtime = self.require_active_vault().await?;
        let config = self.get_config().await;
        let slot = &config.ai_slots.embedding;
        if !slot.enabled
            || slot.provider == AiProviderKind::Disabled
            || slot.model.trim().is_empty()
        {
            return Ok(0);
        }
        let account = slot_secret_account("embedding")?;
        let api_key = self.secret_store.get_secret(&account).ok().flatten();
        let prev_dim = runtime
            .db
            .read(ambra_db::vec::current_embedding_dim)
            .await
            .ok()
            .flatten();
        let count = ambra_memory::embed_pending_memories_batch(
            &runtime.db,
            self.ai_client.as_ref(),
            slot,
            api_key.as_deref(),
            batch_size,
            Some(config.budgets.daily_embedding_limit),
        )
        .await?;
        if count > 0 {
            if let Some(old_dim) = prev_dim {
                if let Ok(Some(new_dim)) =
                    runtime.db.read(ambra_db::vec::current_embedding_dim).await
                {
                    if new_dim != old_dim {
                        let app_handle = self
                            .app_handle
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .clone();
                        emit_embedding_rebuild(app_handle.as_ref(), new_dim, &slot.model);
                    }
                }
            }
        }
        Ok(count)
    }

    pub async fn pause_screen_sense(
        &self,
        minutes: Option<u32>,
        app_handle: Option<&AppHandle>,
    ) -> Result<ScreenSenseStatusDto, AmbraError> {
        let until = match minutes {
            Some(0) => {
                return Err(AmbraError::Validation(
                    "Pause duration in minutes must be >= 1".to_string(),
                ));
            }
            Some(m) => Utc::now() + ChronoDuration::minutes(i64::from(m)),
            None => {
                let tomorrow = Local::now().date_naive() + ChronoDuration::days(1);
                let midnight = tomorrow
                    .and_hms_opt(0, 0, 0)
                    .expect("valid midnight NaiveDateTime");
                midnight
                    .and_local_timezone(Local)
                    .earliest()
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|| Utc::now() + ChronoDuration::hours(12))
            }
        };
        {
            let mut guard = self.screen_paused_until.write().await;
            *guard = Some(until);
        }
        let engine_opt = self
            .active_vault
            .read()
            .await
            .as_ref()
            .and_then(|rt| rt.screen_engine.clone());
        if let Some(engine) = engine_opt {
            engine.set_paused_until(Some(until)).await;
        }
        let status = self.build_screen_sense_status().await;
        if let Some(handle) = app_handle {
            crate::tray::refresh_tray_pause_state(handle, true);
            let _ = handle.emit("screen:status-changed", status.clone());
        }
        Ok(status)
    }

    pub async fn resume_screen_sense(
        &self,
        app_handle: Option<&AppHandle>,
    ) -> Result<ScreenSenseStatusDto, AmbraError> {
        {
            let mut guard = self.screen_paused_until.write().await;
            *guard = None;
        }
        let engine_opt = self
            .active_vault
            .read()
            .await
            .as_ref()
            .and_then(|rt| rt.screen_engine.clone());
        if let Some(engine) = engine_opt {
            engine.set_paused_until(None).await;
        }
        let status = self.build_screen_sense_status().await;
        if let Some(handle) = app_handle {
            crate::tray::refresh_tray_pause_state(handle, false);
            let _ = handle.emit("screen:status-changed", status.clone());
        }
        Ok(status)
    }

    pub async fn build_screen_sense_status(&self) -> ScreenSenseStatusDto {
        let config = self.get_config().await;
        let now = Utc::now();
        let paused_until_dt = *self.screen_paused_until.read().await;
        let active_pause = paused_until_dt.filter(|dt| *dt > now);
        if paused_until_dt.is_some() && active_pause.is_none() {
            let mut guard = self.screen_paused_until.write().await;
            *guard = None;
        }

        let today = Local::now().format("%Y-%m-%d").to_string();
        let runtime_opt = self.active_vault.read().await.clone();

        if let Some(ref runtime) = runtime_opt {
            if let Some(ref engine) = runtime.screen_engine {
                if active_pause.is_none() && paused_until_dt.is_some() {
                    engine.set_paused_until(None).await;
                }
                if let Ok(mut status) = engine.get_status(&today, &config.screen_sense).await {
                    if active_pause.is_none() {
                        status.paused_until = None;
                        if status.state == ScreenSenseRunState::Paused {
                            status.state = if config.screen_sense.enabled {
                                ScreenSenseRunState::Active
                            } else {
                                ScreenSenseRunState::Off
                            };
                        }
                    }
                    return status;
                }
            }

            let state = if !config.screen_sense.enabled {
                ScreenSenseRunState::Off
            } else if active_pause.is_some() {
                ScreenSenseRunState::Paused
            } else {
                ScreenSenseRunState::Active
            };

            let cache_stats = read_cache_stats_readonly(
                &runtime.screen_cache_dir,
                config.screen_sense.storage_mode,
                config.screen_sense.ring_max_mb,
            );
            let budget = runtime
                .db
                .budget()
                .get_usage(
                    today.clone(),
                    BudgetBucket::ScreenVlm,
                    config.screen_sense.daily_vlm_budget,
                )
                .await
                .unwrap_or(BudgetStatusDto {
                    date: today,
                    bucket: BudgetBucket::ScreenVlm,
                    calls_used: 0,
                    limit: config.screen_sense.daily_vlm_budget,
                    tokens_in: 0,
                    tokens_out: 0,
                });

            return ScreenSenseStatusDto {
                enabled: config.screen_sense.enabled,
                paused_until: active_pause.map(|dt| dt.to_rfc3339()),
                state,
                active_app: None,
                cache_stats,
                budget,
                storage_mode: config.screen_sense.storage_mode,
            };
        }

        let state = if !config.screen_sense.enabled {
            ScreenSenseRunState::Off
        } else if active_pause.is_some() {
            ScreenSenseRunState::Paused
        } else {
            ScreenSenseRunState::Active
        };

        ScreenSenseStatusDto {
            enabled: config.screen_sense.enabled,
            paused_until: active_pause.map(|dt| dt.to_rfc3339()),
            state,
            active_app: None,
            cache_stats: ScreenCacheStatsDto {
                bytes_used: 0,
                file_count: 0,
                max_bytes: cache_max_bytes(
                    config.screen_sense.storage_mode,
                    config.screen_sense.ring_max_mb,
                ),
            },
            budget: BudgetStatusDto {
                date: today,
                bucket: BudgetBucket::ScreenVlm,
                calls_used: 0,
                limit: config.screen_sense.daily_vlm_budget,
                tokens_in: 0,
                tokens_out: 0,
            },
            storage_mode: config.screen_sense.storage_mode,
        }
    }

    pub async fn health(&self) -> AppHealthDto {
        let guard = self.active_vault.read().await;
        AppHealthDto {
            version: env!("CARGO_PKG_VERSION").to_string(),
            is_portable: self.paths.is_portable,
            has_active_vault: guard.is_some(),
            active_vault_id: guard.as_ref().map(|v| v.vault_id.clone()),
        }
    }
}

pub(crate) fn parsed_to_upsert_input(parsed: ParsedVaultDoc) -> UpsertDocumentInput {
    UpsertDocumentInput {
        path: parsed.path,
        title: parsed.title,
        frontmatter_json: parsed.frontmatter_json,
        tags: parsed.tags,
        ai_excluded: parsed.ai_excluded,
        word_count: parsed.word_count,
        content_hash: parsed.content_hash,
        mtime_ms: parsed.mtime_ms,
        chunks: parsed
            .chunks
            .into_iter()
            .map(|c| DocChunkInput {
                heading: c.heading,
                chunk_index: c.chunk_index,
                content: c.content,
                content_hash: c.content_hash,
            })
            .collect(),
        links: parsed
            .links
            .into_iter()
            .map(|l| DocLinkInput {
                target_raw: l.target_raw,
                target_path: l.target_path,
                alias: l.alias,
            })
            .collect(),
    }
}

fn emit_embedding_rebuild(app_handle: Option<&AppHandle>, new_dim: usize, model: &str) {
    if let Some(handle) = app_handle {
        let _ = handle.emit(
            "memory:embedding-rebuild",
            serde_json::json!({
                "newDim": new_dim,
                "model": model,
            }),
        );
    }
}

pub(crate) fn spawn_background_embedding_task(
    config_lock: Arc<RwLock<AppConfig>>,
    ai_client: Arc<dyn AiClient>,
    secret_store: Arc<dyn SecretStore>,
    db: DbHandle,
    app_handle: Option<AppHandle>,
) {
    tokio::spawn(async move {
        let config = config_lock.read().await.clone();
        let slot = &config.ai_slots.embedding;
        if !slot.enabled
            || slot.provider == AiProviderKind::Disabled
            || slot.model.trim().is_empty()
        {
            return;
        }

        let account = match slot_secret_account("embedding") {
            Ok(acc) => acc,
            Err(_) => return,
        };
        let api_key = secret_store.get_secret(&account).ok().flatten();

        for _ in 0..MAX_EMBEDDING_BATCHES_PER_RUN {
            let Ok(pending) = db.vault().fetch_pending_chunks(EMBEDDING_BATCH_SIZE).await else {
                break;
            };
            if pending.is_empty() {
                break;
            }

            let today = Local::now().format("%Y-%m-%d").to_string();
            if db
                .budget()
                .try_consume(
                    today,
                    BudgetBucket::Embedding,
                    config.budgets.daily_embedding_limit,
                    0,
                    0,
                )
                .await
                .is_err()
            {
                break;
            }

            let inputs: Vec<String> = pending
                .iter()
                .map(|c| {
                    if c.heading.trim().is_empty() {
                        c.content.clone()
                    } else {
                        format!("{}\n{}", c.heading, c.content)
                    }
                })
                .collect();

            let Ok(vectors) = ai_client.embed(slot, api_key.as_deref(), inputs).await else {
                break;
            };

            if vectors.len() != pending.len() {
                break;
            }
            let Some(dim) = vectors.first().map(Vec::len) else {
                break;
            };
            if dim == 0 {
                break;
            }

            let Ok(rebuilt) = db.ensure_vector_tables(dim, &slot.model).await else {
                break;
            };
            if rebuilt {
                emit_embedding_rebuild(app_handle.as_ref(), dim, &slot.model);
            }

            let items: Vec<(i64, Vec<f32>)> = pending
                .into_iter()
                .zip(vectors)
                .map(|(chunk, vec)| (chunk.chunk_id, vec))
                .collect();

            if db.vault().mark_chunks_embedded(items).await.is_err() {
                break;
            }
        }

        for _ in 0..MAX_EMBEDDING_BATCHES_PER_RUN {
            let prev_dim = db
                .read(ambra_db::vec::current_embedding_dim)
                .await
                .ok()
                .flatten();
            match ambra_memory::embed_pending_memories_batch(
                &db,
                ai_client.as_ref(),
                slot,
                api_key.as_deref(),
                EMBEDDING_BATCH_SIZE,
                Some(config.budgets.daily_embedding_limit),
            )
            .await
            {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Some(old_dim) = prev_dim {
                        if let Ok(Some(new_dim)) =
                            db.read(ambra_db::vec::current_embedding_dim).await
                        {
                            if new_dim != old_dim {
                                emit_embedding_rebuild(app_handle.as_ref(), new_dim, &slot.model);
                            }
                        }
                    }
                }
            }
        }

        for _ in 0..MAX_EMBEDDING_BATCHES_PER_RUN {
            let Ok(pending_blocks) = db.screen().fetch_pending_blocks(EMBEDDING_BATCH_SIZE).await
            else {
                break;
            };
            if pending_blocks.is_empty() {
                break;
            }

            let today = Local::now().format("%Y-%m-%d").to_string();
            if db
                .budget()
                .try_consume(
                    today,
                    BudgetBucket::Embedding,
                    config.budgets.daily_embedding_limit,
                    0,
                    0,
                )
                .await
                .is_err()
            {
                break;
            }

            let inputs: Vec<String> = pending_blocks
                .iter()
                .map(|b| format!("{}\n{}", b.topic, b.summary))
                .collect();

            let Ok(vectors) = ai_client.embed(slot, api_key.as_deref(), inputs).await else {
                break;
            };
            if vectors.len() != pending_blocks.len() {
                break;
            }
            let Some(dim) = vectors.first().map(Vec::len) else {
                break;
            };
            if dim == 0 {
                break;
            }

            let Ok(rebuilt) = db.ensure_vector_tables(dim, &slot.model).await else {
                break;
            };
            if rebuilt {
                emit_embedding_rebuild(app_handle.as_ref(), dim, &slot.model);
            }

            let items: Vec<(i64, Vec<f32>)> = pending_blocks
                .into_iter()
                .zip(vectors)
                .map(|(block, vec)| (block.rowid_key, vec))
                .collect();

            if db.screen().mark_blocks_embedded(items).await.is_err() {
                break;
            }
        }
    });
}

fn update_recent_vaults(recent_vaults: &mut Vec<String>, current_root: &str) {
    recent_vaults.retain(|p| {
        #[cfg(target_os = "windows")]
        {
            !p.eq_ignore_ascii_case(current_root)
        }
        #[cfg(not(target_os = "windows"))]
        {
            p != current_root
        }
    });
    recent_vaults.insert(0, current_root.to_string());
    recent_vaults.truncate(MAX_RECENT_VAULTS);
}

fn load_config_from_disk(path: &Path) -> Result<AppConfig, AmbraError> {
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| {
        AmbraError::VaultIo(format!("Failed to read config '{}': {e}", path.display()))
    })?;
    let cfg: AppConfig = serde_json::from_str(&raw).map_err(|e| {
        AmbraError::Validation(format!("Failed to parse config '{}': {e}", path.display()))
    })?;
    Ok(cfg)
}

pub(crate) fn cache_max_bytes(storage_mode: ScreenStorageMode, ring_max_mb: u32) -> u64 {
    match storage_mode {
        ScreenStorageMode::MetadataOnly => 0,
        ScreenStorageMode::BurnAfterAnalysis => 20 * 1024 * 1024,
        ScreenStorageMode::RingBuffer => u64::from(ring_max_mb) * 1024 * 1024,
    }
}

pub(crate) fn read_cache_stats_readonly(
    cache_dir: &Path,
    storage_mode: ScreenStorageMode,
    ring_max_mb: u32,
) -> ScreenCacheStatsDto {
    let mut bytes_used = 0u64;
    let mut file_count = 0usize;
    for sub in ["staging", "ring"] {
        let dir = cache_dir.join(sub);
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        bytes_used = bytes_used.saturating_add(meta.len());
                        file_count += 1;
                    }
                }
            }
        }
    }
    ScreenCacheStatsDto {
        bytes_used,
        file_count,
        max_bytes: cache_max_bytes(storage_mode, ring_max_mb),
    }
}

pub(crate) fn purge_cache_dir_if_exists(cache_dir: &Path) -> Result<(), AmbraError> {
    for sub in ["staging", "ring"] {
        let dir = cache_dir.join(sub);
        if !dir.exists() {
            continue;
        }
        let entries = std::fs::read_dir(&dir).map_err(|e| {
            AmbraError::VaultIo(format!("Failed to read cache dir '{}': {e}", dir.display()))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed reading cache entry in '{}': {e}",
                    dir.display()
                ))
            })?;
            let path = entry.path();
            if path.is_file() {
                std::fs::remove_file(&path).map_err(|e| {
                    AmbraError::VaultIo(format!(
                        "Failed to remove cache file '{}': {e}",
                        path.display()
                    ))
                })?;
            }
        }
    }
    Ok(())
}

pub(crate) fn save_config_to_disk(path: &Path, config: &AppConfig) -> Result<(), AmbraError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create config dir '{}': {e}",
                parent.display()
            ))
        })?;
    }
    let serialized = serde_json::to_string_pretty(config)
        .map_err(|e| AmbraError::Validation(format!("Failed to serialize config: {e}")))?;
    let tmp_path = path.with_extension("json.ambra.tmp");
    std::fs::write(&tmp_path, serialized).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to write temp config '{}': {e}",
            tmp_path.display()
        ))
    })?;
    std::fs::rename(&tmp_path, path).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to replace config '{}': {e}",
            path.display()
        ))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambra_ai::MockAiClient;
    use ambra_core::dto::{MatchSource, SearchMode};
    use ambra_core::AiSlotConfig;
    use tempfile::tempdir;

    use crate::secrets::MemoryKeyringStore;

    fn test_paths(base: &Path) -> AppPaths {
        let exe_dir = base.join("bin");
        let app_data = base.join("AppData");
        let local_app_data = base.join("LocalAppData");
        std::fs::create_dir_all(&exe_dir).unwrap();
        AppPaths::resolve(&exe_dir, &app_data, &local_app_data)
    }

    fn test_state(base: &Path) -> (AppState, Arc<MockAiClient>, Arc<MemoryKeyringStore>) {
        let mock_ai = Arc::new(MockAiClient::with_embedding_dim(32));
        let keyring = Arc::new(MemoryKeyringStore::new());
        let state = AppState::load_or_init_with(test_paths(base), mock_ai.clone(), keyring.clone())
            .unwrap();
        (state, mock_ai, keyring)
    }

    #[tokio::test]
    async fn boots_cleanly_without_vault_and_switches_vault_atomically() {
        let tmp = tempdir().unwrap();
        let (state, _, _) = test_state(tmp.path());
        let health = state.health().await;
        assert!(!health.has_active_vault);
        assert_eq!(health.active_vault_id, None);
        assert!(matches!(
            state.require_active_vault().await,
            Err(AmbraError::VaultIo(_))
        ));

        let vault1 = tmp.path().join("Vault1");
        let vault2 = tmp.path().join("Vault2");
        std::fs::create_dir_all(&vault1).unwrap();
        std::fs::create_dir_all(&vault2).unwrap();

        state.turn_registry.register(
            "turn_1".to_string(),
            ActiveTurnHandle {
                session_id: "s1".to_string(),
                abort_handle: None,
                interjection_tx: None,
                pi_queue: None,
            },
        );
        assert_eq!(state.turn_registry.active_count(), 1);

        let info1 = state
            .open_vault_runtime(&vault1, false, None)
            .await
            .unwrap();
        assert_eq!(info1.name, "Vault1");
        assert_eq!(state.turn_registry.active_count(), 0);
        assert!(state.health().await.has_active_vault);

        let info2 = state
            .open_vault_runtime(&vault2, false, None)
            .await
            .unwrap();
        assert_ne!(info1.vault_id, info2.vault_id);
        assert_eq!(state.health().await.active_vault_id, Some(info2.vault_id));

        let cfg = state.get_config().await;
        assert_eq!(cfg.recent_vaults.len(), 2);
        assert_eq!(cfg.vault_path.as_deref(), Some(info2.root_path.as_str()));
    }

    #[tokio::test]
    async fn create_if_missing_creates_dir_and_starter_welcome_note() {
        let tmp = tempdir().unwrap();
        let (state, _, _) = test_state(tmp.path());
        let vault_dir = tmp.path().join("NewVault");
        assert!(!vault_dir.exists());

        let info = state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();
        assert!(vault_dir.join("Welcome.md").is_file());
        assert_eq!(info.doc_count, 1);

        let detail = state.vault_read_doc("Welcome.md").await.unwrap();
        assert!(detail.content.contains("Welcome to Ambra"));
        assert!(!detail.ai_excluded);
    }

    #[tokio::test]
    async fn settings_update_enforces_consent_guard_and_persists() {
        let tmp = tempdir().unwrap();
        let (state, _, _) = test_state(tmp.path());

        let err = state
            .update_config_with_patch(serde_json::json!({
                "screenSense": { "enabled": true }
            }))
            .await
            .unwrap_err();
        assert_eq!(err, AmbraError::ScreenSenseConsentRequired);

        let updated = state
            .update_config_with_patch(serde_json::json!({
                "theme": "dark",
                "onboardingCompleted": true
            }))
            .await
            .unwrap();
        assert_eq!(updated.theme, ambra_core::ThemeMode::Dark);
        assert!(updated.onboarding_completed);
        assert!(state.paths.config_path.exists());
    }

    #[tokio::test]
    async fn vault_crud_rename_backlinks_hybrid_search_and_active_doc_work() {
        let tmp = tempdir().unwrap();
        let (state, mock_ai, _) = test_state(tmp.path());
        let vault_dir = tmp.path().join("WorkVault");

        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        // Create target note and linking note
        state
            .vault_create_doc(
                "projects/Alpha.md".to_string(),
                Some("# Alpha Project\n\nArchitecture notes about Rust SQLite.".to_string()),
                None,
            )
            .await
            .unwrap();
        state
            .vault_create_doc(
                "notes/Index.md".to_string(),
                Some("See [[Alpha|Project Alpha]] and [[Alpha#Details]].".to_string()),
                None,
            )
            .await
            .unwrap();
        state
            .vault_write_doc(
                "private/Diary.md".to_string(),
                "---\nai_processing: false\n---\nSecret diary entry".to_string(),
                None,
            )
            .await
            .unwrap();

        let tree = state.vault_get_tree().await.unwrap();
        assert!(!tree.is_empty());

        let alpha_detail = state.vault_read_doc("projects/Alpha.md").await.unwrap();
        assert_eq!(alpha_detail.backlinks.len(), 2);

        // Rename with backlink rewrite
        let rename_receipt = state
            .vault_rename_doc(
                "projects/Alpha.md".to_string(),
                "projects/Beta.md".to_string(),
                true,
                None,
            )
            .await
            .unwrap();
        assert_eq!(rename_receipt.new_path, "projects/Beta.md");
        assert!(rename_receipt.updated_link_count >= 1);

        let index_after = state.vault_read_doc("notes/Index.md").await.unwrap();
        assert!(index_after.content.contains("[[Beta|Project Alpha]]"));
        assert!(index_after.content.contains("[[Beta#Details]]"));

        let beta_detail = state.vault_read_doc("projects/Beta.md").await.unwrap();
        assert!(!beta_detail.backlinks.is_empty());

        // Hybrid search falls back cleanly to FTS when embedding disabled
        let fts_hits = state
            .vault_search_hybrid("Rust SQLite".to_string(), Some(5), Some(SearchMode::Hybrid))
            .await
            .unwrap();
        assert!(!fts_hits.is_empty());
        assert_eq!(fts_hits[0].match_source, MatchSource::Fts);

        // Enable embedding, index vectors, and verify hybrid search works
        state
            .update_config_with_patch(serde_json::json!({
                "aiSlots": {
                    "embedding": {
                        "provider": "ollama",
                        "baseUrl": "http://127.0.0.1:11434",
                        "model": "nomic-embed-text",
                        "enabled": true
                    }
                }
            }))
            .await
            .unwrap();

        // Trigger embedding directly for deterministic test synchronization
        let runtime = state.require_active_vault().await.unwrap();
        let pending = runtime.db.vault().fetch_pending_chunks(10).await.unwrap();
        assert!(!pending.is_empty());
        let texts: Vec<String> = pending.iter().map(|c| c.content.clone()).collect();
        let vecs = mock_ai
            .embed(
                &AiSlotConfig {
                    provider: AiProviderKind::Ollama,
                    base_url: "http://127.0.0.1:11434".to_string(),
                    model: "nomic-embed-text".to_string(),
                    enabled: true,
                },
                None,
                texts,
            )
            .await
            .unwrap();
        runtime
            .db
            .ensure_vector_tables(vecs[0].len(), "nomic-embed-text")
            .await
            .unwrap();
        let items: Vec<(i64, Vec<f32>)> = pending
            .into_iter()
            .zip(vecs)
            .map(|(c, v)| (c.chunk_id, v))
            .collect();
        runtime
            .db
            .vault()
            .mark_chunks_embedded(items)
            .await
            .unwrap();

        let hybrid_hits = state
            .vault_search_hybrid("Rust SQLite".to_string(), Some(5), Some(SearchMode::Hybrid))
            .await
            .unwrap();
        assert!(!hybrid_hits.is_empty());
        assert_eq!(hybrid_hits[0].match_source, MatchSource::Hybrid);

        // Active doc privacy tracking
        state
            .set_active_doc(Some("private/Diary.md".to_string()))
            .await
            .unwrap();
        assert_eq!(
            state.active_doc_path.read().await.as_deref(),
            Some("private/Diary.md")
        );
        assert!(state.active_doc_ai_excluded.load(Ordering::Relaxed));

        state.set_active_doc(None).await.unwrap();
        assert!(!state.active_doc_ai_excluded.load(Ordering::Relaxed));

        // Graph + Delete
        let graph = state.vault_get_graph(None, Some(2)).await.unwrap();
        assert!(!graph.nodes.is_empty());

        state
            .vault_delete_doc("notes/Index.md".to_string(), None)
            .await
            .unwrap();
        assert!(state.vault_read_doc("notes/Index.md").await.is_err());

        // Attachment save with base64 + data URL prefix
        let b64 =
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b"fake-png-data");
        let att1 = state
            .vault_save_attachment("projects/Beta.md", "diagram.png", &b64)
            .await
            .unwrap();
        assert_eq!(att1.rel_path, "Attachments/diagram.png");
        assert_eq!(att1.markdown_link, "![[diagram.png]]");

        let att2 = state
            .vault_save_attachment(
                "projects/Beta.md",
                "shot.png",
                &format!("data:image/png;base64,{b64}"),
            )
            .await
            .unwrap();
        assert_eq!(att2.rel_path, "Attachments/shot.png");
        assert!(vault_dir.join("Attachments/diagram.png").is_file());
        assert!(vault_dir.join("Attachments/shot.png").is_file());

        // Shutdown runtime cleanly
        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }

    #[tokio::test]
    async fn watcher_reindexes_external_file_change_and_removal() {
        let tmp = tempdir().unwrap();
        let (state, _, _) = test_state(tmp.path());
        let vault_dir = tmp.path().join("WatchVault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        tokio::time::sleep(std::time::Duration::from_millis(120)).await;

        let ext_file = vault_dir.join("ExternalNote.md");
        std::fs::write(
            &ext_file,
            "# External\n\nWatcher indexed keyword xylophone.",
        )
        .unwrap();

        let mut indexed = false;
        for _ in 0..25 {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            let hits = state
                .vault_search_hybrid("xylophone".to_string(), Some(5), Some(SearchMode::Fts))
                .await
                .unwrap();
            if !hits.is_empty() {
                indexed = true;
                break;
            }
        }
        assert!(
            indexed,
            "VaultWatcher should index new external markdown file"
        );

        std::fs::remove_file(&ext_file).unwrap();
        let mut removed = false;
        for _ in 0..25 {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            let hits = state
                .vault_search_hybrid("xylophone".to_string(), Some(5), Some(SearchMode::Fts))
                .await
                .unwrap();
            if hits.is_empty() {
                removed = true;
                break;
            }
        }
        assert!(
            removed,
            "VaultWatcher should remove deleted external markdown file from index"
        );

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }

    #[tokio::test]
    async fn settings_secrets_and_ai_connection_test_use_store_and_client() {
        let tmp = tempdir().unwrap();
        let (state, mock_ai, _) = test_state(tmp.path());

        let fake_key = format!("test_{}_{}", "key", "1234567890abcdef");
        state.set_slot_secret("chat", &fake_key).unwrap();
        assert!(state.has_slot_secret("chat").unwrap());

        state
            .update_config_with_patch(serde_json::json!({
                "aiSlots": {
                    "chat": {
                        "provider": "openai",
                        "baseUrl": "https://api.example.invalid/v1",
                        "model": "gpt-4o-mini",
                        "enabled": true
                    }
                }
            }))
            .await
            .unwrap();

        let conn_res = state.test_ai_slot_connection("chat").await.unwrap();
        assert!(conn_res.ok);
        assert_eq!(
            conn_res.models.as_deref(),
            Some(&["gpt-4o-mini".to_string()][..])
        );

        let ollama_res = state.detect_local_ollama(None).await;
        assert!(ollama_res.running);
        assert!(!ollama_res.models.is_empty());

        mock_ai.set_persistent_error(Some(AmbraError::AiProvider("offline".to_string())));
        let offline_ollama = state.detect_local_ollama(None).await;
        assert!(!offline_ollama.running);
        assert!(offline_ollama.models.is_empty());
    }

    #[tokio::test]
    async fn memory_commands_and_legacy_import_work_end_to_end_on_app_state() {
        let tmp = tempdir().unwrap();
        let (state, mock_ai, _) = test_state(tmp.path());
        let vault_dir = tmp.path().join("MemoryVault");
        let legacy_dir = tmp.path().join("LegacySource");
        std::fs::create_dir_all(legacy_dir.join("Daily")).unwrap();
        std::fs::write(
            legacy_dir.join("Daily/2026-12-11.md"),
            "# Daily\n- 永远不要把个人 API Key 写入明文配置文件\n- 计划探索向量检索与时间线联动？\n",
        )
        .unwrap();
        std::fs::write(
            legacy_dir.join("Private.md"),
            "---\nai_processing: false\n---\nPrivate secret diary\n",
        )
        .unwrap();

        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        let import_receipt = state
            .vault_import_legacy(legacy_dir.to_string_lossy().into_owned(), None)
            .await
            .unwrap();
        assert_eq!(import_receipt.imported_docs, 1);
        assert_eq!(import_receipt.skipped_count, 1);
        assert!(import_receipt.extracted_candidates >= 2);

        let pending = state
            .memory_list_candidates(Some("pending".to_string()))
            .await
            .unwrap();
        assert!(pending.len() >= 2);

        let first_id = pending[0].id.clone();
        let promoted = state
            .memory_promote_candidate(first_id, None, None)
            .await
            .unwrap();

        if pending.len() >= 2 {
            state
                .memory_reject_candidate(pending[1].id.clone(), None)
                .await
                .unwrap();
        }

        let listed = state.memory_list(None, None, None, None).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, promoted.id);

        let chain = state
            .memory_get_evolution_chain(promoted.id.clone())
            .await
            .unwrap();
        assert_eq!(chain.len(), 1);

        let model = state.memory_get_mental_model().await.unwrap();
        assert_eq!(model.blocks.len(), 4);

        let exported = state.memory_export_overview_md(None).await.unwrap();
        assert!(vault_dir.join(&exported.exported_path).is_file());

        // Enable embedding slot and test embed_pending_memories_now
        state
            .update_config_with_patch(serde_json::json!({
                "aiSlots": {
                    "embedding": {
                        "provider": "ollama",
                        "baseUrl": "http://127.0.0.1:11434",
                        "model": "nomic-embed-text",
                        "enabled": true
                    }
                }
            }))
            .await
            .unwrap();
        let embedded_count = state.embed_pending_memories_now(16).await.unwrap();
        assert_eq!(embedded_count, 1);
        assert!(mock_ai.call_counts().embed_calls >= 1);

        state.memory_forget(promoted.id.clone()).await.unwrap();
        let after_forget = state.memory_list(None, None, None, None).await.unwrap();
        assert!(after_forget.is_empty());

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }
}
