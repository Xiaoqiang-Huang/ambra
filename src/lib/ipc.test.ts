import { beforeEach, describe, expect, it, vi } from "vitest";
import "./types";

const mockInvoke = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

import {
  aiDetectLocalOllama,
  aiHasSecret,
  aiSetSecret,
  aiTestConnection,
  bridgeGetConnectionInfo,
  bridgeRegenerateToken,
  chatCancelTurn,
  chatCreateSession,
  chatGetMessages,
  chatInterjectRoundtable,
  chatListSessions,
  chatSendMessage,
  companionGetState,
  companionListOpenLoops,
  companionResolveLoop,
  companionSetMode,
  editorSetActiveDoc,
  formatAmbraError,
  ipc,
  isAmbraError,
  listenAmbraEvent,
  memoryExportOverviewMd,
  memoryForget,
  memoryGetEvolutionChain,
  memoryGetMentalModel,
  memoryList,
  memoryListCandidates,
  memoryPromoteCandidate,
  memoryRejectCandidate,
  quickCaptureSave,
  screenAddBlacklistApp,
  screenDeleteBlock,
  screenDisable,
  screenEnableWithConsent,
  screenGenerateDailyDraft,
  screenGetStatus,
  screenGetTimeline,
  screenPause,
  screenPurgeToday,
  settingsGet,
  settingsUpdate,
  vaultCreateDoc,
  vaultDeleteDoc,
  vaultGetGraph,
  vaultGetTree,
  vaultImportLegacy,
  vaultOpenOrCreate,
  vaultReadDoc,
  vaultRenameDoc,
  vaultSaveAttachment,
  vaultSearchHybrid,
  vaultWriteDoc,
} from "./ipc";

describe("ipc error helpers", () => {
  it("detects and formats AmbraError and fallback errors", () => {
    expect(isAmbraError({ code: "VaultIo", message: "missing" })).toBe(true);
    expect(isAmbraError(null)).toBe(false);
    expect(isAmbraError({ code: 123, message: "bad" })).toBe(false);

    expect(
      formatAmbraError({ code: "ScreenSenseConsentRequired", message: "consent" }),
    ).toEqual({ code: "ScreenSenseConsentRequired", message: "consent" });
    expect(formatAmbraError(new Error("boom"))).toEqual({
      code: "Unknown",
      message: "boom",
    });
    expect(formatAmbraError("plain string")).toEqual({
      code: "Unknown",
      message: "plain string",
    });
    expect(formatAmbraError(42)).toEqual({
      code: "Unknown",
      message: "Unexpected IPC error",
    });
  });
});

describe("ipc command invocations", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockInvoke.mockResolvedValue({ ok: true });
  });

  it("maps Vault commands and arguments cleanly", async () => {
    await vaultOpenOrCreate("D:/Vault", true);
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_open_or_create", {
      path: "D:/Vault",
      createIfMissing: true,
    });

    await vaultGetTree();
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_get_tree");

    await vaultReadDoc("Notes/Hello.md");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_read_doc", {
      path: "Notes/Hello.md",
    });

    await editorSetActiveDoc("Notes/Secret.md");
    expect(mockInvoke).toHaveBeenLastCalledWith("editor_set_active_doc", {
      path: "Notes/Secret.md",
    });

    await editorSetActiveDoc(null);
    expect(mockInvoke).toHaveBeenLastCalledWith("editor_set_active_doc", {
      path: null,
    });

    await vaultWriteDoc("Notes/Hello.md", "# Hi");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_write_doc", {
      path: "Notes/Hello.md",
      content: "# Hi",
    });

    await vaultCreateDoc("Notes/New.md");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_create_doc", {
      path: "Notes/New.md",
    });

    await vaultCreateDoc("Notes/New2.md", "# Start");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_create_doc", {
      path: "Notes/New2.md",
      initialContent: "# Start",
    });

    await vaultDeleteDoc("Notes/Old.md");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_delete_doc", {
      path: "Notes/Old.md",
    });

    await vaultRenameDoc("A.md", "B.md", false);
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_rename_doc", {
      oldPath: "A.md",
      newPath: "B.md",
      updateBacklinks: false,
    });

    await vaultRenameDoc("A.md", "C.md");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_rename_doc", {
      oldPath: "A.md",
      newPath: "C.md",
      updateBacklinks: true,
    });

    await vaultSaveAttachment("Notes/A.md", "img.png", "AQID");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_save_attachment", {
      docPath: "Notes/A.md",
      fileName: "img.png",
      bytesBase64: "AQID",
    });

    await vaultSearchHybrid("rust");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_search_hybrid", {
      query: "rust",
    });

    await vaultSearchHybrid("rust", 15, "fts");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_search_hybrid", {
      query: "rust",
      limit: 15,
      mode: "fts",
    });

    await vaultGetGraph();
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_get_graph", {});

    await vaultGetGraph("Notes/A.md", 2);
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_get_graph", {
      centerPath: "Notes/A.md",
      depth: 2,
    });

    await vaultImportLegacy("D:/OldLifeOS");
    expect(mockInvoke).toHaveBeenLastCalledWith("vault_import_legacy", {
      sourcePath: "D:/OldLifeOS",
    });
  });

  it("maps Memory commands and arguments cleanly", async () => {
    await memoryList();
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_list", {});

    await memoryList({
      dimension: "03-principles-lessons",
      status: "active",
      role: "boundary",
      query: "sleep",
    });
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_list", {
      dimension: "03-principles-lessons",
      status: "active",
      role: "boundary",
      query: "sleep",
    });

    await memoryListCandidates();
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_list_candidates", {});

    await memoryListCandidates("pending");
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_list_candidates", {
      status: "pending",
    });

    await memoryPromoteCandidate("cand_1");
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_promote_candidate", {
      id: "cand_1",
    });

    await memoryPromoteCandidate("cand_2", { title: "Edited" });
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_promote_candidate", {
      id: "cand_2",
      edits: { title: "Edited" },
    });

    await memoryRejectCandidate("cand_3");
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_reject_candidate", {
      id: "cand_3",
    });

    await memoryForget("pmem_1");
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_forget", {
      id: "pmem_1",
    });

    await memoryGetEvolutionChain("pmem_2");
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_get_evolution_chain", {
      id: "pmem_2",
    });

    await memoryGetMentalModel();
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_get_mental_model");

    await memoryExportOverviewMd();
    expect(mockInvoke).toHaveBeenLastCalledWith("memory_export_overview_md");
  });

  it("maps Companion & Roundtable commands cleanly", async () => {
    await chatListSessions();
    expect(mockInvoke).toHaveBeenLastCalledWith("chat_list_sessions");

    await chatCreateSession();
    expect(mockInvoke).toHaveBeenLastCalledWith("chat_create_session", {});

    await chatCreateSession("Evening Check-in", "roundtable");
    expect(mockInvoke).toHaveBeenLastCalledWith("chat_create_session", {
      title: "Evening Check-in",
      mode: "roundtable",
    });

    await chatGetMessages("sess_1");
    expect(mockInvoke).toHaveBeenLastCalledWith("chat_get_messages", {
      sessionId: "sess_1",
    });

    await chatSendMessage({
      sessionId: "sess_1",
      text: "How should I decide?",
      mode: "auto",
      contextDocPath: "Notes/Plan.md",
      interruptedUnreadBubbles: ["wait a sec"],
    });
    expect(mockInvoke).toHaveBeenLastCalledWith("chat_send_message", {
      sessionId: "sess_1",
      text: "How should I decide?",
      mode: "auto",
      contextDocPath: "Notes/Plan.md",
      interruptedUnreadBubbles: ["wait a sec"],
    });

    await chatInterjectRoundtable("turn_1", "Focus on timeline");
    expect(mockInvoke).toHaveBeenLastCalledWith("chat_interject_roundtable", {
      turnId: "turn_1",
      text: "Focus on timeline",
    });

    await chatCancelTurn("turn_1");
    expect(mockInvoke).toHaveBeenLastCalledWith("chat_cancel_turn", {
      turnId: "turn_1",
    });

    await companionGetState();
    expect(mockInvoke).toHaveBeenLastCalledWith("companion_get_state");

    await companionSetMode("intimate");
    expect(mockInvoke).toHaveBeenLastCalledWith("companion_set_mode", {
      relationMode: "intimate",
    });

    await companionListOpenLoops();
    expect(mockInvoke).toHaveBeenLastCalledWith(
      "companion_list_open_loops",
      {},
    );

    await companionListOpenLoops("open");
    expect(mockInvoke).toHaveBeenLastCalledWith("companion_list_open_loops", {
      status: "open",
    });

    await companionResolveLoop("loop_1", "resolved");
    expect(mockInvoke).toHaveBeenLastCalledWith("companion_resolve_loop", {
      loopId: "loop_1",
      status: "resolved",
    });

    await quickCaptureSave("Idea!");
    expect(mockInvoke).toHaveBeenLastCalledWith("quick_capture_save", {
      text: "Idea!",
    });

    await quickCaptureSave("Idea!", ["spark"]);
    expect(mockInvoke).toHaveBeenLastCalledWith("quick_capture_save", {
      text: "Idea!",
      tags: ["spark"],
    });
  });

  it("maps Screen Sense & Settings commands cleanly", async () => {
    await screenGetStatus();
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_get_status");

    await screenEnableWithConsent(1);
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_enable_with_consent", {
      consentVersion: 1,
    });

    await screenDisable();
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_disable");

    await screenPause();
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_pause", {});

    await screenPause(30);
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_pause", {
      minutes: 30,
    });

    await screenGetTimeline("2026-12-12");
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_get_timeline", {
      date: "2026-12-12",
    });

    await screenDeleteBlock("blk_1");
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_delete_block", {
      id: "blk_1",
    });

    await screenPurgeToday();
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_purge_today");

    await screenGenerateDailyDraft("2026-12-12");
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_generate_daily_draft", {
      date: "2026-12-12",
    });

    await screenAddBlacklistApp("keepass");
    expect(mockInvoke).toHaveBeenLastCalledWith("screen_add_blacklist_app", {
      appName: "keepass",
    });

    await settingsGet();
    expect(mockInvoke).toHaveBeenLastCalledWith("settings_get");

    await settingsUpdate({ theme: "dark" });
    expect(mockInvoke).toHaveBeenLastCalledWith("settings_update", {
      patch: { theme: "dark" },
    });

    await aiSetSecret("chat", "secret-val");
    expect(mockInvoke).toHaveBeenLastCalledWith("ai_set_secret", {
      slot: "chat",
      apiKey: "secret-val",
    });

    await aiHasSecret("chat");
    expect(mockInvoke).toHaveBeenLastCalledWith("ai_has_secret", {
      slot: "chat",
    });

    await aiTestConnection("vision");
    expect(mockInvoke).toHaveBeenLastCalledWith("ai_test_connection", {
      slot: "vision",
    });

    await aiDetectLocalOllama();
    expect(mockInvoke).toHaveBeenLastCalledWith("ai_detect_local_ollama", {});

    await aiDetectLocalOllama("http://127.0.0.1:11434");
    expect(mockInvoke).toHaveBeenLastCalledWith("ai_detect_local_ollama", {
      baseUrl: "http://127.0.0.1:11434",
    });

    await bridgeGetConnectionInfo();
    expect(mockInvoke).toHaveBeenLastCalledWith("bridge_get_connection_info");

    await bridgeRegenerateToken();
    expect(mockInvoke).toHaveBeenLastCalledWith("bridge_regenerate_token");
  });

  it("listens to typed Ambra events and exposes namespace facade", async () => {
    const unlisten = vi.fn();
    mockListen.mockImplementation(
      async (_name: string, cb: (e: { payload: unknown }) => void) => {
        cb({
          payload: {
            turnId: "turn_9",
            sessionId: "sess_1",
            error: { code: "AiProvider", message: "timeout" },
          },
        });
        return unlisten;
      },
    );

    const handler = vi.fn();
    const stop = await listenAmbraEvent("chat:turn-error", handler);

    expect(mockListen).toHaveBeenCalledWith(
      "chat:turn-error",
      expect.any(Function),
    );
    expect(handler).toHaveBeenCalledWith({
      turnId: "turn_9",
      sessionId: "sess_1",
      error: { code: "AiProvider", message: "timeout" },
    });
    expect(stop).toBe(unlisten);
    expect(ipc.events.listen).toBe(listenAmbraEvent);
    expect(ipc.vault.setActiveDoc).toBe(editorSetActiveDoc);
    expect(ipc.settings.get).toBe(settingsGet);
  });
});
