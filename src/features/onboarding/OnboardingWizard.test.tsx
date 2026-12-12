import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppConfig } from "../../lib/types";

const mockInvoke = vi.fn();
const mockDialogOpen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => mockDialogOpen(...args),
}));

import { useSettingsStore } from "../../stores/settingsStore";
import { useVaultStore } from "../../stores/vaultStore";
import { OnboardingWizard } from "./OnboardingWizard";

function makeConfig(overrides: Partial<AppConfig> = {}): AppConfig {
  return {
    vaultPath: "D:/AmbraVault",
    recentVaults: [],
    theme: "light",
    language: "zh-CN",
    onboardingCompleted: false,
    launchOnStartup: false,
    minimizeToTrayOnClose: true,
    globalCaptureShortcut: "Ctrl+Shift+Space",
    aiSlots: {
      chat: { provider: "disabled", baseUrl: "", model: "", enabled: false },
      background: { provider: "disabled", baseUrl: "", model: "", enabled: false },
      vision: { provider: "disabled", baseUrl: "", model: "", enabled: false },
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
    ...overrides,
  };
}

describe("OnboardingWizard", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockDialogOpen.mockReset();
    useSettingsStore.getState().reset();
    useVaultStore.getState().reset();
  });

  it("completes 3-step onboarding with existing vault, Ollama detection, and companion mode notice", async () => {
    mockDialogOpen.mockResolvedValueOnce("D:/ObsidianVault");
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "vault_open_or_create") {
        return {
          vaultId: "v1",
          rootPath: "D:/ObsidianVault",
          name: "ObsidianVault",
          docCount: 5,
        };
      }
      if (cmd === "vault_get_tree") return [];
      if (cmd === "ai_detect_local_ollama") {
        return {
          running: true,
          models: [{ name: "qwen2.5:7b" }],
        };
      }
      if (cmd === "settings_update") {
        return makeConfig({ onboardingCompleted: true });
      }
      return null;
    });

    const onComplete = vi.fn();
    render(<OnboardingWizard onComplete={onComplete} />);

    // Step 1: Select existing vault + browse folder
    expect(screen.getByTestId("onboarding-step-1")).toBeInTheDocument();
    fireEvent.click(screen.getByText("打开现有 Obsidian Vault 文件夹"));
    fireEvent.click(screen.getByRole("button", { name: "选择文件夹" }));
    await waitFor(() => {
      expect(screen.getByLabelText("Vault 路径")).toHaveValue("D:/ObsidianVault");
    });

    fireEvent.click(screen.getByRole("button", { name: "打开并继续" }));
    await waitFor(() => {
      expect(screen.getByTestId("onboarding-step-2")).toBeInTheDocument();
    });
    expect(mockInvoke).toHaveBeenCalledWith("vault_open_or_create", {
      path: "D:/ObsidianVault",
      createIfMissing: false,
    });

    // Step 2: Detect local Ollama
    fireEvent.click(screen.getByText("检测本地 Ollama"));
    fireEvent.click(screen.getByRole("button", { name: "检测本地 Ollama" }));
    await waitFor(() => {
      expect(screen.getByTestId("onboarding-ollama-status")).toHaveTextContent(
        "已检测到本地 Ollama（1 个模型）",
      );
    });
    fireEvent.click(screen.getByRole("button", { name: "下一步" }));

    await waitFor(() => {
      expect(screen.getByTestId("onboarding-step-3")).toBeInTheDocument();
    });

    // Step 3: Companion mode + explicit Screen Sense OFF notice
    expect(screen.getByTestId("screen-sense-default-notice")).toHaveTextContent(
      "桌面屏幕感知默认关闭（OFF）",
    );
    fireEvent.click(screen.getByText("温暖伙伴（Companion）"));
    fireEvent.click(screen.getByRole("button", { name: "进入 Ambra 工作台" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: {
          onboardingCompleted: true,
          companion: { relationMode: "companion" },
        },
      });
    });
    expect(onComplete).toHaveBeenCalledTimes(1);
  });

  it("supports Cloud BYOK secret saving and skip option", async () => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "vault_open_or_create") {
        return { vaultId: "v2", rootPath: "AmbraVault", name: "AmbraVault", docCount: 0 };
      }
      if (cmd === "vault_get_tree") return [];
      if (cmd === "settings_update") return makeConfig({ onboardingCompleted: true });
      if (cmd === "ai_set_secret") return undefined;
      return null;
    });

    const onComplete = vi.fn();
    render(<OnboardingWizard theme="dark" onComplete={onComplete} />);

    fireEvent.click(screen.getByRole("button", { name: "打开并继续" }));
    await waitFor(() => {
      expect(screen.getByTestId("onboarding-step-2")).toBeInTheDocument();
    });

    fireEvent.change(screen.getByPlaceholderText(/仅保存在系统 Keyring/), {
      target: { value: "demo-secret-value" },
    });
    fireEvent.click(screen.getByRole("button", { name: "下一步" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("ai_set_secret", {
        slot: "chat",
        apiKey: "demo-secret-value",
      });
    });
    expect(screen.getByTestId("onboarding-step-3")).toBeInTheDocument();

    // Go back and test Skip
    fireEvent.click(screen.getByRole("button", { name: "上一步" }));
    fireEvent.click(screen.getByText("暂不配置（仅本地笔记）"));
    fireEvent.click(screen.getByRole("button", { name: "下一步" }));
    expect(screen.getByTestId("onboarding-step-3")).toBeInTheDocument();
  });
});
