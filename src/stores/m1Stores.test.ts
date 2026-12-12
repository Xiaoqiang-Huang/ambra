import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppConfig,
  DocumentDetail,
  VaultIndexUpdatedEvent,
} from "../lib/types";

const mockInvoke = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

import {
  extractHeadings,
  resolveWikilinkInPaths,
  useEditorStore,
} from "./editorStore";
import { useSettingsStore } from "./settingsStore";
import { flattenNotePaths, useVaultStore } from "./vaultStore";

function makeSampleConfig(): AppConfig {
  return {
    vaultPath: "D:/AmbraVault",
    recentVaults: ["D:/AmbraVault"],
    theme: "light",
    language: "zh-CN",
    onboardingCompleted: true,
    launchOnStartup: false,
    minimizeToTrayOnClose: true,
    globalCaptureShortcut: "Ctrl+Shift+Space",
    aiSlots: {
      chat: {
        provider: "openai",
        baseUrl: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        enabled: true,
      },
      background: {
        provider: "disabled",
        baseUrl: "",
        model: "",
        enabled: false,
      },
      vision: {
        provider: "ollama",
        baseUrl: "http://127.0.0.1:11434",
        model: "qwen2.5vl:7b",
        enabled: true,
      },
      embedding: {
        provider: "ollama",
        baseUrl: "http://127.0.0.1:11434",
        model: "nomic-embed-text",
        enabled: true,
      },
    },
    companion: {
      relationMode: "twin",
      inputDebounceMs: 1500,
      quietHoursStart: "23:30",
      quietHoursEnd: "08:00",
      proactiveCooldownMinutes: 240,
      proactiveDailyLimit: 2,
      proactiveNotificationsEnabled: true,
      nightRuminationHour: 23,
    },
    screenSense: {
      enabled: false,
      consentVersion: null,
      storageMode: "burn-after-analysis",
      ringMaxMb: 300,
      retentionHours: 48,
      pollIntervalSec: 4,
      afkThresholdSec: 120,
      batchIntervalMin: 15,
      dailyVlmBudget: 40,
      processBlacklist: ["1password"],
      titleBlacklistRegex: ["InPrivate"],
    },
    budgets: {
      dailyProactiveLimit: 6,
      dailyRuminationLimit: 4,
      dailyEmbeddingLimit: 5000,
    },
    browserBridge: {
      enabled: true,
      port: 27183,
    },
    memory: {
      selfOverviewExportEnabled: false,
      selfOverviewPath: "Ambra/Self-Overview.md",
    },
  };
}

function makeDoc(path: string, content: string, title = "Note"): DocumentDetail {
  return {
    path,
    title,
    content,
    frontmatter: {},
    tags: [],
    aiExcluded: false,
    wordCount: content.length,
    mtimeMs: 1000,
    backlinks: [],
    outlinks: [],
  };
}

describe("settingsStore", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    useSettingsStore.getState().reset();
  });

  it("loads, updates, manages secrets, tests connection, and detects Ollama", async () => {
    const cfg = makeSampleConfig();
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") return cfg;
      if (cmd === "settings_update") return { ...cfg, theme: "dark" };
      if (cmd === "ai_set_secret") return undefined;
      if (cmd === "ai_has_secret") return true;
      if (cmd === "ai_test_connection") {
        return { ok: true, latencyMs: 42, models: ["gpt-4o-mini"] };
      }
      if (cmd === "ai_detect_local_ollama") {
        return { running: true, models: [{ name: "qwen2.5:7b" }] };
      }
      return null;
    });

    const loaded = await useSettingsStore.getState().loadSettings();
    expect(loaded?.theme).toBe("light");
    expect(useSettingsStore.getState().config?.vaultPath).toBe("D:/AmbraVault");

    const updated = await useSettingsStore
      .getState()
      .updateSettings({ theme: "dark" });
    expect(updated?.theme).toBe("dark");
    expect(useSettingsStore.getState().config?.theme).toBe("dark");

    const savedSecret = await useSettingsStore
      .getState()
      .saveSlotSecret("chat", "demo-token-123");
    expect(savedSecret).toBe(true);
    expect(useSettingsStore.getState().slotSecrets.chat).toBe(true);

    const hasSecret = await useSettingsStore.getState().checkSlotSecret("chat");
    expect(hasSecret).toBe(true);

    const testRes = await useSettingsStore
      .getState()
      .testSlotConnection("chat");
    expect(testRes.ok).toBe(true);
    expect(testRes.latencyMs).toBe(42);

    await useSettingsStore.getState().detectOllama("http://127.0.0.1:11434");
    expect(useSettingsStore.getState().ollamaRunning).toBe(true);
    expect(useSettingsStore.getState().ollamaModels).toHaveLength(1);
  });

  it("captures errors cleanly without throwing unhandled rejections", async () => {
    mockInvoke.mockRejectedValueOnce({
      code: "ScreenSenseConsentRequired",
      message: "Consent required before enabling screen sense",
    });

    const res = await useSettingsStore
      .getState()
      .updateSettings({ screenSense: { enabled: true } });
    expect(res).toBeNull();
    expect(useSettingsStore.getState().error).toContain("Consent required");

    useSettingsStore.getState().clearError();
    expect(useSettingsStore.getState().error).toBeNull();

    // Error paths for secret, testConnection, detectOllama, loadSettings
    mockInvoke.mockRejectedValue(new Error("IPC offline"));
    expect(await useSettingsStore.getState().loadSettings()).toBeNull();
    expect(await useSettingsStore.getState().saveSlotSecret("chat", "x")).toBe(
      false,
    );
    expect(await useSettingsStore.getState().checkSlotSecret("chat")).toBe(
      false,
    );
    const failedConn = await useSettingsStore
      .getState()
      .testSlotConnection("chat");
    expect(failedConn.ok).toBe(false);
    expect(failedConn.error).toBe("IPC offline");
    await useSettingsStore.getState().detectOllama();
    expect(useSettingsStore.getState().ollamaRunning).toBe(false);
  });
});

describe("vaultStore + editorStore integration", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    useVaultStore.getState().reset();
    useEditorStore.getState().reset();
  });

  it("flattens markdown note paths cleanly", () => {
    const paths = flattenNotePaths([
      {
        name: "Notes",
        path: "Notes",
        isDir: true,
        children: [
          { name: "B.md", path: "Notes\\B.md", isDir: false },
          { name: "img.png", path: "Notes/img.png", isDir: false },
        ],
      },
      { name: "Index.md", path: "./Index.md", isDir: false },
    ]);
    expect(paths).toEqual(["Index.md", "Notes/B.md"]);
  });

  it("opens vault, refreshes tree, creates/deletes docs, searches, and listens to watcher events", async () => {
    let listenerCb: ((e: { payload: VaultIndexUpdatedEvent }) => void) | null =
      null;
    const unlistenFn = vi.fn();

    mockListen.mockImplementation(
      async (_name: string, cb: (e: { payload: VaultIndexUpdatedEvent }) => void) => {
        listenerCb = cb;
        return unlistenFn;
      },
    );

    const treeData = [
      {
        name: "Notes",
        path: "Notes",
        isDir: true,
        children: [{ name: "Alpha.md", path: "Notes/Alpha.md", isDir: false }],
      },
    ];

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "vault_open_or_create") {
        return {
          vaultId: "v1",
          rootPath: "D:/Vault",
          name: "Vault",
          docCount: 1,
        };
      }
      if (cmd === "vault_get_tree") return treeData;
      if (cmd === "vault_create_doc") {
        return {
          path: "Notes/New.md",
          contentHash: "abc",
          wordCount: 3,
          mtimeMs: 2000,
        };
      }
      if (cmd === "vault_delete_doc") return undefined;
      if (cmd === "vault_search_hybrid") {
        return [
          {
            docPath: "Notes/Alpha.md",
            title: "Alpha",
            heading: "Intro",
            snippet: "hello",
            score: 0.9,
            matchSource: "fts",
          },
        ];
      }
      if (cmd === "vault_get_graph") {
        return {
          nodes: [{ id: "Notes/Alpha.md", path: "Notes/Alpha.md", title: "Alpha" }],
          edges: [],
        };
      }
      return null;
    });

    const info = await useVaultStore
      .getState()
      .openOrCreateVault("D:/Vault", true);
    expect(info?.name).toBe("Vault");
    expect(useVaultStore.getState().allNotePaths).toEqual(["Notes/Alpha.md"]);

    const receipt = await useVaultStore
      .getState()
      .createDoc("Notes/New.md", "# New");
    expect(receipt?.path).toBe("Notes/New.md");

    const hits = await useVaultStore.getState().searchHybrid("hello", 10, "fts");
    expect(hits).toHaveLength(1);

    const graph = await useVaultStore.getState().getGraph();
    expect(graph.nodes).toHaveLength(1);

    const stop = await useVaultStore.getState().subscribeWatcherEvents();
    expect(listenerCb).not.toBeNull();
    listenerCb!({
      payload: { changedPaths: ["Notes/Alpha.md"], removedPaths: [] },
    });
    expect(useVaultStore.getState().lastIndexEvent?.changedPaths).toEqual([
      "Notes/Alpha.md",
    ]);
    stop();

    const deleted = await useVaultStore.getState().deleteDoc("Notes/New.md");
    expect(deleted).toBe(true);
  });

  it("openDoc calls editorSetActiveDoc, updates drafts/headings, saves, and closes tabs", async () => {
    const docA = makeDoc("Notes/A.md", "---\ntitle: A\n---\n# Heading 1\n## Sub\nBody");
    const docB = makeDoc("Notes/B.md", "# Doc B\nContent");

    mockInvoke.mockImplementation(async (cmd: string, args?: { path?: string }) => {
      if (cmd === "vault_read_doc") {
        return args?.path === "Notes/B.md" ? docB : docA;
      }
      if (cmd === "editor_set_active_doc") return undefined;
      if (cmd === "vault_write_doc") {
        return {
          path: "Notes/A.md",
          contentHash: "h1",
          wordCount: 10,
          mtimeMs: 3000,
        };
      }
      return null;
    });

    await useEditorStore.getState().openDoc("Notes/A.md");
    expect(mockInvoke).toHaveBeenCalledWith("vault_read_doc", {
      path: "Notes/A.md",
    });
    expect(mockInvoke).toHaveBeenCalledWith("editor_set_active_doc", {
      path: "Notes/A.md",
    });
    expect(useEditorStore.getState().activeTabPath).toBe("Notes/A.md");
    expect(useEditorStore.getState().headings).toEqual([
      { level: 1, text: "Heading 1", line: 4 },
      { level: 2, text: "Sub", line: 5 },
    ]);

    useEditorStore
      .getState()
      .updateDraft("Notes/A.md", "# Updated Title\nNew body");
    expect(useEditorStore.getState().dirtyByPath["Notes/A.md"]).toBe(true);
    expect(useEditorStore.getState().headings).toEqual([
      { level: 1, text: "Updated Title", line: 1 },
    ]);

    await useEditorStore.getState().saveDoc();
    expect(mockInvoke).toHaveBeenCalledWith("vault_write_doc", {
      path: "Notes/A.md",
      content: "# Updated Title\nNew body",
    });
    expect(useEditorStore.getState().dirtyByPath["Notes/A.md"]).toBe(false);

    await useEditorStore.getState().openDoc("Notes/B.md");
    expect(useEditorStore.getState().openTabs).toEqual([
      "Notes/A.md",
      "Notes/B.md",
    ]);

    await useEditorStore.getState().setActiveTab("Notes/A.md");
    expect(mockInvoke).toHaveBeenLastCalledWith("editor_set_active_doc", {
      path: "Notes/A.md",
    });

    await useEditorStore.getState().closeTab("Notes/A.md");
    expect(useEditorStore.getState().activeTabPath).toBe("Notes/B.md");
    expect(mockInvoke).toHaveBeenLastCalledWith("editor_set_active_doc", {
      path: "Notes/B.md",
    });

    await useEditorStore.getState().closeTab("Notes/B.md");
    expect(useEditorStore.getState().activeTabPath).toBeNull();
    expect(mockInvoke).toHaveBeenLastCalledWith("editor_set_active_doc", {
      path: null,
    });
  });

  it("propagates renameDoc backlink updates into open editor documents immediately", async () => {
    const oldDoc = makeDoc("Notes/OldName.md", "# OldName");
    const hostDoc = makeDoc("Notes/Index.md", "See [[OldName|Alias]]");
    const updatedHostDoc = makeDoc("Notes/Index.md", "See [[NewName|Alias]]");
    const renamedDoc = makeDoc("Archive/NewName.md", "# OldName");

    let renamed = false;
    mockInvoke.mockImplementation(async (cmd: string, args?: { path?: string }) => {
      if (cmd === "vault_read_doc") {
        if (args?.path === "Notes/OldName.md") return oldDoc;
        if (args?.path === "Notes/Index.md") {
          return renamed ? updatedHostDoc : hostDoc;
        }
        if (args?.path === "Archive/NewName.md") return renamedDoc;
      }
      if (cmd === "editor_set_active_doc") return undefined;
      if (cmd === "vault_rename_doc") {
        renamed = true;
        return {
          oldPath: "Notes/OldName.md",
          newPath: "Archive/NewName.md",
          updatedFiles: ["Notes/Index.md"],
          updatedLinkCount: 1,
        };
      }
      if (cmd === "vault_get_tree") {
        return [
          { name: "Index.md", path: "Notes/Index.md", isDir: false },
          { name: "NewName.md", path: "Archive/NewName.md", isDir: false },
        ];
      }
      return null;
    });

    await useEditorStore.getState().openDoc("Notes/OldName.md");
    await useEditorStore.getState().openDoc("Notes/Index.md");

    const receipt = await useVaultStore
      .getState()
      .renameDoc("Notes/OldName.md", "Archive/NewName.md", true);
    expect(receipt?.updatedLinkCount).toBe(1);

    const editorState = useEditorStore.getState();
    expect(editorState.openTabs).toEqual([
      "Archive/NewName.md",
      "Notes/Index.md",
    ]);
    expect(editorState.draftsByPath["Notes/Index.md"]).toBe(
      "See [[NewName|Alias]]",
    );
    expect(editorState.dirtyByPath["Notes/Index.md"]).toBe(false);
  });

  it("resolves wikilink targets by unique stem or creates missing notes", async () => {
    useVaultStore.setState({
      allNotePaths: ["Notes/Architecture.md", "Daily/2026-12-12.md"],
    });

    expect(
      resolveWikilinkInPaths("architecture#Storage|Arch", [
        "Notes/Architecture.md",
      ]),
    ).toBe("Notes/Architecture.md");

    mockInvoke.mockImplementation(async (cmd: string, args?: { path?: string }) => {
      if (cmd === "vault_read_doc") {
        return makeDoc(args?.path ?? "Notes/Architecture.md", "# Arch");
      }
      if (cmd === "vault_create_doc") {
        return {
          path: args?.path ?? "NewIdea.md",
          contentHash: "x",
          wordCount: 2,
          mtimeMs: 123,
        };
      }
      if (cmd === "vault_get_tree") {
        return [{ name: "NewIdea.md", path: "NewIdea.md", isDir: false }];
      }
      if (cmd === "editor_set_active_doc") return undefined;
      return null;
    });

    const existing = await useEditorStore
      .getState()
      .resolveWikilinkTarget("Architecture#Intro");
    expect(existing).toBe("Notes/Architecture.md");

    const created = await useEditorStore
      .getState()
      .resolveWikilinkTarget("NewIdea");
    expect(created).toBe("NewIdea.md");
    expect(mockInvoke).toHaveBeenCalledWith("vault_create_doc", {
      path: "NewIdea.md",
      initialContent: "# NewIdea\n\n",
    });
  });

  it("extractHeadings skips frontmatter and fenced code blocks", () => {
    const md = [
      "---",
      "title: Test",
      "# not a heading",
      "---",
      "# Real H1",
      "```md",
      "# Code Heading",
      "```",
      "### Real H3",
    ].join("\n");
    expect(extractHeadings(md)).toEqual([
      { level: 1, text: "Real H1", line: 5 },
      { level: 3, text: "Real H3", line: 9 },
    ]);
  });

  it("handles viewMode, suffix wikilink resolution, and vault/editor error branches", async () => {
    useEditorStore.getState().setViewMode("reading");
    expect(useEditorStore.getState().viewMode).toBe("reading");

    expect(
      resolveWikilinkInPaths("Sub/Deep", [
        "A/Sub/Deep.md",
        "B/Other/Deep.md",
      ]),
    ).toBe("A/Sub/Deep.md");

    expect(
      resolveWikilinkInPaths("Deep", ["A/Deep.md", "B/Deep.md"]),
    ).toBeNull();

    await useEditorStore.getState().setActiveTab(null);
    expect(useEditorStore.getState().activeTabPath).toBeNull();

    mockInvoke.mockRejectedValue(new Error("Disk failed"));
    expect(
      await useVaultStore.getState().openOrCreateVault("D:/Bad", false),
    ).toBeNull();
    expect(await useVaultStore.getState().refreshTree()).toEqual([]);
    expect(await useVaultStore.getState().createDoc("X.md")).toBeNull();
    expect(await useVaultStore.getState().deleteDoc("X.md")).toBe(false);
    expect(
      await useVaultStore.getState().renameDoc("X.md", "Y.md"),
    ).toBeNull();
    expect(await useVaultStore.getState().searchHybrid("q")).toEqual([]);
    expect(await useVaultStore.getState().getGraph()).toEqual({
      nodes: [],
      edges: [],
    });
    useVaultStore.getState().clearError();
    expect(useVaultStore.getState().error).toBeNull();

    expect(await useEditorStore.getState().openDoc("X.md")).toBeNull();
    expect(await useEditorStore.getState().saveDoc("X.md")).toBeNull();
    useEditorStore.getState().clearError();
    expect(useEditorStore.getState().error).toBeNull();
  });
});
