use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ambra_core::dto::{BridgeConnectionInfo, BridgeTokenReceipt, VaultIndexUpdatedPayload};
use ambra_core::{new_prefixed_id, redact_secrets, resolve_safe_vault_path, AmbraError};
use ambra_vault::parse_document;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, Mutex, RwLock};
use tokio::task::JoinHandle;
use ulid::Ulid;

use crate::state::{parsed_to_upsert_input, ActiveVaultRuntime, AppState};

pub const BRIDGE_TOKEN_ACCOUNT: &str = "bridge:token";
pub const DEFAULT_BRIDGE_PORT: u16 = 27183;
pub const MIN_BRIDGE_TOKEN_LEN: usize = 24;
pub const MAX_BODY_BYTES: usize = 18 * 1024 * 1024;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const INTERNAL_DIR_NAMES: &[&str] = &[".git", ".obsidian", ".ambra"];

struct RunningBridgeTask {
    shutdown_tx: Option<oneshot::Sender<()>>,
    join_handle: JoinHandle<()>,
}

pub struct BridgeRuntime {
    pub active_token: Arc<RwLock<String>>,
    pub running: Arc<AtomicBool>,
    pub bound_port: Arc<RwLock<u16>>,
    pub app_handle: RwLock<Option<AppHandle>>,
    task: Mutex<Option<RunningBridgeTask>>,
}

impl std::fmt::Debug for BridgeRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeRuntime")
            .field("running", &self.running.load(Ordering::Relaxed))
            .finish()
    }
}

impl Default for BridgeRuntime {
    fn default() -> Self {
        Self::new(DEFAULT_BRIDGE_PORT)
    }
}

impl BridgeRuntime {
    pub fn new(initial_port: u16) -> Self {
        Self {
            active_token: Arc::new(RwLock::new(String::new())),
            running: Arc::new(AtomicBool::new(false)),
            bound_port: Arc::new(RwLock::new(initial_port)),
            app_handle: RwLock::new(None),
            task: Mutex::new(None),
        }
    }
}

pub fn generate_bridge_token() -> String {
    let mut hasher = Sha256::new();
    hasher.update(Ulid::new().to_bytes());
    hasher.update(Ulid::new().to_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hex::encode(hasher.finalize())
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    let max_len = a_bytes.len().max(b_bytes.len());
    let mut diff = a_bytes.len() ^ b_bytes.len();
    for i in 0..max_len {
        let x = a_bytes.get(i).copied().unwrap_or(0);
        let y = b_bytes.get(i).copied().unwrap_or(0);
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

pub fn is_allowed_origin(origin: &str) -> bool {
    if origin.is_empty() {
        return true;
    }
    static ORIGIN_RE: OnceLock<Regex> = OnceLock::new();
    let re = ORIGIN_RE.get_or_init(|| {
        Regex::new(r"(?i)^(chrome-extension|moz-extension)://[a-z0-9-]+/?$")
            .expect("valid extension origin regex")
    });
    re.is_match(origin)
}

pub fn sanitize_vault_segment(raw: &str, fallback: &str, max_chars: usize) -> String {
    let mut mapped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control()
            || matches!(
                ch,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '#' | '^' | '[' | ']'
            )
        {
            mapped.push('-');
        } else {
            mapped.push(ch);
        }
    }

    // Remove parent traversal sequences that might survive char replacement
    let without_dotdot = mapped.replace("..", "-");

    // Collapse whitespace and repeated dashes
    let mut collapsed = String::with_capacity(without_dotdot.len());
    let mut prev_space = false;
    let mut prev_dash = false;
    for ch in without_dotdot.chars() {
        if ch.is_whitespace() {
            if !prev_space && !collapsed.is_empty() {
                collapsed.push(' ');
            }
            prev_space = true;
            prev_dash = false;
        } else if ch == '-' {
            if !prev_dash {
                collapsed.push('-');
            }
            prev_dash = true;
            prev_space = false;
        } else {
            collapsed.push(ch);
            prev_space = false;
            prev_dash = false;
        }
    }

    let trimmed = collapsed
        .trim_matches(|c: char| c == '.' || c == '-' || c.is_whitespace())
        .to_string();

    let mut truncated = if trimmed.chars().count() > max_chars {
        trimmed.chars().take(max_chars).collect::<String>()
    } else {
        trimmed
    };
    truncated = truncated
        .trim_matches(|c: char| c == '.' || c == '-' || c.is_whitespace())
        .to_string();

    if truncated.is_empty()
        || truncated == "."
        || truncated == ".."
        || INTERNAL_DIR_NAMES
            .iter()
            .any(|dir| truncated.eq_ignore_ascii_case(dir))
    {
        return fallback.to_string();
    }

    let stem = truncated.split('.').next().unwrap_or(&truncated);
    if WINDOWS_RESERVED_NAMES.iter().any(|reserved| {
        truncated.eq_ignore_ascii_case(reserved) || stem.eq_ignore_ascii_case(reserved)
    }) {
        format!("_{truncated}")
    } else {
        truncated
    }
}

fn validate_project_id_input(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("projectId cannot be empty".to_string());
    }
    if trimmed.contains('\0')
        || trimmed == "."
        || trimmed == ".."
        || INTERNAL_DIR_NAMES
            .iter()
            .any(|dir| trimmed.eq_ignore_ascii_case(dir))
    {
        return Err(format!("Invalid projectId '{trimmed}'"));
    }
    let sanitized = sanitize_vault_segment(trimmed, "", 80);
    if sanitized.is_empty() {
        return Err(format!("Invalid projectId '{trimmed}'"));
    }
    Ok(sanitized)
}

impl AppState {
    pub fn ensure_bridge_token(&self) -> Result<String, AmbraError> {
        if let Some(existing) = self.secret_store.get_secret(BRIDGE_TOKEN_ACCOUNT)? {
            let trimmed = existing.trim();
            if trimmed.len() >= MIN_BRIDGE_TOKEN_LEN {
                return Ok(trimmed.to_string());
            }
        }
        let fresh = generate_bridge_token();
        self.secret_store.set_secret(BRIDGE_TOKEN_ACCOUNT, &fresh)?;
        Ok(fresh)
    }

    pub async fn bridge_endpoint(&self) -> String {
        let port = *self.bridge.bound_port.read().await;
        format!("http://127.0.0.1:{port}")
    }

    pub async fn bridge_connection_info(&self) -> Result<BridgeConnectionInfo, AmbraError> {
        let token = self.ensure_bridge_token()?;
        {
            let mut active = self.bridge.active_token.write().await;
            if active.is_empty() {
                *active = token.clone();
            }
        }
        let running = self.bridge.running.load(Ordering::Acquire);
        let endpoint = self.bridge_endpoint().await;
        Ok(BridgeConnectionInfo {
            running,
            endpoint,
            token,
        })
    }

    pub async fn bridge_regenerate_token(&self) -> Result<BridgeTokenReceipt, AmbraError> {
        let token = generate_bridge_token();
        self.secret_store.set_secret(BRIDGE_TOKEN_ACCOUNT, &token)?;
        {
            let mut active = self.bridge.active_token.write().await;
            *active = token.clone();
        }
        let endpoint = self.bridge_endpoint().await;
        Ok(BridgeTokenReceipt { endpoint, token })
    }

    pub async fn stop_bridge(&self) {
        let existing = {
            let mut guard = self.bridge.task.lock().await;
            guard.take()
        };
        if let Some(mut running) = existing {
            if let Some(tx) = running.shutdown_tx.take() {
                let _ = tx.send(());
            }
            let abort = running.join_handle.abort_handle();
            if tokio::time::timeout(Duration::from_secs(2), &mut running.join_handle)
                .await
                .is_err()
            {
                abort.abort();
            }
        }
        self.bridge.running.store(false, Ordering::Release);
    }

    pub async fn start_or_restart_bridge(
        &self,
        app_handle: Option<AppHandle>,
    ) -> Result<u16, AmbraError> {
        if let Some(handle) = app_handle {
            let mut guard = self.bridge.app_handle.write().await;
            *guard = Some(handle);
        }

        let cfg = self.get_config().await;
        self.stop_bridge().await;

        {
            let mut port_guard = self.bridge.bound_port.write().await;
            *port_guard = cfg.browser_bridge.port;
        }

        if !cfg.browser_bridge.enabled {
            return Ok(cfg.browser_bridge.port);
        }

        self.bind_and_spawn_bridge(cfg.browser_bridge.port).await
    }

    pub async fn bind_and_spawn_bridge(&self, port: u16) -> Result<u16, AmbraError> {
        let token = self.ensure_bridge_token()?;
        {
            let mut active = self.bridge.active_token.write().await;
            *active = token;
        }

        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let listener = TcpListener::bind(addr).await.map_err(|e| {
            self.bridge.running.store(false, Ordering::Release);
            AmbraError::VaultIo(format!("Failed to bind local bridge at {addr}: {e}"))
        })?;
        let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);

        {
            let mut port_guard = self.bridge.bound_port.write().await;
            *port_guard = actual_port;
        }

        let router = build_bridge_router(self.clone());
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let running_flag = Arc::clone(&self.bridge.running);
        running_flag.store(true, Ordering::Release);

        let join_handle = tokio::spawn(async move {
            let server = axum::serve(listener, router).with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            });
            if let Err(err) = server.await {
                eprintln!("[Ambra] Local HTTP bridge exited with error: {err}");
            }
            running_flag.store(false, Ordering::Release);
        });

        let mut guard = self.bridge.task.lock().await;
        *guard = Some(RunningBridgeTask {
            shutdown_tx: Some(shutdown_tx),
            join_handle,
        });

        Ok(actual_port)
    }

    async fn emit_bridge_vault_update(&self, changed_paths: Vec<String>) {
        if changed_paths.is_empty() {
            return;
        }
        let guard = self.bridge.app_handle.read().await;
        if let Some(handle) = guard.as_ref() {
            let _ = handle.emit(
                "vault:index-updated",
                VaultIndexUpdatedPayload {
                    changed_paths,
                    removed_paths: Vec::new(),
                },
            );
        }
    }
}

pub fn build_bridge_router(state: AppState) -> Router {
    Router::new()
        .route("/v1/status", get(handle_status))
        .route(
            "/v1/projects",
            get(handle_list_projects).post(handle_create_project),
        )
        .route("/v1/conversations", post(handle_post_conversations))
        .route("/v1/highlights", post(handle_post_highlights))
        .fallback(handle_not_found)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(axum::middleware::from_fn(cors_and_origin_middleware))
        .with_state(state)
}

async fn cors_and_origin_middleware(req: Request, next: Next) -> Response {
    let origin_header = match req.headers().get(header::ORIGIN) {
        Some(val) => match val.to_str() {
            Ok(s) => s.trim().to_string(),
            Err(_) => {
                return forbidden_origin_response(false);
            }
        },
        None => String::new(),
    };

    let private_network_requested = req
        .headers()
        .get("access-control-request-private-network")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));

    if !is_allowed_origin(&origin_header) {
        return forbidden_origin_response(private_network_requested);
    }

    if req.method() == Method::OPTIONS {
        let mut response = StatusCode::NO_CONTENT.into_response();
        apply_cors_headers(
            response.headers_mut(),
            &origin_header,
            private_network_requested,
        );
        return response;
    }

    let mut response = next.run(req).await;
    apply_cors_headers(
        response.headers_mut(),
        &origin_header,
        private_network_requested,
    );
    response
}

fn forbidden_origin_response(private_network_requested: bool) -> Response {
    let mut response = json_error(
        StatusCode::FORBIDDEN,
        "Browser extension origin not allowed",
    );
    apply_cors_headers(response.headers_mut(), "", private_network_requested);
    response
}

fn apply_cors_headers(headers: &mut HeaderMap, origin: &str, private_network_requested: bool) {
    if !origin.is_empty() {
        if let Ok(val) = HeaderValue::from_str(origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
        }
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Authorization, Content-Type, X-LifeOS-Token"),
    );
    if private_network_requested {
        headers.insert(
            HeaderName::from_static("access-control-allow-private-network"),
            HeaderValue::from_static("true"),
        );
    }
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    headers.insert(
        header::VARY,
        HeaderValue::from_static("Origin, Access-Control-Request-Private-Network"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

fn json_error(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(serde_json::json!({
            "ok": false,
            "error": message.into(),
        })),
    )
        .into_response()
}

fn extract_auth_token(headers: &HeaderMap) -> Option<&str> {
    if let Some(auth_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let trimmed = auth_val.trim();
        if trimmed
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
        {
            return Some(trimmed[7..].trim());
        }
    }
    headers
        .get("x-lifeos-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
}

async fn require_auth(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    let active_token = state.bridge.active_token.read().await;
    if active_token.len() < MIN_BRIDGE_TOKEN_LEN {
        return Err(json_error(
            StatusCode::UNAUTHORIZED,
            "Bridge token is not initialized",
        ));
    }
    match extract_auth_token(headers) {
        Some(provided) if constant_time_eq(provided, active_token.as_str()) => Ok(()),
        _ => Err(json_error(
            StatusCode::UNAUTHORIZED,
            "Invalid or missing bridge token",
        )),
    }
}

async fn require_vault(state: &AppState) -> Result<ActiveVaultRuntime, Response> {
    state.require_active_vault().await.map_err(|_| {
        json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "No active Ambra vault opened",
        )
    })
}

async fn handle_not_found() -> Response {
    json_error(StatusCode::NOT_FOUND, "Unknown Ambra bridge endpoint")
}

async fn handle_status() -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "service": "ambra-web-ai-capture",
            "version": 1,
            "pairingRequired": true
        })),
    )
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeProjectDto {
    id: String,
    name: String,
}

async fn handle_list_projects(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let runtime = match require_vault(&state).await {
        Ok(rt) => rt,
        Err(resp) => return resp,
    };

    let mut folder_names: Vec<String> = Vec::new();
    match std::fs::read_dir(runtime.vault.root()) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.')
                    || name.eq_ignore_ascii_case("Attachments")
                    || name.eq_ignore_ascii_case("Inbox")
                {
                    continue;
                }
                if entry.metadata().map(|m| m.is_dir()).unwrap_or(false) {
                    folder_names.push(name);
                }
            }
        }
        Err(err) => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to list vault folders: {err}"),
            );
        }
    }

    folder_names.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });

    let mut projects = Vec::with_capacity(folder_names.len() + 1);
    projects.push(BridgeProjectDto {
        id: "Inbox".to_string(),
        name: "Inbox".to_string(),
    });
    for name in folder_names {
        projects.push(BridgeProjectDto {
            id: name.clone(),
            name,
        });
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "projects": projects
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateProjectPayload {
    name: Option<String>,
    goal: Option<String>,
}

async fn handle_create_project(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let runtime = match require_vault(&state).await {
        Ok(rt) => rt,
        Err(resp) => return resp,
    };

    let payload: CreateProjectPayload = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(err) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                format!("Invalid JSON payload: {err}"),
            );
        }
    };

    let raw_name = payload.name.unwrap_or_default();
    let trimmed_name = raw_name.trim();
    if trimmed_name.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "Project name cannot be empty");
    }
    if trimmed_name.chars().count() > 100 {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Project name cannot exceed 100 characters",
        );
    }

    let project_id = sanitize_vault_segment(trimmed_name, "project", 80);
    let project_dir = match resolve_safe_vault_path(runtime.vault.root(), &project_id) {
        Ok(path) => path,
        Err(err) => return json_error(StatusCode::BAD_REQUEST, err.to_string()),
    };

    if let Err(err) = std::fs::create_dir_all(&project_dir) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to create project directory: {err}"),
        );
    }

    let goal = payload.goal.unwrap_or_default();
    let trimmed_goal = goal.trim();
    if !trimmed_goal.is_empty() {
        let readme_rel = format!("{project_id}/README.md");
        let readme_content = format!("# {trimmed_name}\n\n{trimmed_goal}\n");
        if let Err(err) = index_markdown_write(&state, &runtime, &readme_rel, &readme_content).await
        {
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
        }
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "project": {
                "id": project_id,
                "name": trimmed_name
            }
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaptureConversationPayload {
    project_id: Option<String>,
    conversation: Option<serde_json::Value>,
    options: Option<serde_json::Value>,
}

struct NormalizedBridgeOptions {
    include_tool_calls: bool,
    include_file_references: bool,
    retain_raw_snapshot: bool,
    redact_secrets: bool,
}

impl NormalizedBridgeOptions {
    fn from_value(val: Option<&serde_json::Value>) -> Self {
        let obj = val.and_then(|v| v.as_object());
        let get_bool = |key: &str, default: bool| -> bool {
            obj.and_then(|m| m.get(key))
                .and_then(|v| v.as_bool())
                .unwrap_or(default)
        };
        let retain_raw_snapshot = obj
            .and_then(|m| m.get("retainRawSnapshot"))
            .map(|v| match v {
                serde_json::Value::Bool(b) => *b,
                serde_json::Value::String(s) => s == "force",
                _ => true,
            })
            .unwrap_or(true);

        Self {
            include_tool_calls: get_bool("includeToolCalls", false),
            include_file_references: get_bool("includeFileReferences", true),
            retain_raw_snapshot,
            redact_secrets: get_bool("redactSecrets", true),
        }
    }
}

#[derive(Debug, Clone)]
struct NormalizedMessage {
    role: String,
    content: String,
    timestamp: String,
    tool_name: String,
    file_references: Vec<String>,
    links: Vec<String>,
    attachments: Vec<String>,
}

async fn handle_post_conversations(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let runtime = match require_vault(&state).await {
        Ok(rt) => rt,
        Err(resp) => return resp,
    };

    let payload: CaptureConversationPayload = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(err) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                format!("Invalid JSON payload: {err}"),
            );
        }
    };

    let raw_project_id = payload.project_id.unwrap_or_default();
    let project_id = match validate_project_id_input(&raw_project_id) {
        Ok(id) => id,
        Err(msg) => return json_error(StatusCode::BAD_REQUEST, msg),
    };

    let conv_val = match payload.conversation {
        Some(v) if v.is_object() => v,
        _ => {
            return json_error(
                StatusCode::BAD_REQUEST,
                "Missing or invalid conversation object",
            );
        }
    };
    let options = NormalizedBridgeOptions::from_value(payload.options.as_ref());

    let raw_messages = match conv_val.get("messages").and_then(|v| v.as_array()) {
        Some(arr) if !arr.is_empty() => arr,
        _ => {
            return json_error(
                StatusCode::BAD_REQUEST,
                "Conversation must include non-empty messages",
            );
        }
    };

    let now_iso = Utc::now().to_rfc3339();
    let maybe_redact = |text: &str| -> String {
        if options.redact_secrets {
            redact_secrets(text)
        } else {
            text.to_string()
        }
    };

    let mut messages: Vec<NormalizedMessage> = Vec::with_capacity(raw_messages.len());
    for item in raw_messages {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let role = obj
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if role != "user" && role != "assistant" && role != "tool" {
            continue;
        }
        if role == "tool" && !options.include_tool_calls {
            continue;
        }
        let raw_content = obj
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if raw_content.is_empty() {
            continue;
        }

        let content = maybe_redact(raw_content);
        let timestamp = obj
            .get("timestamp")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&now_iso)
            .to_string();
        let tool_name = obj
            .get("toolName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();

        let file_references = if options.include_file_references {
            obj.get("fileReferences")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|entry| {
                            if let Some(s) = entry.as_str() {
                                let t = s.trim();
                                (!t.is_empty()).then(|| maybe_redact(t))
                            } else {
                                entry
                                    .as_object()
                                    .and_then(|m| m.get("path"))
                                    .and_then(|p| p.as_str())
                                    .map(str::trim)
                                    .filter(|t| !t.is_empty())
                                    .map(&maybe_redact)
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let links = obj
            .get("links")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(&maybe_redact)
                    .collect()
            })
            .unwrap_or_default();

        let attachments = obj
            .get("attachments")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(&maybe_redact)
                    .collect()
            })
            .unwrap_or_default();

        messages.push(NormalizedMessage {
            role,
            content,
            timestamp,
            tool_name,
            file_references,
            links,
            attachments,
        });
    }

    if messages.is_empty() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Conversation contains no valid non-empty messages",
        );
    }

    let session_obj = conv_val.get("session").and_then(|v| v.as_object());
    let raw_title = session_obj
        .and_then(|s| s.get("title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(&maybe_redact)
        .unwrap_or_else(|| {
            let first_user = messages
                .iter()
                .find(|m| m.role == "user")
                .map(|m| m.content.as_str())
                .unwrap_or(&messages[0].content);
            let snippet: String = first_user.chars().take(60).collect();
            let clean = snippet.trim();
            if clean.is_empty() {
                "Web AI Conversation".to_string()
            } else {
                clean.to_string()
            }
        });

    let capture_hash = compute_messages_hash(&messages);
    let session_id = session_obj
        .and_then(|s| s.get("id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("web-{}", &capture_hash[..12]));

    let platform = session_obj
        .and_then(|s| s.get("platform").or_else(|| s.get("platformId")))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Web AI");

    let model = session_obj
        .and_then(|s| s.get("model"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");

    let source_url = session_obj
        .and_then(|s| s.get("url"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .map(&maybe_redact)
        .unwrap_or_default();

    let base_slug = sanitize_vault_segment(&raw_title, "web-ai-conversation", 80);
    let candidate_rel = format!("{project_id}/Web-AI/{base_slug}.md");

    let (md_rel_path, slug_used, existing_meta) = match resolve_conversation_target(
        runtime.vault.root(),
        &project_id,
        &base_slug,
        &candidate_rel,
        &session_id,
    ) {
        Ok(res) => res,
        Err(err) => return json_error(StatusCode::BAD_REQUEST, err.to_string()),
    };

    let (status, revision_number, revision_id) = match existing_meta {
        None => ("new", 1u32, "rev-1".to_string()),
        Some(meta) if meta.capture_hash.as_deref() == Some(capture_hash.as_str()) => {
            let rev_id = meta
                .revision_id
                .unwrap_or_else(|| format!("rev-{}", meta.revision_number.max(1)));
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "ok": true,
                    "status": "duplicate",
                    "sessionId": session_id,
                    "revisionId": rev_id,
                    "title": raw_title,
                    "messageCount": messages.len(),
                    "inboxPath": md_rel_path
                })),
            )
                .into_response();
        }
        Some(meta) => {
            let next_num = meta.revision_number.saturating_add(1).max(2);
            ("append", next_num, format!("rev-{next_num}"))
        }
    };

    let markdown = render_conversation_markdown(
        &project_id,
        &session_id,
        &revision_id,
        revision_number,
        &capture_hash,
        &raw_title,
        platform,
        model,
        &source_url,
        &now_iso,
        &messages,
    );

    if let Err(err) = index_markdown_write(&state, &runtime, &md_rel_path, &markdown).await {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }

    if options.retain_raw_snapshot {
        let json_rel = format!("{project_id}/Web-AI/{slug_used}.json");
        if let Ok(json_abs) = resolve_safe_vault_path(runtime.vault.root(), &json_rel) {
            let mut snapshot = conv_val.clone();
            if options.redact_secrets {
                redact_json_strings(&mut snapshot);
            }
            if let Ok(serialized) = serde_json::to_string_pretty(&snapshot) {
                if let Some(parent) = json_abs.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = write_text_atomic_path(&json_abs, &serialized);
            }
        }
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "status": status,
            "sessionId": session_id,
            "revisionId": revision_id,
            "title": raw_title,
            "messageCount": messages.len(),
            "inboxPath": md_rel_path
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaptureHighlightPayload {
    url: Option<String>,
    title: Option<String>,
    selection_text: Option<String>,
    annotation: Option<String>,
    tags: Option<Vec<String>>,
    redact_secrets: Option<bool>,
}

async fn handle_post_highlights(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let runtime = match require_vault(&state).await {
        Ok(rt) => rt,
        Err(resp) => return resp,
    };

    let payload: CaptureHighlightPayload = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(err) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                format!("Invalid JSON payload: {err}"),
            );
        }
    };

    let raw_selection = payload.selection_text.unwrap_or_default();
    let trimmed_selection = raw_selection.trim();
    if trimmed_selection.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "selectionText cannot be empty");
    }

    let should_redact = payload.redact_secrets.unwrap_or(true);
    let maybe_redact = |s: &str| -> String {
        if should_redact {
            redact_secrets(s)
        } else {
            s.to_string()
        }
    };

    let selection_text = maybe_redact(trimmed_selection);
    let url = payload
        .url
        .as_deref()
        .map(str::trim)
        .map(&maybe_redact)
        .unwrap_or_default();
    let title = payload
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(&maybe_redact)
        .unwrap_or_else(|| "网页摘录".to_string());
    let annotation = payload
        .annotation
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(&maybe_redact);

    let mut tags: Vec<String> = Vec::new();
    for raw_tag in payload.tags.unwrap_or_default().into_iter().take(20) {
        let clean = raw_tag.trim().trim_start_matches('#').trim();
        if !clean.is_empty() && !tags.iter().any(|t| t.eq_ignore_ascii_case(clean)) {
            tags.push(clean.to_string());
        }
    }

    let now = Utc::now();
    let captured_at = now.to_rfc3339();
    let stamp = now.format("%Y%m%d-%H%M%S-%3f").to_string();
    let slug = sanitize_vault_segment(&title, "web-highlight", 72);
    let stream_id = new_prefixed_id("hl");

    let mut rel_path = format!("Inbox/Highlights/{slug}-{stamp}.md");
    let mut suffix = 1usize;
    loop {
        let resolved = match resolve_safe_vault_path(runtime.vault.root(), &rel_path) {
            Ok(p) => p,
            Err(err) => return json_error(StatusCode::BAD_REQUEST, err.to_string()),
        };
        if !resolved.exists() {
            break;
        }
        rel_path = format!("Inbox/Highlights/{slug}-{stamp}-{suffix}.md");
        suffix += 1;
    }

    let markdown = render_highlight_markdown(
        &stream_id,
        &title,
        &url,
        &captured_at,
        &selection_text,
        annotation.as_deref(),
        &tags,
    );

    if let Err(err) = index_markdown_write(&state, &runtime, &rel_path, &markdown).await {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "streamId": stream_id,
            "streamPath": rel_path,
            "knowledgePath": rel_path
        })),
    )
        .into_response()
}

async fn index_markdown_write(
    state: &AppState,
    runtime: &ActiveVaultRuntime,
    rel_path: &str,
    content: &str,
) -> Result<(), AmbraError> {
    let receipt = runtime.vault.write_atomic(rel_path, content)?;
    let all_paths = runtime.vault.list_markdown_paths()?;
    let parsed = parse_document(&receipt.path, content, receipt.mtime_ms, &all_paths);
    let doc_path = parsed.path.clone();

    runtime
        .db
        .vault()
        .upsert_document(parsed_to_upsert_input(parsed))
        .await?;

    state.emit_bridge_vault_update(vec![doc_path]).await;
    state.spawn_background_embedding(&runtime.db);
    Ok(())
}

struct ExistingConversationMeta {
    session_id: Option<String>,
    revision_id: Option<String>,
    revision_number: u32,
    capture_hash: Option<String>,
}

fn read_existing_conversation_meta(path: &Path) -> Option<ExistingConversationMeta> {
    let raw = std::fs::read_to_string(path).ok()?;
    let parsed = parse_document("conversation.md", &raw, 0, &[]);
    let fm: serde_json::Value = serde_json::from_str(&parsed.frontmatter_json).ok()?;
    let map = fm.as_object()?;

    let get_str =
        |key: &str| -> Option<String> { map.get(key).and_then(|v| v.as_str()).map(str::to_string) };
    let revision_number = map
        .get("revision_number")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(1);

    Some(ExistingConversationMeta {
        session_id: get_str("session_id"),
        revision_id: get_str("revision_id"),
        revision_number,
        capture_hash: get_str("capture_hash"),
    })
}

fn resolve_conversation_target(
    vault_root: &Path,
    project_id: &str,
    base_slug: &str,
    candidate_rel: &str,
    session_id: &str,
) -> Result<(String, String, Option<ExistingConversationMeta>), AmbraError> {
    let abs = resolve_safe_vault_path(vault_root, candidate_rel)?;
    if !abs.exists() {
        return Ok((candidate_rel.to_string(), base_slug.to_string(), None));
    }

    if let Some(meta) = read_existing_conversation_meta(&abs) {
        if meta.session_id.as_deref() == Some(session_id) {
            return Ok((candidate_rel.to_string(), base_slug.to_string(), Some(meta)));
        }
    }

    let mut hasher = Sha256::new();
    hasher.update(session_id.as_bytes());
    let short_hash = &hex::encode(hasher.finalize())[..8];
    let disambiguated_slug =
        sanitize_vault_segment(&format!("{base_slug}-{short_hash}"), "web-ai", 80);
    let disambiguated_rel = format!("{project_id}/Web-AI/{disambiguated_slug}.md");
    let disambiguated_abs = resolve_safe_vault_path(vault_root, &disambiguated_rel)?;
    let existing = if disambiguated_abs.exists() {
        read_existing_conversation_meta(&disambiguated_abs)
    } else {
        None
    };
    Ok((disambiguated_rel, disambiguated_slug, existing))
}

fn compute_messages_hash(messages: &[NormalizedMessage]) -> String {
    let mut hasher = Sha256::new();
    for msg in messages {
        hasher.update(msg.role.as_bytes());
        hasher.update(b"\x1f");
        hasher.update(msg.content.replace("\r\n", "\n").as_bytes());
        hasher.update(b"\x1e");
    }
    hex::encode(hasher.finalize())
}

fn yaml_quote(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

#[allow(clippy::too_many_arguments)]
fn render_conversation_markdown(
    project_id: &str,
    session_id: &str,
    revision_id: &str,
    revision_number: u32,
    capture_hash: &str,
    title: &str,
    platform: &str,
    model: &str,
    source_url: &str,
    captured_at: &str,
    messages: &[NormalizedMessage],
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str("type: web-ai-conversation\n");
    out.push_str(&format!("project: {}\n", yaml_quote(project_id)));
    out.push_str(&format!("session_id: {}\n", yaml_quote(session_id)));
    out.push_str(&format!("revision_id: {}\n", yaml_quote(revision_id)));
    out.push_str(&format!("revision_number: {revision_number}\n"));
    out.push_str(&format!("capture_hash: {}\n", yaml_quote(capture_hash)));
    out.push_str(&format!("title: {}\n", yaml_quote(title)));
    out.push_str(&format!("platform: {}\n", yaml_quote(platform)));
    if !model.is_empty() {
        out.push_str(&format!("model: {}\n", yaml_quote(model)));
    }
    if !source_url.is_empty() {
        out.push_str(&format!("source_url: {}\n", yaml_quote(source_url)));
    }
    out.push_str(&format!("captured_at: {}\n", yaml_quote(captured_at)));
    out.push_str(&format!("message_count: {}\n", messages.len()));
    out.push_str("---\n\n");

    out.push_str(&format!("# {title}\n\n"));
    out.push_str(&format!("- 平台：{platform}\n"));
    if !model.is_empty() {
        out.push_str(&format!("- 模型：{model}\n"));
    }
    if !source_url.is_empty() {
        out.push_str(&format!("- 来源：{source_url}\n"));
    }
    out.push_str(&format!("- 会话 ID：{session_id}\n"));
    out.push_str(&format!("- 消息数：{}\n\n", messages.len()));
    out.push_str("## 对话记录\n\n");

    for (idx, msg) in messages.iter().enumerate() {
        let role_label = match msg.role.as_str() {
            "user" => "用户".to_string(),
            "assistant" => "AI 助手".to_string(),
            "tool" if !msg.tool_name.is_empty() => format!("工具（{}）", msg.tool_name),
            _ => "工具".to_string(),
        };
        out.push_str(&format!(
            "### {}. {} ({})\n\n{}\n\n",
            idx + 1,
            role_label,
            msg.timestamp,
            msg.content
        ));
        if !msg.file_references.is_empty() {
            out.push_str(&format!(
                "- 引用文件：{}\n\n",
                msg.file_references.join(", ")
            ));
        }
        if !msg.links.is_empty() {
            out.push_str(&format!("- 相关链接：{}\n\n", msg.links.join(", ")));
        }
        if !msg.attachments.is_empty() {
            out.push_str(&format!("- 附件：{}\n\n", msg.attachments.join(", ")));
        }
    }

    out
}

fn render_highlight_markdown(
    stream_id: &str,
    title: &str,
    url: &str,
    captured_at: &str,
    selection_text: &str,
    annotation: Option<&str>,
    tags: &[String],
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str("type: browser-highlight\n");
    out.push_str(&format!("stream_id: {}\n", yaml_quote(stream_id)));
    out.push_str(&format!("title: {}\n", yaml_quote(title)));
    out.push_str(&format!("url: {}\n", yaml_quote(url)));
    out.push_str(&format!("captured_at: {}\n", yaml_quote(captured_at)));
    if !tags.is_empty() {
        let quoted_tags: Vec<String> = tags.iter().map(|t| yaml_quote(t)).collect();
        out.push_str(&format!("tags: [{}]\n", quoted_tags.join(", ")));
    }
    out.push_str("---\n\n");

    out.push_str(&format!("# {title}\n\n"));
    if !url.is_empty() {
        out.push_str(&format!("- 来源：{url}\n\n"));
    }
    for line in selection_text.lines() {
        out.push_str(&format!("> {line}\n"));
    }
    if let Some(note) = annotation {
        out.push_str(&format!("\n## 批注\n\n{note}\n"));
    } else {
        out.push('\n');
    }

    out
}

fn redact_json_strings(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(s) => {
            *s = redact_secrets(s);
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                redact_json_strings(item);
            }
        }
        serde_json::Value::Object(map) => {
            for val in map.values_mut() {
                redact_json_strings(val);
            }
        }
        _ => {}
    }
}

fn write_text_atomic_path(target: &Path, content: &str) -> Result<(), AmbraError> {
    let tmp_path = target.with_extension("json.ambra.tmp");
    std::fs::write(&tmp_path, content.as_bytes()).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to write raw snapshot temp '{}': {e}",
            tmp_path.display()
        ))
    })?;
    std::fs::rename(&tmp_path, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        AmbraError::VaultIo(format!(
            "Failed to finalize raw snapshot '{}': {e}",
            target.display()
        ))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ambra_ai::MockAiClient;
    use ambra_core::AppPaths;
    use reqwest::StatusCode as ReqStatus;
    use tempfile::tempdir;

    use super::*;
    use crate::secrets::{MemoryKeyringStore, SecretStore};

    fn test_paths(base: &Path) -> AppPaths {
        let exe_dir = base.join("bin");
        let app_data = base.join("AppData");
        let local_app_data = base.join("LocalAppData");
        std::fs::create_dir_all(&exe_dir).unwrap();
        AppPaths::resolve(&exe_dir, &app_data, &local_app_data)
    }

    fn setup_state(base: &Path) -> (AppState, Arc<MemoryKeyringStore>) {
        let mock_ai = Arc::new(MockAiClient::with_embedding_dim(32));
        let keyring = Arc::new(MemoryKeyringStore::new());
        let state =
            AppState::load_or_init_with(test_paths(base), mock_ai, keyring.clone()).unwrap();
        (state, keyring)
    }

    async fn spawn_test_bridge(state: &AppState) -> String {
        let port = state.bind_and_spawn_bridge(0).await.unwrap();
        format!("http://127.0.0.1:{port}")
    }

    #[test]
    fn sanitizes_windows_reserved_chars_dots_and_device_names() {
        assert_eq!(sanitize_vault_segment("CON", "fallback", 80), "_CON");
        assert_eq!(
            sanitize_vault_segment("nul.txt", "fallback", 80),
            "_nul.txt"
        );
        assert_eq!(sanitize_vault_segment("LPT9", "fallback", 80), "_LPT9");
        assert_eq!(
            sanitize_vault_segment("../../bad:name*?.txt...", "fallback", 80),
            "bad-name-.txt"
        );
        assert_eq!(
            sanitize_vault_segment("   ...   ", "fallback", 80),
            "fallback"
        );
        assert_eq!(sanitize_vault_segment(".git", "fallback", 80), "git");
    }

    #[test]
    fn origin_validation_matches_extension_allowlist_and_constant_time_eq() {
        assert!(is_allowed_origin(""));
        assert!(is_allowed_origin("chrome-extension://abcdefghijklmnop"));
        assert!(is_allowed_origin("moz-extension://1234-abcd-5678/"));
        assert!(!is_allowed_origin("https://evil.example.com"));
        assert!(!is_allowed_origin("http://127.0.0.1:3000"));
        assert!(!is_allowed_origin("chrome-extension://bad_chars!"));

        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc", "abcd"));
    }

    #[tokio::test]
    async fn bridge_enforces_cors_auth_vault_503_and_18mb_body_limit() {
        let tmp = tempdir().unwrap();
        let (state, _) = setup_state(tmp.path());
        let base_url = spawn_test_bridge(&state).await;
        let info = state.bridge_connection_info().await.unwrap();
        assert!(info.running);
        assert!(info.token.len() >= 32);

        let client = reqwest::Client::new();

        // 1. GET /v1/status succeeds unauthenticated
        let status_res = client
            .get(format!("{base_url}/v1/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(status_res.status(), ReqStatus::OK);
        assert_eq!(
            status_res.headers().get("cache-control").unwrap(),
            "no-store"
        );
        let status_json: serde_json::Value = status_res.json().await.unwrap();
        assert_eq!(status_json["ok"], true);
        assert_eq!(status_json["service"], "ambra-web-ai-capture");
        assert_eq!(status_json["version"], 1);
        assert_eq!(status_json["pairingRequired"], true);

        // 2. Rejects non-extension Origin with 403
        let evil_res = client
            .get(format!("{base_url}/v1/status"))
            .header("Origin", "https://evil.example.com")
            .send()
            .await
            .unwrap();
        assert_eq!(evil_res.status(), ReqStatus::FORBIDDEN);

        // 3. Accepts extension OPTIONS preflight with Private Network header & Vary
        let ext_origin = "chrome-extension://abcdefghijklmnop";
        let preflight = client
            .request(reqwest::Method::OPTIONS, format!("{base_url}/v1/projects"))
            .header("Origin", ext_origin)
            .header("Access-Control-Request-Private-Network", "true")
            .send()
            .await
            .unwrap();
        assert_eq!(preflight.status(), ReqStatus::NO_CONTENT);
        assert_eq!(
            preflight
                .headers()
                .get("access-control-allow-origin")
                .unwrap(),
            ext_origin
        );
        assert_eq!(
            preflight
                .headers()
                .get("access-control-allow-private-network")
                .unwrap(),
            "true"
        );
        assert_eq!(
            preflight.headers().get("vary").unwrap(),
            "Origin, Access-Control-Request-Private-Network"
        );

        // 4. Rejects missing or wrong token with 401
        let unauth = client
            .get(format!("{base_url}/v1/projects"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), ReqStatus::UNAUTHORIZED);

        let wrong_tok = client
            .get(format!("{base_url}/v1/projects"))
            .header("Authorization", "Bearer wrong-token-000000000000000000")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_tok.status(), ReqStatus::UNAUTHORIZED);

        // 5. Valid token + no vault open returns 503
        let no_vault = client
            .get(format!("{base_url}/v1/projects"))
            .header("X-LifeOS-Token", &info.token)
            .send()
            .await
            .unwrap();
        assert_eq!(no_vault.status(), ReqStatus::SERVICE_UNAVAILABLE);
        let no_vault_json: serde_json::Value = no_vault.json().await.unwrap();
        assert_eq!(no_vault_json["ok"], false);
        assert_eq!(no_vault_json["error"], "No active Ambra vault opened");

        // 6. Oversized >18MB body returns 413
        let oversized = vec![b'a'; MAX_BODY_BYTES + 1024];
        let limit_res = client
            .post(format!("{base_url}/v1/highlights"))
            .header("Authorization", format!("Bearer {}", info.token))
            .header("Origin", ext_origin)
            .body(oversized)
            .send()
            .await
            .unwrap();
        assert_eq!(limit_res.status(), ReqStatus::PAYLOAD_TOO_LARGE);
        assert_eq!(
            limit_res
                .headers()
                .get("access-control-allow-origin")
                .unwrap(),
            ext_origin
        );

        // 7. Token regeneration immediately invalidates old token and accepts new token
        let regen = state.bridge_regenerate_token().await.unwrap();
        assert_ne!(regen.token, info.token);
        assert!(regen.token.len() >= 32);

        let old_res = client
            .get(format!("{base_url}/v1/projects"))
            .header("Authorization", format!("Bearer {}", info.token))
            .send()
            .await
            .unwrap();
        assert_eq!(old_res.status(), ReqStatus::UNAUTHORIZED);

        let new_res = client
            .get(format!("{base_url}/v1/projects"))
            .header("Authorization", format!("Bearer {}", regen.token))
            .send()
            .await
            .unwrap();
        assert_eq!(new_res.status(), ReqStatus::SERVICE_UNAVAILABLE);

        state.stop_bridge().await;
        assert!(!state.bridge_connection_info().await.unwrap().running);
    }

    #[tokio::test]
    async fn bridge_end_to_end_projects_conversations_highlights_and_redaction() {
        let tmp = tempdir().unwrap();
        let (state, keyring) = setup_state(tmp.path());
        let vault_dir = tmp.path().join("BridgeVault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        let base_url = spawn_test_bridge(&state).await;
        let info = state.bridge_connection_info().await.unwrap();
        assert_eq!(
            keyring.get_secret(BRIDGE_TOKEN_ACCOUNT).unwrap().as_deref(),
            Some(info.token.as_str())
        );

        let client = reqwest::Client::new();
        let auth_header = format!("Bearer {}", info.token);

        // 1. GET /v1/projects always includes Inbox
        let proj_list: serde_json::Value = client
            .get(format!("{base_url}/v1/projects"))
            .header("Authorization", &auth_header)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(proj_list["ok"], true);
        let projects = proj_list["projects"].as_array().unwrap();
        assert!(projects.iter().any(|p| p["id"] == "Inbox"));

        // 2. POST /v1/projects creates sanitized folder + README.md when goal provided
        let created_proj: serde_json::Value = client
            .post(format!("{base_url}/v1/projects"))
            .header("Authorization", &auth_header)
            .json(&serde_json::json!({
                "name": "Ambra: Research/Plan*",
                "goal": "Organize architecture specs"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(created_proj["ok"], true);
        let created_id = created_proj["project"]["id"].as_str().unwrap().to_string();
        assert_eq!(created_id, "Ambra- Research-Plan");
        assert!(vault_dir.join(&created_id).join("README.md").is_file());

        // 3. POST /v1/conversations: new -> duplicate -> append + secret redaction + raw .json
        let dummy_sk = format!("{}{}", "sk-test", "1234567890abcdefghijklmnop");
        let conv_payload = serde_json::json!({
            "projectId": created_id,
            "conversation": {
                "schema": "lifeos-ai-conversation-v1",
                "session": {
                    "id": "chatgpt-sess-001",
                    "title": "CON: Rust/Bridge*?.",
                    "platform": "ChatGPT",
                    "model": "gpt-4o",
                    "url": "https://chatgpt.com/c/sess-001"
                },
                "messages": [
                    { "id": "m1", "role": "user", "content": format!("Here is my key {dummy_sk}"), "timestamp": "2026-12-12T07:00:00Z" },
                    { "id": "m2", "role": "assistant", "content": "Never share API keys.", "timestamp": "2026-12-12T07:00:05Z" }
                ]
            },
            "options": {
                "retainRawSnapshot": true,
                "redactSecrets": true
            }
        });

        let c1: serde_json::Value = client
            .post(format!("{base_url}/v1/conversations"))
            .header("Authorization", &auth_header)
            .json(&conv_payload)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(c1["ok"], true);
        assert_eq!(c1["status"], "new");
        assert_eq!(c1["sessionId"], "chatgpt-sess-001");
        assert_eq!(c1["revisionId"], "rev-1");
        assert_eq!(c1["messageCount"], 2);
        let inbox_path = c1["inboxPath"].as_str().unwrap().to_string();
        assert!(inbox_path.ends_with(".md"));
        assert!(!inbox_path.contains(':'));

        let saved_md = std::fs::read_to_string(vault_dir.join(&inbox_path)).unwrap();
        assert!(!saved_md.contains(&dummy_sk));
        assert!(saved_md.contains("[REDACTED_API_KEY]"));

        let raw_json_path = vault_dir
            .join(inbox_path.trim_end_matches(".md"))
            .with_extension("json");
        assert!(raw_json_path.is_file());
        let saved_json = std::fs::read_to_string(&raw_json_path).unwrap();
        assert!(!saved_json.contains(&dummy_sk));

        // Duplicate capture returns status = "duplicate"
        let c2: serde_json::Value = client
            .post(format!("{base_url}/v1/conversations"))
            .header("Authorization", &auth_header)
            .json(&conv_payload)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(c2["ok"], true);
        assert_eq!(c2["status"], "duplicate");
        assert_eq!(c2["revisionId"], "rev-1");

        // Append capture returns status = "append" and rev-2
        let mut appended_payload = conv_payload.clone();
        appended_payload["conversation"]["messages"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "m3",
                "role": "user",
                "content": "Thanks, I rotated the key.",
                "timestamp": "2026-12-12T07:01:00Z"
            }));
        let c3: serde_json::Value = client
            .post(format!("{base_url}/v1/conversations"))
            .header("Authorization", &auth_header)
            .json(&appended_payload)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(c3["ok"], true);
        assert_eq!(c3["status"], "append");
        assert_eq!(c3["revisionId"], "rev-2");
        assert_eq!(c3["messageCount"], 3);

        // 4. POST /v1/highlights with path traversal / reserved chars + secret redaction
        let hl_res: serde_json::Value = client
            .post(format!("{base_url}/v1/highlights"))
            .header("X-LifeOS-Token", &info.token)
            .json(&serde_json::json!({
                "url": "https://example.com/post",
                "title": "../../CON:Sensitive*Title?",
                "selectionText": format!("Excerpt with secret {dummy_sk}"),
                "annotation": "Keep this note",
                "tags": ["rust", "#bridge"],
                "redactSecrets": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(hl_res["ok"], true);
        let stream_path = hl_res["streamPath"].as_str().unwrap();
        assert!(stream_path.starts_with("Inbox/Highlights/"));
        assert!(stream_path.ends_with(".md"));
        assert!(!stream_path.contains(".."));
        let hl_disk = std::fs::read_to_string(vault_dir.join(stream_path)).unwrap();
        assert!(!hl_disk.contains(&dummy_sk));
        assert!(hl_disk.contains("[REDACTED_API_KEY]"));
        assert!(hl_disk.contains("Keep this note"));

        // Verify indexed in VaultRepo FTS
        let hits = state
            .vault_search_hybrid(
                "Keep this note".to_string(),
                Some(5),
                Some(ambra_core::dto::SearchMode::Fts),
            )
            .await
            .unwrap();
        assert!(!hits.is_empty());

        // 5. Reject traversal / .git projectId cleanly
        let bad_proj = client
            .post(format!("{base_url}/v1/conversations"))
            .header("Authorization", &auth_header)
            .json(&serde_json::json!({
                "projectId": ".git",
                "conversation": { "messages": [{ "role": "user", "content": "hi" }] }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_proj.status(), ReqStatus::BAD_REQUEST);

        // 6. Distinct sessionId with same title disambiguates rather than overwriting
        let other_sess: serde_json::Value = client
            .post(format!("{base_url}/v1/conversations"))
            .header("Authorization", &auth_header)
            .json(&serde_json::json!({
                "projectId": created_id,
                "conversation": {
                    "session": {
                        "id": "chatgpt-sess-002",
                        "title": "CON: Rust/Bridge*?."
                    },
                    "messages": [
                        { "role": "user", "content": "Second distinct conversation" }
                    ]
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(other_sess["ok"], true);
        assert_eq!(other_sess["status"], "new");
        let second_path = other_sess["inboxPath"].as_str().unwrap();
        assert_ne!(second_path, inbox_path);
        assert!(vault_dir.join(second_path).is_file());

        // 7. Disabling browserBridge via settings patch stops the bridge cleanly
        state
            .update_config_with_patch(serde_json::json!({
                "browserBridge": { "enabled": false }
            }))
            .await
            .unwrap();
        assert!(!state.bridge_connection_info().await.unwrap().running);

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }

    #[tokio::test]
    async fn bridge_wire_compatibility_with_browser_extension_edge_cases() {
        let tmp = tempdir().unwrap();
        let (state, _) = setup_state(tmp.path());
        let vault_dir = tmp.path().join("WireVault");
        state
            .open_vault_runtime(&vault_dir, true, None)
            .await
            .unwrap();

        let base_url = spawn_test_bridge(&state).await;
        let info = state.bridge_connection_info().await.unwrap();
        let client = reqwest::Client::new();
        let moz_origin = "moz-extension://1234abcd-5678-ef90-1234-567890abcdef";

        // 1. Minimal highlight payload matching service-worker.js (no annotation, no tags) + moz-extension CORS
        let hl_res = client
            .post(format!("{base_url}/v1/highlights"))
            .header("Origin", moz_origin)
            .header("Authorization", format!("Bearer {}", info.token))
            .json(&serde_json::json!({
                "url": "https://example.org/article",
                "title": "Extension Selection",
                "selectionText": "Selected paragraph from service worker",
                "redactSecrets": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(hl_res.status(), ReqStatus::OK);
        assert_eq!(
            hl_res.headers().get("access-control-allow-origin").unwrap(),
            moz_origin
        );
        let hl_json: serde_json::Value = hl_res.json().await.unwrap();
        assert_eq!(hl_json["ok"], true);
        assert!(hl_json["streamId"].as_str().is_some());
        assert!(hl_json["knowledgePath"].as_str().is_some());

        // 2. Conversation payload matching popup.js with tool role filtering & object fileReferences
        let conv_res = client
            .post(format!("{base_url}/v1/conversations"))
            .header("Origin", moz_origin)
            .header("X-LifeOS-Token", &info.token)
            .json(&serde_json::json!({
                "projectId": "Inbox",
                "conversation": {
                    "session": {
                        "id": "claude-wire-1",
                        "title": "中文会话 Wire Test",
                        "platformId": "claude"
                    },
                    "messages": [
                        {
                            "role": "user",
                            "content": "Check file ref",
                            "fileReferences": [{ "path": "src/main.rs" }]
                        },
                        {
                            "role": "tool",
                            "toolName": "read_file",
                            "content": "SHOULD_BE_OMITTED_WHEN_INCLUDE_TOOL_CALLS_FALSE"
                        },
                        {
                            "role": "assistant",
                            "content": "Looks good.",
                            "links": ["https://docs.rs"]
                        }
                    ]
                },
                "options": {
                    "includeToolCalls": false,
                    "includeFileReferences": true,
                    "retainRawSnapshot": false,
                    "redactSecrets": true
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(conv_res.status(), ReqStatus::OK);
        let conv_json: serde_json::Value = conv_res.json().await.unwrap();
        assert_eq!(conv_json["ok"], true);
        assert_eq!(conv_json["status"], "new");
        assert_eq!(conv_json["messageCount"], 2);
        let inbox_path = conv_json["inboxPath"].as_str().unwrap();
        let md = std::fs::read_to_string(vault_dir.join(inbox_path)).unwrap();
        assert!(md.contains("src/main.rs"));
        assert!(!md.contains("SHOULD_BE_OMITTED_WHEN_INCLUDE_TOOL_CALLS_FALSE"));
        assert!(!vault_dir
            .join(inbox_path.trim_end_matches(".md"))
            .with_extension("json")
            .exists());

        let taken = state.active_vault.write().await.take();
        if let Some(mut rt) = taken {
            rt.shutdown();
            rt.db.flush().await.unwrap();
        }
    }
}
