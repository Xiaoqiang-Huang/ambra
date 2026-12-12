import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppConfig } from "../../lib/types";

const mockInvoke = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

import { ToastContainer } from "../../components";
import { useSettingsStore } from "../../stores/settingsStore";
import { CompanionMemorySettingsPanel } from "./CompanionMemorySettingsPanel";
import { ModelSlotsPanel } from "./ModelSlotsPanel";

function makeSampleConfig(): AppConfig {
  return {
    vaultPath: "D:/AmbraVault",
    recentVaults: [],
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

describe("ModelSlotsPanel", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    useSettingsStore.getState().reset();
  });

  it("manages 4 AI slots, checks/saves secrets without leaking, tests connections, detects Ollama, and toggles theme/language", async () => {
    const cfg = makeSampleConfig();
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "settings_get") return cfg;
      if (cmd === "ai_has_secret") return args?.slot === "chat";
      if (cmd === "ai_set_secret") return undefined;
      if (cmd === "ai_test_connection") {
        return args?.slot === "chat"
          ? { ok: true, latencyMs: 38, models: ["gpt-4o-mini"] }
          : { ok: false, latencyMs: 10, error: "Connection refused" };
      }
      if (cmd === "ai_detect_local_ollama") {
        return { running: true, models: [{ name: "qwen2.5:7b" }] };
      }
      if (cmd === "settings_update") {
        const patch = (args?.patch ?? {}) as Partial<AppConfig>;
        return {
          ...cfg,
          ...patch,
          aiSlots: {
            ...cfg.aiSlots,
            ...(patch.aiSlots ?? {}),
          },
        };
      }
      return null;
    });

    const onThemeChange = vi.fn();
    render(
      <>
        <ModelSlotsPanel onThemeChange={onThemeChange} />
        <ToastContainer />
      </>,
    );

    await waitFor(() => {
      expect(screen.getByTestId("secret-badge-chat")).toHaveTextContent(
        "已存储密钥",
      );
    });
    expect(screen.getByTestId("secret-badge-background")).toHaveTextContent(
      "未存储密钥",
    );
    // Secret input must never prefill stored secret
    expect(screen.getByLabelText("chat API 密钥")).toHaveValue("");

    // Save secret for background slot
    const bgSecretInput = screen.getByLabelText("background API 密钥");
    fireEvent.change(bgSecretInput, { target: { value: "demo-bg-key" } });
    const saveKeyButtons = screen.getAllByRole("button", { name: "保存密钥" });
    fireEvent.click(saveKeyButtons[1]);

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("ai_set_secret", {
        slot: "background",
        apiKey: "demo-bg-key",
      });
    });
    expect(bgSecretInput).toHaveValue("");

    // Test chat connection (success) and background connection (fail)
    const testButtons = screen.getAllByRole("button", { name: "测试连接" });
    fireEvent.click(testButtons[0]);
    await waitFor(() => {
      expect(screen.getByTestId("test-result-chat")).toHaveTextContent(
        "连接成功（38ms）",
      );
    });

    fireEvent.click(testButtons[1]);
    await waitFor(() => {
      expect(screen.getByTestId("test-result-background")).toHaveTextContent(
        "连接失败：Connection refused",
      );
    });

    // Detect local Ollama
    fireEvent.click(screen.getByRole("button", { name: "检测本地 Ollama" }));
    await waitFor(() => {
      expect(screen.getByTestId("detected-ollama-models")).toHaveTextContent(
        "qwen2.5:7b",
      );
    });

    // Update theme & language
    fireEvent.change(screen.getByLabelText("主题外观"), {
      target: { value: "dark" },
    });
    await waitFor(() => {
      expect(onThemeChange).toHaveBeenCalledWith("dark");
    });

    fireEvent.change(screen.getByLabelText("界面语言"), {
      target: { value: "en-US" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: { language: "en-US" },
      });
    });

    // Toggle Windows autostart and rebind global capture shortcut
    fireEvent.click(screen.getByLabelText("开机自动启动"));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: { launchOnStartup: true },
      });
    });

    fireEvent.change(screen.getByLabelText("闪念胶囊全局快捷键"), {
      target: { value: "Alt+Shift+A" },
    });
    fireEvent.click(screen.getByRole("button", { name: "应用快捷键" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: { globalCaptureShortcut: "Alt+Shift+A" },
      });
    });
  });

  it("CompanionMemorySettingsPanel configures debounce, quiet hours, night rumination, and auto overview export", async () => {
    const cfg = makeSampleConfig();
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "settings_get") return cfg;
      if (cmd === "settings_update") {
        const patch = (args?.patch ?? {}) as Partial<AppConfig>;
        return {
          ...cfg,
          companion: { ...cfg.companion, ...(patch.companion ?? {}) },
          memory: { ...cfg.memory, ...(patch.memory ?? {}) },
        };
      }
      return null;
    });

    render(<CompanionMemorySettingsPanel />);

    const debounceInput = await screen.findByLabelText("短句合并防抖毫秒");
    fireEvent.change(debounceInput, { target: { value: "2200" } });
    fireEvent.click(
      screen.getByLabelText("夜间反刍后自动导出 Self-Overview.md"),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "保存陪伴与记忆设置" }),
    );

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "settings_update",
        expect.objectContaining({
          patch: expect.objectContaining({
            companion: expect.objectContaining({ inputDebounceMs: 2200 }),
            memory: expect.objectContaining({ selfOverviewExportEnabled: true }),
          }),
        }),
      );
    });
  });
});
