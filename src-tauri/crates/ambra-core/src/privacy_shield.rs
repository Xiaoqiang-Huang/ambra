//! Client-side bidirectional privacy shield for cloud LLM APIs.
//!
//! Architecture adapted from Magpie's battle-tested redaction design:
//! - Deterministic in-memory HMAC-SHA256 placeholders (`{{KIND_xxxxxxxx}}`) so repeated turns
//!   keep identical prefixes and preserve cloud vendor prompt caching.
//! - Shape-preserving stand-ins for OS username paths (`C:\Users\qmzvkrta`) and public IPv4
//!   addresses (`public-ip-xxxxxxxx`) so models never mistake braces for template/temp folders
//!   or treat documentation CIDRs as private LAN addresses.
//! - High-precision rules with checksum validation (GB 11643-1999 Chinese ID cards, Luhn bank
//!   cards), Chinese name context + non-name dictionary filtering, and technical-ID exemption
//!   (UUIDs, 32+ hex digests, non-credential field names like `cache_key` / `next_page_token`).
//! - Streaming SSE cross-chunk unmasking (`StreamUnmasker`) that holds only a tiny candidate tail
//!   across chunk boundaries without adding latency to normal tokens.
//! - Plaintext-free audit ring buffer (never stores raw sensitive values on disk or in audit logs).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::Ipv4Addr;
use std::sync::{OnceLock, RwLock};

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::{AiProviderKind, AiSlotConfig, PrivacyRedactionConfig};

const MAX_MAPPING_ENTRIES: usize = 8192;
const MAX_AUDIT_ENTRIES: usize = 100;
const BASE32_LOWER: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
const IP_STANDIN_PREFIX: &str = "public-ip-";

/// Classification of a detected sensitive value.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RedactKind {
    PrivateKey,
    ApiKey,
    Token,
    Password,
    Secret,
    Email,
    Phone,
    IdCard,
    BankCard,
    Person,
    Ip,
    Username,
    Term,
}

impl RedactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PrivateKey => "PRIVATE_KEY",
            Self::ApiKey => "API_KEY",
            Self::Token => "TOKEN",
            Self::Password => "PASSWORD",
            Self::Secret => "SECRET",
            Self::Email => "EMAIL",
            Self::Phone => "PHONE",
            Self::IdCard => "ID_CARD",
            Self::BankCard => "BANK_CARD",
            Self::Person => "PERSON",
            Self::Ip => "IP",
            Self::Username => "USERNAME",
            Self::Term => "TERM",
        }
    }
}

/// Action taken for a detected sensitive span.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RedactAction {
    Mask,
    Block,
}

/// Detected span inside a UTF-8 string (byte offsets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensitiveSpan {
    pub start: usize,
    pub end: usize,
    pub kind: RedactKind,
    pub action: RedactAction,
}

/// Plaintext-free summary of a single masked item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RedactionHitDto {
    pub kind: String,
    pub placeholder: String,
    pub action: RedactAction,
    pub hint: String,
    pub char_len: usize,
}

/// Result of masking a piece of text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MaskTextResult {
    pub masked: String,
    pub hits: Vec<RedactionHitDto>,
    pub blocked: bool,
    pub block_reason: Option<String>,
}

/// Plaintext-free audit entry recorded for Settings → Privacy visibility.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RedactionAuditEntry {
    pub timestamp: String,
    pub slot: String,
    pub provider: String,
    pub masked_count: usize,
    pub image_blackout_boxes: usize,
    pub blocked: bool,
    pub kinds: BTreeMap<String, usize>,
    pub hints: Vec<String>,
}

/// Returns `true` when the AI slot points to local inference (`Disabled`, Ollama with empty
/// default URL, or any loopback host `localhost` / `127.0.0.1` / `::1` / `0.0.0.0` / `*.localhost`)
/// so cloud redaction is bypassed. Remote Ollama servers (e.g. cloud GPU endpoints) are NOT treated
/// as local and still receive full text redaction + OCR blackout.
pub fn is_local_ai_endpoint(slot: &AiSlotConfig) -> bool {
    if matches!(slot.provider, AiProviderKind::Disabled) {
        return true;
    }
    let trimmed = slot.base_url.trim();
    if trimmed.is_empty() {
        return matches!(slot.provider, AiProviderKind::Ollama);
    }
    let after_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let authority = after_scheme.split('/').next().unwrap_or("");
    let host_part = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if host_part.starts_with('[') {
        host_part
            .trim_start_matches('[')
            .split(']')
            .next()
            .unwrap_or("")
    } else {
        host_part.split(':').next().unwrap_or("")
    };
    let lower = host.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "localhost" | "127.0.0.1" | "::1" | "0.0.0.0"
    ) || lower.ends_with(".localhost")
}

#[derive(Default)]
struct ShieldState {
    /// placeholder / stand-in -> original plaintext (in-memory only!)
    placeholder_to_value: HashMap<String, String>,
    /// stand-in tokens (e.g. `public-ip-xxxx`, `qmzvkrta`) -> (kind, original)
    standins: HashMap<String, (RedactKind, String)>,
    /// previously masked plaintext values -> kind (for cross-turn known-value recall)
    known_values: HashMap<String, RedactKind>,
    /// access clock for LRU eviction
    used: HashMap<String, u64>,
    clock: u64,
    /// plaintext-free audit log
    audit: VecDeque<RedactionAuditEntry>,
}

/// Thread-safe, process-scoped bidirectional privacy shield.
pub struct PrivacyShield {
    hmac_key: [u8; 32],
    state: RwLock<ShieldState>,
}

impl std::fmt::Debug for PrivacyShield {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrivacyShield").finish_non_exhaustive()
    }
}

impl Default for PrivacyShield {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivacyShield {
    pub fn new() -> Self {
        // Generate an unpredictable per-process 32-byte key using timestamp + ULID + stack addr.
        let mut hasher = Sha256::new();
        hasher.update(ulid::Ulid::new().to_bytes());
        hasher.update(ulid::Ulid::new().to_bytes());
        hasher.update(std::process::id().to_le_bytes());
        hasher.update(Utc::now().timestamp_nanos_opt().unwrap_or(0).to_le_bytes());
        let digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest[..32]);
        Self {
            hmac_key: key,
            state: RwLock::new(ShieldState::default()),
        }
    }

    /// Detects sensitive spans in `input` according to `cfg` (used by both text masking and OCR blackout).
    pub fn find_sensitive_spans(
        &self,
        input: &str,
        cfg: &PrivacyRedactionConfig,
    ) -> Vec<SensitiveSpan> {
        if !cfg.enabled || input.is_empty() {
            return Vec::new();
        }
        let allow_lower: HashSet<String> = cfg
            .allowlist
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        let mut spans = Vec::new();

        // 1. User custom sensitive words (highest priority, respects allowlist)
        for word in &cfg.custom_words {
            let trimmed = word.trim();
            if trimmed.chars().count() < 2 {
                continue;
            }
            if allow_lower.contains(&trimmed.to_ascii_lowercase()) {
                continue;
            }
            find_custom_word_spans(input, trimmed, &mut spans);
        }

        // 2. Secrets (PEM private keys, vendor API keys, JWT, URL creds, config assignments, CJK passwords)
        if cfg.redact_secrets {
            find_secret_spans(input, cfg.block_private_keys, &mut spans);
        }

        // 3. Personal PII (emails, phones, GB11643 IDs, Luhn bank cards, OS usernames, public IPs, Chinese names)
        if cfg.redact_personal {
            find_personal_spans(input, &mut spans);
        }

        // 4. Previously masked known values ("known recall" across turns)
        if let Ok(guard) = self.state.read() {
            if !guard.known_values.is_empty() {
                for (val, kind) in &guard.known_values {
                    if val.chars().count() < 4 || allow_lower.contains(&val.to_ascii_lowercase()) {
                        continue;
                    }
                    if !kind_enabled(*kind, cfg) {
                        continue;
                    }
                    find_exact_known_spans(input, val, *kind, &mut spans);
                }
            }
        }

        // Filter out allowlist hits, already-masked placeholders/standins, and personal spans inside technical IDs.
        let existing_standins: Vec<String> = self
            .state
            .read()
            .map(|g| g.standins.keys().cloned().collect())
            .unwrap_or_default();

        spans.retain(|sp| {
            if sp.start >= sp.end || sp.end > input.len() {
                return false;
            }
            let raw = &input[sp.start..sp.end];
            if allow_lower.contains(&raw.trim().to_ascii_lowercase()) {
                return false;
            }
            // Never re-mask an existing placeholder `{{...}}` or stand-in
            if is_inside_existing_placeholder(input, sp.start, sp.end) {
                return false;
            }
            if existing_standins
                .iter()
                .any(|st| raw.eq_ignore_ascii_case(st))
            {
                return false;
            }
            // Technical ID exemption (UUID / >=32 hex digest) for non-custom, non-secret rules
            if sp.kind != RedactKind::Term
                && !matches!(
                    sp.kind,
                    RedactKind::PrivateKey
                        | RedactKind::ApiKey
                        | RedactKind::Token
                        | RedactKind::Password
                )
                && is_inside_technical_id(input, sp.start, sp.end)
            {
                return false;
            }
            true
        });

        resolve_overlapping_spans(spans)
    }

    /// Masks sensitive spans in `input` and stores the reversible mapping in memory only.
    pub fn mask_text(&self, input: &str, cfg: &PrivacyRedactionConfig) -> MaskTextResult {
        let spans = self.find_sensitive_spans(input, cfg);
        if spans.is_empty() {
            return MaskTextResult {
                masked: input.to_string(),
                hits: Vec::new(),
                blocked: false,
                block_reason: None,
            };
        }

        let mut out = String::with_capacity(input.len() + spans.len() * 16);
        let mut cursor = 0usize;
        let mut hits = Vec::with_capacity(spans.len());
        let mut blocked = false;
        let mut block_reason = None;

        for sp in spans {
            out.push_str(&input[cursor..sp.start]);
            let value = &input[sp.start..sp.end];
            let placeholder = self.register_placeholder(sp.kind, value, cfg.shape_preserving);
            let (hint, char_len) = build_safe_hint(sp.kind, value);
            if sp.action == RedactAction::Block && !blocked {
                blocked = true;
                block_reason = Some(format!(
                    "隐私脱敏已拦截本次云端请求：检测到高危 {}（{}），未向云端发送任何数据。",
                    sp.kind.as_str(),
                    hint
                ));
            }
            out.push_str(&placeholder);
            hits.push(RedactionHitDto {
                kind: sp.kind.as_str().to_string(),
                placeholder,
                action: sp.action,
                hint,
                char_len,
            });
            cursor = sp.end;
        }
        out.push_str(&input[cursor..]);

        MaskTextResult {
            masked: out,
            hits,
            blocked,
            block_reason,
        }
    }

    /// Restores all placeholders and shape-preserving stand-ins in `text`.
    pub fn unmask_text(&self, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        let Ok(guard) = self.state.read() else {
            return text.to_string();
        };
        if guard.placeholder_to_value.is_empty() {
            return text.to_string();
        }

        let mut current = text.to_string();

        // Pass 1: Restore `{{KIND_xxxxxxxx}}` exact placeholders
        if current.contains("{{") {
            let re = placeholder_regex();
            current = re
                .replace_all(&current, |caps: &regex::Captures<'_>| {
                    let full = &caps[0];
                    guard
                        .placeholder_to_value
                        .get(full)
                        .cloned()
                        .unwrap_or_else(|| full.to_string())
                })
                .into_owned();
        }

        // Pass 2: Restore shape-preserving stand-ins (public-ip-xxxxxxxx & username stand-ins)
        if !guard.standins.is_empty() {
            for (standin, (kind, original)) in &guard.standins {
                current = replace_standin_case_insensitive(&current, standin, original, *kind);
            }
        }

        current
    }

    /// Recursively masks string values in a JSON value (e.g., tool call arguments).
    pub fn mask_json_value(
        &self,
        val: &serde_json::Value,
        cfg: &PrivacyRedactionConfig,
    ) -> (serde_json::Value, Vec<RedactionHitDto>, Option<String>) {
        let mut all_hits = Vec::new();
        let mut block_reason = None;
        let out = self.mask_json_inner(val, cfg, &mut all_hits, &mut block_reason);
        (out, all_hits, block_reason)
    }

    fn mask_json_inner(
        &self,
        val: &serde_json::Value,
        cfg: &PrivacyRedactionConfig,
        hits: &mut Vec<RedactionHitDto>,
        block_reason: &mut Option<String>,
    ) -> serde_json::Value {
        match val {
            serde_json::Value::String(s) => {
                let res = self.mask_text(s, cfg);
                hits.extend(res.hits);
                if block_reason.is_none() {
                    *block_reason = res.block_reason;
                }
                serde_json::Value::String(res.masked)
            }
            serde_json::Value::Array(arr) => serde_json::Value::Array(
                arr.iter()
                    .map(|v| self.mask_json_inner(v, cfg, hits, block_reason))
                    .collect(),
            ),
            serde_json::Value::Object(map) => {
                let mut next = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    next.insert(k.clone(), self.mask_json_inner(v, cfg, hits, block_reason));
                }
                serde_json::Value::Object(next)
            }
            other => other.clone(),
        }
    }

    /// Recursively restores placeholders in a JSON value (e.g., cloud tool call arguments).
    pub fn unmask_json_value(&self, val: &serde_json::Value) -> serde_json::Value {
        match val {
            serde_json::Value::String(s) => serde_json::Value::String(self.unmask_text(s)),
            serde_json::Value::Array(arr) => {
                serde_json::Value::Array(arr.iter().map(|v| self.unmask_json_value(v)).collect())
            }
            serde_json::Value::Object(map) => {
                let mut next = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    next.insert(k.clone(), self.unmask_json_value(v));
                }
                serde_json::Value::Object(next)
            }
            other => other.clone(),
        }
    }

    /// Records a plaintext-free audit entry for Settings visibility.
    pub fn record_audit(
        &self,
        slot: &str,
        provider: &str,
        hits: &[RedactionHitDto],
        image_blackout_boxes: usize,
        blocked: bool,
    ) {
        self.record_audit_with_notes(slot, provider, hits, image_blackout_boxes, blocked, &[]);
    }

    /// Records a plaintext-free audit entry including optional diagnostic/OCR notes
    /// (ensuring image OCR inspections and fail-closed blocks are always visible in Settings).
    pub fn record_audit_with_notes(
        &self,
        slot: &str,
        provider: &str,
        hits: &[RedactionHitDto],
        image_blackout_boxes: usize,
        blocked: bool,
        extra_hints: &[String],
    ) {
        if hits.is_empty() && image_blackout_boxes == 0 && !blocked && extra_hints.is_empty() {
            return;
        }
        let mut kinds = BTreeMap::new();
        let mut hints = Vec::new();
        let mut seen_hints = HashSet::new();
        for h in hits {
            *kinds.entry(h.kind.clone()).or_insert(0) += 1;
            let label = format!("{} ({})", h.kind, h.hint);
            if hints.len() < 8 && seen_hints.insert(label.clone()) {
                hints.push(label);
            }
        }
        if image_blackout_boxes > 0 {
            *kinds.entry("IMAGE_OCR_BLACKOUT".to_string()).or_insert(0) += image_blackout_boxes;
        }
        for note in extra_hints {
            let trimmed = note.trim();
            if !trimmed.is_empty() && hints.len() < 8 && seen_hints.insert(trimmed.to_string()) {
                hints.push(trimmed.to_string());
            }
        }
        let entry = RedactionAuditEntry {
            timestamp: Utc::now().to_rfc3339(),
            slot: slot.to_string(),
            provider: provider.to_string(),
            masked_count: hits.len(),
            image_blackout_boxes,
            blocked,
            kinds,
            hints,
        };
        if let Ok(mut guard) = self.state.write() {
            guard.audit.push_front(entry);
            while guard.audit.len() > MAX_AUDIT_ENTRIES {
                guard.audit.pop_back();
            }
        }
    }

    /// Returns recent plaintext-free audit entries (newest first).
    pub fn list_audit(&self) -> Vec<RedactionAuditEntry> {
        self.state
            .read()
            .map(|g| g.audit.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_audit(&self) {
        if let Ok(mut guard) = self.state.write() {
            guard.audit.clear();
        }
    }

    /// Computes how many trailing bytes of `s` could be the incomplete start of a placeholder
    /// (`{{...}}`) or active shape-preserving stand-in (`public-ip-xxxxxxxx`, username stand-in).
    pub fn partial_tail_len(&self, s: &str) -> usize {
        if s.is_empty() {
            return 0;
        }
        let mut best = brace_placeholder_tail_len(s);

        if let Ok(guard) = self.state.read() {
            if !guard.standins.is_empty() {
                let lower = s.to_ascii_lowercase();
                for standin in guard.standins.keys() {
                    let max_k = (standin.len().saturating_sub(1)).min(lower.len());
                    for k in (best + 1..=max_k).rev() {
                        if lower.ends_with(&standin[..k]) {
                            best = k;
                            break;
                        }
                    }
                }
            }
        }

        // Ensure we never split a UTF-8 codepoint boundary.
        let mut start = s.len().saturating_sub(best);
        while start < s.len() && !s.is_char_boundary(start) {
            start += 1;
        }
        s.len().saturating_sub(start)
    }

    fn register_placeholder(
        &self,
        kind: RedactKind,
        value: &str,
        shape_preserving: bool,
    ) -> String {
        let token = if shape_preserving && kind == RedactKind::Username {
            self.make_username_standin(value)
        } else if shape_preserving && kind == RedactKind::Ip {
            self.make_ip_standin(value)
        } else {
            self.make_brace_placeholder(kind, value)
        };

        if let Ok(mut guard) = self.state.write() {
            if guard.placeholder_to_value.len() >= MAX_MAPPING_ENTRIES
                && !guard.placeholder_to_value.contains_key(&token)
            {
                evict_oldest_half(&mut guard);
            }
            guard
                .placeholder_to_value
                .entry(token.clone())
                .or_insert_with(|| value.to_string());
            if shape_preserving && matches!(kind, RedactKind::Username | RedactKind::Ip) {
                guard
                    .standins
                    .entry(token.clone())
                    .or_insert_with(|| (kind, value.to_string()));
            }
            if !matches!(kind, RedactKind::Username | RedactKind::Ip) && value.chars().count() >= 4
            {
                guard.known_values.entry(value.to_string()).or_insert(kind);
            }
            guard.clock += 1;
            let now = guard.clock;
            guard.used.insert(token.clone(), now);
        }

        token
    }

    fn make_brace_placeholder(&self, kind: RedactKind, value: &str) -> String {
        let tag = hmac_sha256(
            &self.hmac_key,
            &[kind.as_str().as_bytes(), b"\0", value.as_bytes()],
        );
        let mut code = String::with_capacity(8);
        for &b in &tag[..8] {
            code.push(BASE32_LOWER[(b as usize) & 31] as char);
        }
        format!("{{{{{}_{code}}}}}", kind.as_str())
    }

    fn make_username_standin(&self, value: &str) -> String {
        let tag = hmac_sha256(&self.hmac_key, &[b"user\0", value.as_bytes()]);
        let mut out = String::with_capacity(8);
        for &b in &tag[..8] {
            out.push((b'a' + (b % 26)) as char);
        }
        out
    }

    fn make_ip_standin(&self, value: &str) -> String {
        let tag = hmac_sha256(&self.hmac_key, &[b"ip\0", value.as_bytes()]);
        let mut out = String::with_capacity(IP_STANDIN_PREFIX.len() + 8);
        out.push_str(IP_STANDIN_PREFIX);
        for &b in &tag[..8] {
            out.push((b'a' + (b % 26)) as char);
        }
        out
    }
}

/// Stateful streaming SSE delta unmasker: holds only the minimal candidate tail across chunks
/// so placeholders like `{{API_KEY_k3v9x2mq}}` split across two SSE events still restore whole.
pub struct StreamUnmasker<'a> {
    shield: &'a PrivacyShield,
    pending: String,
}

impl<'a> StreamUnmasker<'a> {
    pub fn new(shield: &'a PrivacyShield) -> Self {
        Self {
            shield,
            pending: String::new(),
        }
    }

    pub fn push(&mut self, delta: &str) -> String {
        if delta.is_empty() {
            return String::new();
        }
        self.pending.push_str(delta);
        let tail_len = self.shield.partial_tail_len(&self.pending);
        let split_at = self.pending.len().saturating_sub(tail_len);
        if split_at == 0 {
            return String::new();
        }
        let ready = self.pending[..split_at].to_string();
        let rest = self.pending[split_at..].to_string();
        self.pending = rest;
        self.shield.unmask_text(&ready)
    }

    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let tail = std::mem::take(&mut self.pending);
        self.shield.unmask_text(&tail)
    }
}

/* ---------- Internal helpers, rules, checksums & anti-false-positive guards ---------- */

fn hmac_sha256(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..32 {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    for p in parts {
        inner.update(p);
    }
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let digest = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest[..32]);
    out
}

fn evict_oldest_half(state: &mut ShieldState) {
    let mut entries: Vec<(String, u64)> = state.used.iter().map(|(k, &v)| (k.clone(), v)).collect();
    entries.sort_by_key(|(_, ts)| *ts);
    let drop_count = entries.len() / 2;
    for (token, _) in entries.into_iter().take(drop_count) {
        if let Some(orig) = state.placeholder_to_value.remove(&token) {
            state.known_values.remove(&orig);
        }
        state.standins.remove(&token);
        state.used.remove(&token);
    }
}

fn placeholder_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{[A-Z_]{2,20}_[a-z2-7]{8}\}\}").expect("valid regex"))
}

fn brace_placeholder_tail_len(s: &str) -> usize {
    // Check if the end of `s` is an incomplete `{{KIND_xxxxxxxx}}` (max 34 chars).
    let max_lookback = 36usize.min(s.len());
    let mut start = s.len() - max_lookback;
    while start < s.len() && !s.is_char_boundary(start) {
        start += 1;
    }
    let slice = &s[start..];
    if let Some(pos) = slice.rfind("{{") {
        let candidate = &slice[pos..];
        if !candidate.contains("}}")
            && candidate
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'{' || b == b'}')
        {
            return candidate.len();
        }
    }
    if slice.ends_with('{') {
        return 1;
    }
    0
}

fn is_inside_existing_placeholder(input: &str, start: usize, end: usize) -> bool {
    for m in placeholder_regex().find_iter(input) {
        if start < m.end() && end > m.start() {
            return true;
        }
    }
    false
}

fn kind_enabled(kind: RedactKind, cfg: &PrivacyRedactionConfig) -> bool {
    match kind {
        RedactKind::PrivateKey
        | RedactKind::ApiKey
        | RedactKind::Token
        | RedactKind::Password
        | RedactKind::Secret => cfg.redact_secrets,
        RedactKind::Email
        | RedactKind::Phone
        | RedactKind::IdCard
        | RedactKind::BankCard
        | RedactKind::Person
        | RedactKind::Ip
        | RedactKind::Username => cfg.redact_personal,
        RedactKind::Term => true,
    }
}

fn build_safe_hint(kind: RedactKind, value: &str) -> (String, usize) {
    let chars: Vec<char> = value.chars().collect();
    let len = chars.len();
    if len <= 2 {
        return (format!("{len} chars"), len);
    }
    let prefix_len = if matches!(kind, RedactKind::ApiKey | RedactKind::Token) && len >= 16 {
        let mut k = 0usize;
        for &c in chars.iter().take(4) {
            if !c.is_ascii_alphanumeric() && c != '-' && c != '_' {
                break;
            }
            k += 1;
            if c == '-' || c == '_' {
                break;
            }
        }
        k.max(1)
    } else {
        1
    };
    let head: String = chars.iter().take(prefix_len).collect();
    (format!("{head}…, {len} chars"), len)
}

fn replace_standin_case_insensitive(
    text: &str,
    standin: &str,
    original: &str,
    kind: RedactKind,
) -> String {
    let lower = text.to_ascii_lowercase();
    let needle = standin.to_ascii_lowercase();
    if !lower.contains(&needle) {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find(&needle) {
        let a = pos + rel;
        let z = a + needle.len();
        pos = a + 1;
        if kind == RedactKind::Ip && !is_whole_addr_boundary(bytes, a, z) {
            continue;
        }
        if kind == RedactKind::Username && !is_whole_ascii_word(bytes, a, z) {
            continue;
        }
        out.push_str(&text[last..a]);
        out.push_str(original);
        last = z;
        pos = z;
    }
    if last == 0 {
        return text.to_string();
    }
    out.push_str(&text[last..]);
    out
}

fn is_whole_addr_boundary(b: &[u8], a: usize, z: usize) -> bool {
    let left_bad = a > 0 && (is_host_byte(b[a - 1]) || b[a - 1] == b'.');
    let right_bad = z < b.len() && is_host_byte(b[z]);
    let right_dot_host = z + 1 < b.len() && b[z] == b'.' && is_host_byte(b[z + 1]);
    !left_bad && !right_bad && !right_dot_host
}

fn is_whole_ascii_word(b: &[u8], a: usize, z: usize) -> bool {
    let left_bad = a > 0 && (b[a - 1].is_ascii_alphanumeric() || b[a - 1] == b'_');
    let right_bad = z < b.len() && (b[z].is_ascii_alphanumeric() || b[z] == b'_');
    !left_bad && !right_bad
}

fn is_host_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

fn is_token_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

fn is_hex_or_hyphen(c: u8) -> bool {
    c == b'-' || c.is_ascii_hexdigit()
}

fn is_inside_technical_id(s: &str, a: usize, b: usize) -> bool {
    let bytes = s.as_bytes();
    let mut l = a;
    while l > 0 && is_hex_or_hyphen(bytes[l - 1]) {
        l -= 1;
    }
    let mut r = b;
    while r < bytes.len() && is_hex_or_hyphen(bytes[r]) {
        r += 1;
    }
    while l < r && bytes[l] == b'-' {
        l += 1;
    }
    while r > l && bytes[r - 1] == b'-' {
        r -= 1;
    }
    if a < l || b > r {
        return false;
    }
    let token = &s[l..r];
    if is_uuid(token) {
        return true;
    }
    // 32+ continuous hex characters (e.g. MD5/SHA256/git commit)
    if token.len() >= 32 && !token.contains('-') {
        return true;
    }
    false
}

fn is_uuid(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
            .expect("valid uuid regex")
    });
    re.is_match(s)
}

fn is_non_credential_field_name(field_name: &str) -> bool {
    let lower = field_name.to_ascii_lowercase();
    if lower.ends_with("_id")
        || lower.ends_with("id") && lower.len() > 2 && field_name.ends_with("Id")
        || lower.ends_with("_uuid")
        || lower.ends_with("_hash")
        || lower.ends_with("_digest")
    {
        return true;
    }
    for word in [
        "cache",
        "next_page",
        "nextpage",
        "page_token",
        "pagetoken",
        "cursor",
        "csrf",
        "xsrf",
        "idempotency",
        "trace",
        "request_id",
        "checksum",
        "fingerprint",
        "etag",
        "commit",
        "public_key",
        "publickey",
        "sort_key",
        "object_key",
    ] {
        if lower.contains(word) {
            return true;
        }
    }
    false
}

fn find_custom_word_spans(input: &str, word: &str, out: &mut Vec<SensitiveSpan>) {
    let ascii_word = word.is_ascii();
    let lower_input = input.to_ascii_lowercase();
    let lower_word = word.to_ascii_lowercase();
    let haystack = if ascii_word { &lower_input } else { input };
    let needle = if ascii_word { &lower_word } else { word };
    let mut pos = 0usize;
    while let Some(rel) = haystack[pos..].find(needle) {
        let start = pos + rel;
        let end = start + needle.len();
        pos = end;
        if ascii_word && !is_whole_ascii_word(input.as_bytes(), start, end) {
            continue;
        }
        out.push(SensitiveSpan {
            start,
            end,
            kind: RedactKind::Term,
            action: RedactAction::Mask,
        });
    }
}

fn find_exact_known_spans(input: &str, val: &str, kind: RedactKind, out: &mut Vec<SensitiveSpan>) {
    let ascii = val.is_ascii();
    let mut pos = 0usize;
    while let Some(rel) = input[pos..].find(val) {
        let start = pos + rel;
        let end = start + val.len();
        pos = end;
        if ascii && !is_whole_ascii_word(input.as_bytes(), start, end) {
            continue;
        }
        out.push(SensitiveSpan {
            start,
            end,
            kind,
            action: RedactAction::Mask,
        });
    }
}

fn find_secret_spans(input: &str, block_private_keys: bool, out: &mut Vec<SensitiveSpan>) {
    struct SecretRule {
        kind: RedactKind,
        re: Regex,
        group: usize,
        bound_token: bool,
    }
    static RULES: OnceLock<Vec<SecretRule>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        vec![
            SecretRule {
                kind: RedactKind::PrivateKey,
                re: Regex::new(
                    r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY(?: BLOCK)?-----[\s\S]+?-----END (?:[A-Z0-9]+ )*PRIVATE KEY(?: BLOCK)?-----",
                )
                .unwrap(),
                group: 0,
                bound_token: false,
            },
            SecretRule {
                kind: RedactKind::ApiKey,
                re: Regex::new(
                    r"(?:sk-(?:ant-|proj-|or-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}|[a-z]{2,4}_sk_[A-Za-z0-9_-]{20,}|ark-[A-Za-z0-9][A-Za-z0-9_-]{15,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,}|glpat-[A-Za-z0-9_-]{20,}|AIza[0-9A-Za-z_-]{35}|xox[abposr]-[0-9A-Za-z-]{10,}|(?:sk|rk)_live_[0-9A-Za-z]{20,}|(?:AKIA|ASIA)[0-9A-Z]{16}|hf_[A-Za-z0-9]{30,}|gsk_[A-Za-z0-9]{40,}|xai-[A-Za-z0-9]{40,}|npm_[A-Za-z0-9]{36}|pypi-[A-Za-z0-9_-]{50,}|cf(?:ut|at|k|oat)_[A-Za-z0-9_-]{40,}|SG\.[A-Za-z0-9_-]{22}\.[A-Za-z0-9_-]{43})",
                )
                .unwrap(),
                group: 0,
                bound_token: true,
            },
            SecretRule {
                kind: RedactKind::Token,
                re: Regex::new(r"eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}")
                    .unwrap(),
                group: 0,
                bound_token: true,
            },
            SecretRule {
                kind: RedactKind::Token,
                re: Regex::new(r"(?i)bearer\s+([A-Za-z0-9._\-]{16,})").unwrap(),
                group: 1,
                bound_token: true,
            },
            SecretRule {
                kind: RedactKind::Password,
                re: Regex::new(
                    r#"[A-Za-z][A-Za-z0-9+.-]*://[^\s:@/?#"'<>]*:([^\s@/?#"'<>]{3,})@"#,
                )
                .unwrap(),
                group: 1,
                bound_token: false,
            },
            // CJK natural language password/secret declarations: 密码：xxx / 密钥为 xxx / 口令是 xxx
            SecretRule {
                kind: RedactKind::Password,
                re: Regex::new(
                    r#"(?:密码|口令|登录密码|开机密码|支付密码|密钥|秘钥|令牌)\s*(?:[:：=]|为|是)\s*["'“「]?([A-Za-z0-9_\-/+=~!@#$%^&*.]{4,64})"#,
                )
                .unwrap(),
                group: 1,
                bound_token: false,
            },
        ]
    });

    let bytes = input.as_bytes();
    for rule in rules {
        for caps in rule.re.captures_iter(input) {
            let Some(m) = caps.get(rule.group) else {
                continue;
            };
            if rule.bound_token
                && ((m.start() > 0 && is_token_char(bytes[m.start() - 1]))
                    || (m.end() < bytes.len() && is_token_char(bytes[m.end()])))
            {
                continue;
            }
            let action = if rule.kind == RedactKind::PrivateKey && block_private_keys {
                RedactAction::Block
            } else {
                RedactAction::Mask
            };
            out.push(SensitiveSpan {
                start: m.start(),
                end: m.end(),
                kind: rule.kind,
                action,
            });
        }
    }

    // Named config/env assignments (`api_key = "..."`, `DB_PASSWORD: ...`), excluding non-credential IDs.
    static ASSIGN_RE: OnceLock<Regex> = OnceLock::new();
    let assign_re = ASSIGN_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)([A-Za-z0-9_.-]*(?:password|passwd|secret|api_?key|access_?key|auth_?token|refresh_?token|client_?secret|private_?key)[A-Za-z0-9_.-]*)["']?[ \t]*[:=][ \t]*["']?([A-Za-z0-9_\-/+=~!@#$%^&*.]{8,128})"#,
        )
        .unwrap()
    });
    for caps in assign_re.captures_iter(input) {
        let (Some(name_m), Some(val_m)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        if is_non_credential_field_name(name_m.as_str()) {
            continue;
        }
        let val = val_m.as_str();
        // Skip template placeholders or obvious code variable placeholders
        if val.starts_with("${") || val.starts_with("YOUR_") || val == "********" {
            continue;
        }
        out.push(SensitiveSpan {
            start: val_m.start(),
            end: val_m.end(),
            kind: RedactKind::Secret,
            action: RedactAction::Mask,
        });
    }
}

fn find_personal_spans(input: &str, out: &mut Vec<SensitiveSpan>) {
    let bytes = input.as_bytes();

    // 1. Email
    static EMAIL_RE: OnceLock<Regex> = OnceLock::new();
    let email_re = EMAIL_RE.get_or_init(|| {
        Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}").unwrap()
    });
    for m in email_re.find_iter(input) {
        let lower = m.as_str().to_ascii_lowercase();
        if lower.ends_with("@example.com") || lower.ends_with("@example.org") {
            continue;
        }
        out.push(SensitiveSpan {
            start: m.start(),
            end: m.end(),
            kind: RedactKind::Email,
            action: RedactAction::Mask,
        });
    }

    // 2. Chinese 18-digit Resident ID Card with real GB 11643-1999 checksum verification
    static ID_RE: OnceLock<Regex> = OnceLock::new();
    let id_re = ID_RE.get_or_init(|| {
        Regex::new(
            r"[1-9]\d{5}(?:18|19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx]",
        )
        .unwrap()
    });
    for m in id_re.find_iter(input) {
        if (m.start() > 0 && bytes[m.start() - 1].is_ascii_alphanumeric())
            || (m.end() < bytes.len() && bytes[m.end()].is_ascii_alphanumeric())
        {
            continue;
        }
        if is_valid_chinese_id(m.as_str()) {
            out.push(SensitiveSpan {
                start: m.start(),
                end: m.end(),
                kind: RedactKind::IdCard,
                action: RedactAction::Mask,
            });
        }
    }

    // 3. Chinese mobile phone number
    static PHONE_RE: OnceLock<Regex> = OnceLock::new();
    let phone_re = PHONE_RE.get_or_init(|| Regex::new(r"(?:\+?86[- ]?)?1[3-9]\d{9}").unwrap());
    for m in phone_re.find_iter(input) {
        if (m.start() > 0 && bytes[m.start() - 1].is_ascii_alphanumeric())
            || (m.end() < bytes.len() && bytes[m.end()].is_ascii_alphanumeric())
        {
            continue;
        }
        out.push(SensitiveSpan {
            start: m.start(),
            end: m.end(),
            kind: RedactKind::Phone,
            action: RedactAction::Mask,
        });
    }

    // 4. Bank / Credit Card with Luhn verification (13-19 digits, optional spaces/dashes)
    static CARD_RE: OnceLock<Regex> = OnceLock::new();
    let card_re = CARD_RE
        .get_or_init(|| Regex::new(r"[3-6]\d{3}(?:[ -]?\d{4}){2,3}(?:[ -]?\d{1,3})?").unwrap());
    for m in card_re.find_iter(input) {
        if (m.start() > 0 && bytes[m.start() - 1].is_ascii_alphanumeric())
            || (m.end() < bytes.len() && bytes[m.end()].is_ascii_alphanumeric())
        {
            continue;
        }
        if is_valid_luhn_card(m.as_str()) {
            out.push(SensitiveSpan {
                start: m.start(),
                end: m.end(),
                kind: RedactKind::BankCard,
                action: RedactAction::Mask,
            });
        }
    }

    // 5. Public IPv4 addresses (excluding private/loopback/doc ranges & version numbers like v1.2.3.4)
    static IPV4_RE: OnceLock<Regex> = OnceLock::new();
    let ipv4_re = IPV4_RE.get_or_init(|| Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").unwrap());
    for m in ipv4_re.find_iter(input) {
        if m.start() > 0 && matches!(bytes[m.start() - 1], b'v' | b'V' | b'.') {
            continue;
        }
        if m.end() < bytes.len() && bytes[m.end()] == b'.' {
            continue;
        }
        if let Ok(ip) = m.as_str().parse::<Ipv4Addr>() {
            if is_public_ipv4(ip) {
                out.push(SensitiveSpan {
                    start: m.start(),
                    end: m.end(),
                    kind: RedactKind::Ip,
                    action: RedactAction::Mask,
                });
            }
        }
    }

    // 6. OS Username inside home paths (`C:\Users\<name>`, `/Users/<name>`, `/home/<name>`)
    static HOME_USER_RE: OnceLock<Regex> = OnceLock::new();
    let home_user_re = HOME_USER_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:[A-Z]:\\Users\\|/Users/|/home/)([A-Za-z0-9._-]{2,32})(?:[\\/]|$|\s|["'])"#,
        )
        .unwrap()
    });
    for caps in home_user_re.captures_iter(input) {
        let Some(m) = caps.get(1) else {
            continue;
        };
        let lower = m.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "public"
                | "default"
                | "administrator"
                | "admin"
                | "root"
                | "user"
                | "shared"
                | "runner"
        ) {
            continue;
        }
        out.push(SensitiveSpan {
            start: m.start(),
            end: m.end(),
            kind: RedactKind::Username,
            action: RedactAction::Mask,
        });
    }

    // 7. Contextual Chinese person names (surname + role prefix OR title suffix, filtered against common words)
    find_chinese_name_spans(input, out);
}

/// GB 11643-1999 18-digit Chinese Resident ID checksum verification.
pub fn is_valid_chinese_id(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 18 {
        return false;
    }
    const WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    const CHECK: &[u8; 11] = b"10X98765432";
    let mut sum = 0u32;
    for i in 0..17 {
        if !b[i].is_ascii_digit() {
            return false;
        }
        sum += u32::from(b[i] - b'0') * WEIGHTS[i];
    }
    let expected = CHECK[(sum % 11) as usize];
    b[17].to_ascii_uppercase() == expected
}

/// Luhn check for 13-19 digit payment cards.
pub fn is_valid_luhn_card(s: &str) -> bool {
    let digits: Vec<u32> = s
        .bytes()
        .filter(|b| b.is_ascii_digit())
        .map(|b| u32::from(b - b'0'))
        .collect();
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    // Reject obvious all-same digits or repeated pattern
    if digits.iter().all(|&d| d == digits[0]) {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for &d in digits.iter().rev() {
        let mut v = d;
        if double {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
        double = !double;
    }
    sum.is_multiple_of(10)
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    if ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
    {
        return false;
    }
    // Exclude CGNAT 100.64.0.0/10 and RFC 5737 documentation ranges (192.0.2.x, 198.51.100.x, 203.0.113.x)
    if (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && c == 2)
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a == 0
    {
        return false;
    }
    true
}

fn find_chinese_name_spans(input: &str, out: &mut Vec<SensitiveSpan>) {
    if !input.chars().any(is_han) {
        return;
    }
    const SURNAMES: &str = "王李张刘陈杨黄赵吴周徐孙马朱胡郭何高林罗郑梁谢宋唐许韩冯邓曹彭曾肖萧田董袁潘于蒋蔡余杜叶程苏魏吕丁任沈姚卢姜崔钟谭陆汪范金石廖贾夏韦付傅方白邹孟熊秦邱江尹薛闫段雷侯龙史陶黎贺顾毛郝龚邵万钱严覃武戴莫孔向汤常温康施文牛樊葛邢安齐易乔伍庞颜倪庄聂章鲁岳翟";
    const NOT_GIVEN: &str = "的了在是和与跟同说他她它我你您们这那个不也都就还把被给到对从向为以等及或并而吗呢吧啊去来有没要会能让请已将再又很更最先后上下里外时年日号发打回写问讲叫找用做看想知道得地着过之其此每各某该所";
    const ROLES: &[&str] = &[
        "我叫",
        "姓名：",
        "姓名:",
        "联系人：",
        "联系人:",
        "客户",
        "同事",
        "负责人：",
        "负责人:",
        "收件人：",
        "收件人:",
        "发件人：",
        "发件人:",
        "收货人：",
        "收货人:",
        "作者：",
        "作者:",
        "他叫",
        "她叫",
        "名叫",
        "叫做",
    ];
    const TITLES: &[&str] = &[
        "先生", "女士", "小姐", "老师", "医生", "律师", "经理", "总监", "主任", "教授", "博士",
    ];
    static COMMON_WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let common_words = COMMON_WORDS.get_or_init(|| {
        [
            "张量", "张开", "高度", "高效", "高级", "高速", "高亮", "高手", "高兴", "王国", "王者",
            "黄河", "黄色", "方法", "方向", "方式", "方案", "方便", "方面", "程序", "程度", "温度",
            "白色", "白名", "金额", "金融", "江湖", "石头", "马上", "周期", "周末", "周围", "周边",
            "文件", "文本", "文档", "文字", "文章", "余额", "安全", "安装", "安排", "钱包", "叶子",
            "毛病", "毛利", "常量", "常用", "常见", "向量", "向上", "全部", "全局", "全面", "时间",
            "时候", "明天", "明确", "明白", "任何", "任务", "任意", "华为", "管理", "简单", "简介",
            "范围", "许多", "许可", "包括", "包含", "关于", "关系", "关闭", "连接", "成功", "成为",
            "应用", "应该", "单位", "单元", "单独", "路径", "路由", "文案", "文化", "关键", "关注",
            "关联", "关心", "项目", "成本", "成员", "成果", "成绩", "成熟", "解决", "解析", "解释",
            "段落", "章节", "颜色", "查询", "查看", "查找", "边界", "边缘", "付款", "路线", "简历",
            "游戏", "商品", "商店", "商业", "焦点", "客户", "用户", "系统", "数据", "模型",
        ]
        .into_iter()
        .collect()
    });

    // Helper: check prefix role or suffix title around candidate `input[start..end]`
    let char_indices: Vec<(usize, char)> = input.char_indices().collect();
    let n = char_indices.len();
    let mut i = 0usize;
    while i < n {
        let (start_byte, first_ch) = char_indices[i];
        if !SURNAMES.contains(first_ch) {
            i += 1;
            continue;
        }
        // Check if immediately preceded by a role trigger
        let before = &input[..start_byte];
        let has_role_before = ROLES.iter().any(|r| before.ends_with(r));

        // Try 3-char then 2-char Han name
        let mut matched: Option<(usize, usize)> = None;
        for name_len in [3usize, 2usize] {
            if i + name_len > n {
                continue;
            }
            let end_byte = if i + name_len == n {
                input.len()
            } else {
                char_indices[i + name_len].0
            };
            let cand = &input[start_byte..end_byte];
            let mut chars = cand.chars();
            let _ = chars.next();
            let rest_ok = chars.all(|c| is_han(c) && !NOT_GIVEN.contains(c));
            if !rest_ok {
                continue;
            }
            // Do not split inside a longer Han run unless followed by a known title or non-Han
            let after = &input[end_byte..];
            let has_title_after = TITLES.iter().any(|t| after.starts_with(t));
            if !has_role_before && !has_title_after {
                continue;
            }
            // If preceded by a role, ensure the next char after candidate is NOT another Han char (unless title)
            if has_role_before
                && !has_title_after
                && after
                    .chars()
                    .next()
                    .is_some_and(|c| is_han(c) && !NOT_GIVEN.contains(c))
            {
                continue;
            }
            let first_two: String = cand.chars().take(2).collect();
            if common_words.contains(first_two.as_str()) && !has_role_before && !has_title_after {
                continue;
            }
            if common_words.contains(cand) && !has_role_before {
                continue;
            }
            matched = Some((end_byte, name_len));
            break;
        }

        if let Some((end_byte, name_len)) = matched {
            out.push(SensitiveSpan {
                start: start_byte,
                end: end_byte,
                kind: RedactKind::Person,
                action: RedactAction::Mask,
            });
            i += name_len;
        } else {
            i += 1;
        }
    }
}

fn is_han(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

fn resolve_overlapping_spans(mut spans: Vec<SensitiveSpan>) -> Vec<SensitiveSpan> {
    // Sort by start ascending, then longer span first, then Block before Mask.
    spans.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| b.end.cmp(&a.end))
            .then_with(|| (b.action == RedactAction::Block).cmp(&(a.action == RedactAction::Block)))
    });
    let mut out: Vec<SensitiveSpan> = Vec::with_capacity(spans.len());
    for sp in spans {
        if let Some(last) = out.last() {
            if sp.start < last.end {
                continue;
            }
        }
        out.push(sp);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_hmac_masking_and_restoration_preserve_prompt_cache() {
        let shield = PrivacyShield::new();
        let cfg = PrivacyRedactionConfig::default();
        let sk_fake = format!("{}-{}-{}", "sk", "proj", "AbCdEfGh1234567890XyZ123");
        let text1 = format!("我的 API Key 是 {sk_fake}，手机号 13812345678，邮箱 alice@company.io");
        let res1 = shield.mask_text(&text1, &cfg);
        assert!(!res1.blocked);
        assert!(!res1.masked.contains(&sk_fake));
        assert!(!res1.masked.contains("13812345678"));
        assert!(!res1.masked.contains("alice@company.io"));
        assert_eq!(res1.hits.len(), 3);

        // Second turn with the exact same values must produce identical placeholders (prompt cache stability)
        let res2 = shield.mask_text(&text1, &cfg);
        assert_eq!(res1.masked, res2.masked);

        // Restoration returns exact original text
        let restored = shield.unmask_text(&res1.masked);
        assert_eq!(restored, text1);
    }

    #[test]
    fn shape_preserving_standins_protect_paths_and_public_ips_without_braces() {
        let shield = PrivacyShield::new();
        let cfg = PrivacyRedactionConfig::default();
        let input =
            r"打开 C:\Users\xiaoqiang\notes.md，服务器在 8.8.4.4，本地在 127.0.0.1，版本 v1.2.3.4";
        let res = shield.mask_text(input, &cfg);
        assert!(!res.masked.contains("xiaoqiang"));
        assert!(!res.masked.contains("8.8.4.4"));
        assert!(res.masked.contains("public-ip-"));
        assert!(!res.masked.contains("{{USERNAME_"));
        assert!(!res.masked.contains("{{IP_"));
        // Loopback & version numbers remain untouched
        assert!(res.masked.contains("127.0.0.1"));
        assert!(res.masked.contains("v1.2.3.4"));
        assert_eq!(shield.unmask_text(&res.masked), input);
    }

    #[test]
    fn validates_chinese_id_checksum_luhn_card_private_key_block_and_technical_id_exemption() {
        let shield = PrivacyShield::new();
        let cfg = PrivacyRedactionConfig::default();

        // Valid GB11643 ID (11010519491231002X) vs invalid checksum (110105194912310021)
        assert!(is_valid_chinese_id("11010519491231002X"));
        assert!(!is_valid_chinese_id("110105194912310021"));
        let id_res = shield.mask_text("身份证 11010519491231002X 订单号 110105194912310021", &cfg);
        assert!(!id_res.masked.contains("11010519491231002X"));
        assert!(id_res.masked.contains("110105194912310021"));

        // Luhn check (valid Visa test number vs bad checksum)
        let card_res = shield.mask_text("卡号 4111-1111-1111-1111 编号 4111-1111-1111-1112", &cfg);
        assert!(!card_res.masked.contains("4111-1111-1111-1111"));
        assert!(card_res.masked.contains("4111-1111-1111-1112"));

        // Technical ID & non-credential fields exempted
        let tech = r#"{"request_id":"550e8400-e29b-41d4-a716-446655440000","cache_key":"abcdef1234567890"}"#;
        let tech_res = shield.mask_text(tech, &cfg);
        assert_eq!(tech_res.masked, tech);

        // Private key triggers hard block by default
        let pem = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0\n-----END PRIVATE KEY-----";
        let pem_res = shield.mask_text(pem, &cfg);
        assert!(pem_res.blocked);
        assert!(pem_res.block_reason.is_some());
    }

    #[test]
    fn chinese_names_custom_words_allowlist_and_streaming_unmasker_work_across_chunks() {
        let shield = PrivacyShield::new();
        let cfg = PrivacyRedactionConfig {
            custom_words: vec!["星海科技".to_string()],
            allowlist: vec!["alice@keep.me".to_string()],
            ..PrivacyRedactionConfig::default()
        };
        let raw = "我叫张伟，在星海科技工作，联系邮箱 alice@keep.me，方案已发给李娜女士。";
        let res = shield.mask_text(raw, &cfg);
        assert!(!res.masked.contains("张伟"));
        assert!(!res.masked.contains("星海科技"));
        assert!(!res.masked.contains("李娜"));
        assert!(res.masked.contains("方案"));
        assert!(res.masked.contains("alice@keep.me"));

        // Simulate worst-case SSE chunking (3 bytes/chars per chunk across placeholder boundaries)
        let mut unmasker = StreamUnmasker::new(&shield);
        let mut rebuilt = String::new();
        let chars: Vec<char> = res.masked.chars().collect();
        for chunk in chars.chunks(3) {
            let piece: String = chunk.iter().collect();
            rebuilt.push_str(&unmasker.push(&piece));
        }
        rebuilt.push_str(&unmasker.finish());
        assert_eq!(rebuilt, raw);
    }

    #[test]
    fn local_ai_endpoint_detection_skips_local_ollama_and_loopback_but_protects_remote_ollama() {
        let mut slot = AiSlotConfig {
            provider: AiProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".into(),
            model: "qwen2.5:7b".into(),
            enabled: true,
        };
        assert!(is_local_ai_endpoint(&slot));
        // Empty URL on Ollama defaults to local 127.0.0.1
        slot.base_url = String::new();
        assert!(is_local_ai_endpoint(&slot));
        // Remote / cloud-hosted Ollama MUST NOT bypass cloud privacy shield!
        slot.base_url = "https://gpu.remote-ollama.example.com".into();
        assert!(!is_local_ai_endpoint(&slot));

        slot.provider = AiProviderKind::Openai;
        slot.base_url = "http://localhost:8000/v1".into();
        assert!(is_local_ai_endpoint(&slot));
        slot.base_url = "https://api.openai.com/v1".into();
        assert!(!is_local_ai_endpoint(&slot));
    }
}
