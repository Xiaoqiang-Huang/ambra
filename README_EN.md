# Ambra

> **Local-First Obsidian-Style Workspace × Embedded 5D Vector Memory × Lifelike Companion × Opt-in PC Screen Sense**

[简体中文文档 (README.md)](./README.md)

Ambra is an **open-source, local-first desktop client** (`Tauri 2` + `Rust` + `React 19` + `CodeMirror 6` + `SQLite / sqlite-vec / FTS5`) that unifies local Markdown knowledge ownership, zero-dependency embedded 5D vector memory, an emotionally grounded lifelike companion, and opt-in privacy-first PC screen understanding — distributed as a lightweight Windows one-click NSIS installer (`.exe`) and a standalone portable binary.

---

## 1. Four Core Pillars

### 1. Obsidian-Compatible Local-First Workspace
- **100% Compatible with Existing Obsidian Vaults**: Reads and writes standard local `.md` folders directly. Plain Markdown files on disk are always the Single Source of Truth (SSOT) with zero vendor lock-in.
- **Full CodeMirror 6 Editing Stack**: Lossless switching across **Live Preview**, **Source**, and **Reading** modes; `[[wikilink]]` autocomplete and `Ctrl+Click` navigation, interactive `- [ ]` task checkboxes, YAML frontmatter folding, callout styling, and clipboard image paste into `Attachments/`.
- **Atomic Rename Backlink Updates & Live Watcher**: Renaming a note rewrites all `[[Wikilink]]` references across the Vault (preserving aliases and `#heading` anchors while skipping code blocks), backed by a `300ms`-debounced Rust `notify` filesystem watcher.
- **Built-in Productivity Views**: Quick Switcher (`Ctrl+O`), Hybrid Full-Text & Vector Global Search (`Ctrl+Shift+F`), Outline + Backlinks Inspector, and Graph View.

### 2. Embedded `sqlite-vec` + FTS5 5D Memory Engine
- **Single-File Embedded Cognitive DB (Zero External Services)**: Powered by statically bundled `SQLite + sqlite-vec + FTS5` — no Docker, Python runtime, or external vector server required.
- **5 Canonical Memory Dimensions**:
  1. `01-profile-relations` (Profile & Relationships)
  2. `02-life-episodes` (Life Episodes)
  3. `03-principles-lessons` (Principles & Lessons)
  4. `04-ideas-questions` (Ideas & Questions)
  5. `05-psychology-patterns` (Psychology & Patterns)
- **Hybrid Recall & Bitemporal Evolution**: Combines `sqlite-vec` KNN + `FTS5 BM25` via Reciprocal Rank Fusion (`k = 60`), ACT-R activation decay, and pinned `boundary` boosts. Fact changes append new entries linked with 4-timestamp bitemporal fields (`valid_at`, `invalid_at`, `created_at`, `expired_at`) rather than destructively overwriting history.
- **L2 Human Review Queue & Irreversible Tombstones**: Low-confidence items and psychological patterns enter the L2 candidate queue for explicit review; rejected or forgotten memories write to `memory_tombstones` to permanently block resurrection. Includes read-only `Ambra/Self-Overview.md` mirror export and legacy Vault / daily-note import.

### 3. Lifelike Companion, 4-Role Inner Council & Proactive Pulse
- **Three Relation Modes**: `twin` (default — candid, anti-flattery, grounded in verified citations and blind-spot feedback), `companion` (warm & empathetic), and `intimate` (deep 1:1 bond with healthy boundaries).
- **Valence–Arousal Mood Engine & Natural Bubble Cadence**: Collapsible inner thoughts stay decoupled from external speech; `BubbleDispatcher` delivers multi-bubble replies with natural typing delays. Sending a new message mid-dispatch aborts pending timers immediately and preserves `interruptedUnreadBubbles` for the next turn.
- **4-Role Inner Council Roundtable**: Automatically or manually convenes **Experience Memory**, **Psychological Reflection**, **Project Knowledge**, and **Blind-Spot Scrutiny** across two rounds on a shared blackboard, supporting live user interjections and strict citation sanitization.
- **Flow-Protected Proactive Pulse & Global Quick Capture**: A 15-minute Rust background tick performs zero-token prechecks, stays silent during quiet hours or deep flow (`focus_score >= 75` without stuck signals), and pairs with System Tray controls + Global Hotkey `Ctrl+Shift+Space` frameless Quick Capture capsule.

### 4. Opt-in Privacy-First PC Screen Sense
- **Defaults OFF + Explicit Consent Gate**: Ships disabled (`enabled: false`). Enabling requires reviewing and confirming the Consent Modal, which explicitly discloses whether Vision uses local offline Ollama or a Cloud VLM API.
- **3-Tier Pre-Capture Privacy Filter**: Runs **before** invoking `xcap` screen capture:
  1. Process blacklist (`1password`, `bitwarden`, `keepass`, `lockapp`, banking apps, and custom rules);
  2. Window title regex blacklist (`InPrivate`, `Incognito`, `password`, `login`, `.env`, `secret`, `token`, etc.);
  3. Active Ambra note awareness (blocks capture whenever the active foreground note carries `ai_processing: false`, `privacy: sensitive`, or `#private`).
- **Dual-Metric Frame Deduplication & 2×2 Grid Governance**: L0 (`active-win-pos-rs` + Win32 `GetLastInputInfo`) detects AFK idle; L1 filters virtual displays and skips static frames via **64-bit dHash + 16-bin grayscale histogram diff**; every 15 minutes up to 4 frames are composed into a single `1280×720` timestamped 2×2 grid for VLM analysis, plus one-click Evening Diary Draft generation.

---

## 2. Architecture & Tech Stack

```mermaid
flowchart TB
    UI["React 19 + TypeScript + CodeMirror 6\n(Luminous Glass 3-Pane UI)"]
    IPC["Tauri 2 IPC (Commands / Events / Tray / Global Shortcut)"]
    subgraph Rust["Rust Workspace (src-tauri)"]
        ORCH["ambra-memory | ambra-companion | ambra-vision"]
        INFRA["ambra-vault | ambra-db | ambra-ai | ambra-core"]
        BRIDGE["127.0.0.1:27183 Axum HTTP Bridge"]
    end
    OS["Local Vault (*.md) | SQLite + sqlite-vec + FTS5 | OS Keyring | Isolated Screen Cache"]

    UI <--> IPC <--> ORCH
    IPC <--> INFRA
    IPC <--> BRIDGE
    ORCH --> INFRA
    INFRA <--> OS
```

| Layer | Module / Crate | Responsibilities |
| :--- | :--- | :--- |
| **Frontend UI** | `src/` (`React 19`, `Zustand`, `CodeMirror 6`) | Luminous Glass themes (Light Nebula / Dark Obsidian), Markdown editor, 5D Memory Atlas, Timeline, Companion Cabin & Settings |
| **Host Shell** | `src-tauri/src/` | Single-instance guard, System Tray, `DbWriteActor`, Tokio schedulers, OS Keyring secrets, Localhost HTTP Bridge |
| **Layer 2** | `ambra-memory`, `ambra-vision`, `ambra-companion` | Hybrid RRF + ACT-R recall, pre-capture privacy & 2×2 grid pipeline, mood engine / Inner Council / proactive pulse |
| **Layer 1** | `ambra-vault`, `ambra-db`, `ambra-ai` | Atomic file I/O & backlink rewriter, `notify` watcher, `SQLite WAL + sqlite-vec + FTS5`, Cloud/Ollama AI client |
| **Layer 0** | `ambra-core` | Pure domain DTOs, `AmbraError`, `AppConfig`, and `resolve_safe_vault_path` security guard |

---

## 3. Dual-Mode AI Setup (Cloud BYOK & Local Ollama)

In **Settings → Models & Appearance**, each of the four slots (**Chat**, **Background**, **Vision**, **Embedding**) can be configured independently:

### Option A: 100% Local Offline (Ollama)
Ideal for maximum privacy or offline workflows:
1. Install and start [Ollama](https://ollama.com/) (default endpoint `http://127.0.0.1:11434`).
2. Pull recommended models:
   ```powershell
   # Chat & background reasoning
   ollama pull qwen2.5:7b
   # Optional multimodal Vision for Screen Sense 2x2 grids
   ollama pull qwen2.5vl:7b
   # Multilingual / English local embeddings
   ollama pull bge-m3
   # Or lightweight embedding model
   ollama pull nomic-embed-text
   ```
3. Click **Detect Local Ollama** inside Ambra Settings to auto-populate detected models and test connectivity.

### Option B: Cloud API (BYOK)
- Supports **OpenAI / OpenAI-compatible** endpoints and **Anthropic**.
- API keys are stored **exclusively in your OS Credential Manager / Keyring** — never written in plaintext to `config.json` or your Vault.
- Even with all AI slots disabled or offline, local Markdown editing and `FTS5 BM25` full-text search remain 100% functional.

---

## 4. Browser Extension HTTP Bridge (`127.0.0.1:27183`)

Ambra embeds a loopback-only Axum HTTP bridge bound strictly to `127.0.0.1:27183` (port configurable in `1024..=65535` or toggleable in Settings), wire-compatible with Chrome / Edge Web AI Capture extensions:

1. Open `chrome://extensions` or `edge://extensions`, enable **Developer mode**, click **Load unpacked**, and select the extension directory.
2. Open **Settings → Privacy Blacklist & Bridge** in Ambra and confirm the status badge shows **Running**.
3. Copy the **Endpoint** (`http://127.0.0.1:27183`) and **Pairing Token** (masked by default with show/hide toggle, one-click copy, and **Regenerate Pairing Token**) into the browser extension settings.
4. When prompted on first connection by Chrome/Edge to allow local device/network access, choose **Allow**.
5. Supports syncing Vault projects (`GET/POST /v1/projects`), archiving web AI conversations (`POST /v1/conversations`), and saving webpage highlights (`POST /v1/highlights`) straight into your active Vault.

---

## 5. Privacy & Disk Governance Guarantees

- **Strict Physical Path Isolation**:
  - Notes stay inside your chosen **Vault** folder — zero screenshots are ever written to the Vault.
  - Cognitive memory lives in `%APPDATA%\Ambra\vaults\<vault_id>\memory.db`.
  - Ephemeral screen cache lives in `%LOCALAPPDATA%\Ambra\screen-cache\<vault_id>\` (verified on startup and enablement never to overlap the Vault).
- **Burn-After-Analysis (`< 20 MB`)**: Under the default `burn-after-analysis` mode, staging frames and 2×2 grids are unlinked immediately after each 15-minute batch commits to SQLite (`< 20 MB` steady-state disk footprint). Optional `ring-buffer` enforces configurable MB caps + FIFO eviction via `CacheSweeper`, while `metadata-only` skips screen capture altogether.
- **Hard Daily Budget Cap & Graceful Fallback**: Exceeding the daily VLM cap (default `40/day`) or going offline automatically switches to `l0-text-fallback` (zero image uploads).
- **Instant Pause & Purge**: Tray menu and Settings Console provide **Pause 30m**, **Pause Today**, and **Purge Today** controls.

---

## 6. Installation & Portable Mode (Windows)

### One-Click Windows Installer (Recommended)
- Download `Ambra_0.1.0_x64-setup.exe` from GitHub Releases.
- Uses a per-user NSIS installer (`currentUser`, supporting English & Simplified Chinese) — **no Administrator UAC prompt required**.

### Portable Mode (`portable.flag`)
- Place the standalone `ambra.exe` binary in any folder (including removable drives).
- Create an empty file named **`portable.flag`** next to `ambra.exe`.
- Ambra will store configuration, SQLite memory databases, and screen caches strictly under **`./data/`** alongside the executable.

---

## 7. Developer Build & Test Guide

### Prerequisites
- **Node.js** `>= 22` (`22` or `24`)
- **Rust** stable toolchain (`rustfmt` & `clippy` included)
- **Windows**: Visual Studio Build Tools (MSVC C++ workload) & WebView2 Runtime

> Optional: To keep `C:` clean and place Rust toolchains on another drive (e.g., `E:\dev`):
> ```powershell
> $env:RUSTUP_HOME = "E:\dev\rustup"
> $env:CARGO_HOME = "E:\dev\cargo"
> $env:Path = "E:\dev\cargo\bin;$env:Path"
> ```

### Commands

```powershell
# 1. Install dependencies & configure commit hooks
npm ci
npm run prepare:hooks

# 2. Frontend typecheck, lint, unit tests & coverage gates (Lines/Functions >= 80%, Branches >= 75%)
npm run check
npm run test:coverage

# 3. Production bundle & Playwright E2E suite (uses system Microsoft Edge)
npm run build
npm run test:e2e

# 4. Rust workspace formatting, Clippy & tests
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --workspace

# 5. Build Windows NSIS installer & standalone executable
npm run tauri build -- --bundles nsis
```

---

## 8. Engineering Docs & License

- [Architecture Design Document (ARCHITECTURE.md)](./docs/architecture/ARCHITECTURE.md)
- [Detailed Design Document (DETAILED_DESIGN.md)](./docs/design/DETAILED_DESIGN.md)
- [Contributing & Git Workflow Guide (CONTRIBUTING.md)](./CONTRIBUTING.md)

Released under the [MIT License](./LICENSE).
