import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../../App";
import { ToastContainer } from "../../components";
import type {
  DailyDraftResult,
  ScreenActivityBlockDto,
  ScreenSenseStatusDto,
} from "../../lib/types";
import { useEditorStore } from "../../stores/editorStore";
import {
  getLocalDateString,
  useScreenSenseStore,
} from "../../stores/screenSenseStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useVaultStore } from "../../stores/vaultStore";
import { ActivityTimeline } from "./ActivityTimeline";

const mockInvoke = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

function makeBlocks(date = getLocalDateString()): ScreenActivityBlockDto[] {
  return [
    {
      id: "blk_1",
      date,
      startAt: `${date}T09:00:00Z`,
      endAt: `${date}T09:45:00Z`,
      durationSec: 2700,
      category: "coding",
      topic: "Ambra Vision UI",
      summary: "Implemented Consent Modal and Timeline cards.",
      matchedDocPath: "Projects/Ambra.md",
      focusScore: 86,
      stuckSignal: false,
      stuckHint: null,
      apps: ["Code.exe", "pwsh.exe"],
      keywords: ["react", "vitest"],
      analysisMode: "vlm-grid",
      mergedBatches: 2,
      createdAt: `${date}T09:45:00Z`,
      updatedAt: `${date}T09:45:00Z`,
    },
    {
      id: "blk_2",
      date,
      startAt: `${date}T10:00:00Z`,
      endAt: `${date}T10:15:00Z`,
      durationSec: 900,
      category: "research",
      topic: "Rust xcap DPI debugging",
      summary: "Investigated monitor coordinate fallback.",
      matchedDocPath: null,
      focusScore: 42,
      stuckSignal: true,
      stuckHint: "同一报错窗口反复切换，建议先写最小复现测试。",
      apps: ["msedge.exe"],
      keywords: ["xcap", "dpi"],
      analysisMode: "l0-text-fallback",
      mergedBatches: 1,
      createdAt: `${date}T10:15:00Z`,
      updatedAt: `${date}T10:15:00Z`,
    },
  ];
}

function makeStatus(
  overrides: Partial<ScreenSenseStatusDto> = {},
): ScreenSenseStatusDto {
  return {
    enabled: true,
    pausedUntil: null,
    state: "active",
    activeApp: "Code.exe",
    cacheStats: {
      stagingBytes: 2 * 1024 * 1024,
      ringBytes: 0,
      totalBytes: 2 * 1024 * 1024,
      maxBytes: 20 * 1024 * 1024,
      fileCount: 2,
    },
    budget: {
      date: getLocalDateString(),
      bucket: "screen_vlm",
      callsUsed: 5,
      limit: 40,
      tokensIn: 600,
      tokensOut: 150,
    },
    storageMode: "burn-after-analysis",
    ...overrides,
  };
}

describe("ActivityTimeline & DailyDraftGenerator", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockListen.mockResolvedValue(vi.fn());
    useScreenSenseStore.getState().reset();
    useEditorStore.getState().reset();
    useVaultStore.getState().reset();
    useSettingsStore.getState().reset();
  });

  it("renders vlm-grid & l0-text-fallback blocks, stuck hint, focus meter, date switch, and deletes block", async () => {
    const today = getLocalDateString();
    let blocks = makeBlocks(today);
    let status = makeStatus();

    const listeners: Record<string, (e: { payload: unknown }) => void> = {};
    mockListen.mockImplementation(
      async (name: string, cb: (e: { payload: unknown }) => void) => {
        listeners[name] = cb;
        return vi.fn();
      },
    );

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "screen_get_status") return status;
      if (cmd === "screen_get_timeline") {
        if (args?.date === "2026-12-10") return [];
        return blocks;
      }
      if (cmd === "screen_delete_block") {
        blocks = blocks.filter((b) => b.id !== args?.id);
        return {
          stagingBytes: 0,
          ringBytes: 0,
          totalBytes: 0,
          maxBytes: 20 * 1024 * 1024,
          fileCount: 0,
        };
      }
      if (cmd === "screen_pause") {
        status = makeStatus({ state: "paused" });
        return status;
      }
      if (cmd === "vault_read_doc") {
        return {
          path: "Projects/Ambra.md",
          title: "Ambra",
          content: "# Ambra",
          frontmatter: {},
          tags: [],
          aiExcluded: false,
          wordCount: 1,
          mtimeMs: 100,
          backlinks: [],
          outlinks: [],
        };
      }
      if (cmd === "editor_set_active_doc") return undefined;
      return null;
    });

    const onOpenNote = vi.fn();
    const onOpenSettings = vi.fn();

    render(
      <>
        <ActivityTimeline
          onOpenNote={onOpenNote}
          onOpenSettings={onOpenSettings}
        />
        <ToastContainer />
      </>,
    );

    await waitFor(() => {
      expect(screen.getByTestId("timeline-block-blk_1")).toBeInTheDocument();
    });

    // Block 1: vlm-grid, merged 2 batches, focus score 86, matched doc
    expect(screen.getByTestId("analysis-mode-blk_1")).toHaveTextContent(
      "VLM 2×2 拼图",
    );
    expect(screen.getByTestId("merged-batches-blk_1")).toHaveTextContent(
      "合并 2 批",
    );
    expect(screen.getByText("专注度 86")).toBeInTheDocument();

    // Block 2: l0-text-fallback & stuck hint
    expect(screen.getByTestId("analysis-mode-blk_2")).toHaveTextContent(
      "L0 文本降级",
    );
    expect(screen.getByTestId("stuck-hint-blk_2")).toHaveTextContent(
      "同一报错窗口反复切换，建议先写最小复现测试。",
    );

    // Open matched Vault doc
    fireEvent.click(screen.getByRole("button", { name: "Projects/Ambra.md" }));
    await waitFor(() => {
      expect(onOpenNote).toHaveBeenCalledWith("Projects/Ambra.md");
    });

    // Quick pause & settings button
    fireEvent.click(screen.getByRole("button", { name: "暂停 30 分钟" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_pause", { minutes: 30 });
    });
    fireEvent.click(screen.getByRole("button", { name: "隐私与预算设置" }));
    expect(onOpenSettings).toHaveBeenCalledTimes(1);

    // Delete block 2
    fireEvent.click(
      screen.getByRole("button", { name: "删除活动块 Rust xcap DPI debugging" }),
    );
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_delete_block", {
        id: "blk_2",
      });
    });
    expect(screen.queryByTestId("timeline-block-blk_2")).not.toBeInTheDocument();

    // Live block-recorded event appends for current date
    listeners["screen:block-recorded"]?.({
      payload: {
        ...makeBlocks(today)[1],
        id: "blk_live",
        topic: "Live Event Block",
      },
    });
    await waitFor(() => {
      expect(screen.getByTestId("timeline-block-blk_live")).toBeInTheDocument();
    });

    // Change date picker -> loads empty state
    fireEvent.change(screen.getByLabelText("选择日期"), {
      target: { value: "2026-12-10" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_get_timeline", {
        date: "2026-12-10",
      });
    });
    expect(screen.getByTestId("timeline-empty")).toBeInTheDocument();
  });

  it("generates editable evening diary draft and saves it to Vault", async () => {
    const today = getLocalDateString();
    const draft: DailyDraftResult = {
      markdown: `# ${today} 晚间回顾草稿\n\n- 完成时间轴 UI`,
      suggestedPath: `日记/${today}.md`,
    };

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "screen_get_status") return makeStatus();
      if (cmd === "screen_get_timeline") return makeBlocks(today);
      if (cmd === "screen_generate_daily_draft") return draft;
      if (cmd === "vault_write_doc") {
        return {
          path: `日记/${today}.md`,
          contentHash: "abc123",
          wordCount: 12,
          mtimeMs: 500,
        };
      }
      if (cmd === "vault_get_tree") return [];
      if (cmd === "vault_read_doc") {
        return {
          path: `日记/${today}.md`,
          title: today,
          content: `# ${today} 晚间回顾草稿\n\n- 补充感悟`,
          frontmatter: {},
          tags: [],
          aiExcluded: false,
          wordCount: 12,
          mtimeMs: 500,
          backlinks: [],
          outlinks: [],
        };
      }
      if (cmd === "editor_set_active_doc") return undefined;
      return null;
    });

    const onOpenNote = vi.fn();
    render(
      <>
        <ActivityTimeline onOpenNote={onOpenNote} />
        <ToastContainer />
      </>,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "一键生成晚间日记草稿" }),
    );
    await waitFor(() => {
      expect(screen.getByTestId("daily-draft-preview")).toBeInTheDocument();
    });

    const editorArea = screen.getByLabelText("晚间日记草稿正文");
    expect(editorArea).toHaveValue(draft.markdown);

    fireEvent.change(editorArea, {
      target: { value: `# ${today} 晚间回顾草稿\n\n- 补充感悟` },
    });

    fireEvent.click(screen.getByRole("button", { name: "写入 Vault 日记" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_write_doc", {
        path: `日记/${today}.md`,
        content: `# ${today} 晚间回顾草稿\n\n- 补充感悟`,
      });
    });
    await waitFor(() => {
      expect(onOpenNote).toHaveBeenCalledWith(`日记/${today}.md`);
    });
  });

  it("mounts ActivityTimeline and SettingsWorkbench in App and updates live status pill", async () => {
    const status = makeStatus({ enabled: true, state: "active" });
    const listeners: Record<string, (e: { payload: unknown }) => void> = {};
    mockListen.mockImplementation(
      async (name: string, cb: (e: { payload: unknown }) => void) => {
        listeners[name] = cb;
        return vi.fn();
      },
    );

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") {
        return {
          vaultPath: null,
          recentVaults: [],
          theme: "light",
          language: "zh-CN",
          onboardingCompleted: true,
          launchOnStartup: false,
          minimizeToTrayOnClose: true,
          globalCaptureShortcut: "Ctrl+Shift+Space",
          aiSlots: {
            chat: { provider: "disabled", baseUrl: "", model: "", enabled: false },
            background: { provider: "disabled", baseUrl: "", model: "", enabled: false },
            vision: { provider: "ollama", baseUrl: "http://127.0.0.1:11434", model: "llava", enabled: true },
            embedding: { provider: "disabled", baseUrl: "", model: "", enabled: false },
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
            processBlacklist: [],
            titleBlacklistRegex: [],
          },
          budgets: {
            dailyProactiveLimit: 6,
            dailyRuminationLimit: 4,
            dailyEmbeddingLimit: 5000,
          },
          browserBridge: { enabled: true, port: 27183 },
          memory: {
            selfOverviewExportEnabled: false,
            selfOverviewPath: "Ambra/Self-Overview.md",
          },
        };
      }
      if (cmd === "screen_get_status") return status;
      if (cmd === "screen_get_timeline") return [];
      if (cmd === "ai_has_secret") return false;
      return null;
    });

    render(<App autoBootstrap />);

    await waitFor(() => {
      expect(screen.getByText("屏幕感知 · active")).toBeInTheDocument();
    });

    listeners["screen:status-changed"]?.({
      payload: makeStatus({ enabled: true, state: "paused" }),
    });
    await waitFor(() => {
      expect(screen.getByText("屏幕感知 · paused")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "屏幕时间轴" }));
    expect(screen.getByTestId("activity-timeline")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "系统设置" }));
    expect(screen.getByTestId("settings-workbench")).toBeInTheDocument();
  });
});
