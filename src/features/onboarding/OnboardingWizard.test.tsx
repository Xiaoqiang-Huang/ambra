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

    // Step 3: Companion mode + explicit Cloud Redaction ON & Screen Sense OFF notices
    expect(screen.getByTestId("cloud-redaction-default-notice")).toHaveTextContent(
      "云端隐私防护默认开启（ON）",
    );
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

  it("completes Step 4 interactive AskUserQuestion-style life interview and persists all collected answers", async () => {
    let savedPayload: Record<string, unknown> | null = null;
    mockInvoke.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "vault_open_or_create") {
          return {
            vaultId: "v3",
            rootPath: "AmbraVault",
            name: "AmbraVault",
            docCount: 1,
          };
        }
        if (cmd === "vault_get_tree") return [];
        if (cmd === "onboarding_save_life_interview") {
          savedPayload = (args?.payload as Record<string, unknown>) ?? null;
          return {
            savedMemories: 8,
            updatedCoreBlocks: 3,
            openLoopCreated: true,
            savedIds: ["pmem_1", "pmem_2"],
          };
        }
        if (cmd === "memory_list") return [];
        if (cmd === "memory_get_mental_model") {
          return { blocks: [], markdown: "", updatedAt: "2026-12-13T00:00:00Z" };
        }
        if (cmd === "settings_get" || cmd === "settings_update") {
          return makeConfig({
            onboardingCompleted: true,
            lifeInterviewCompleted: true,
          });
        }
        return null;
      },
    );

    const onComplete = vi.fn();
    render(<OnboardingWizard onComplete={onComplete} />);

    // Step 1 -> Step 2 (skip) -> Step 3 -> Step 4 (Life Interview)
    fireEvent.click(screen.getByRole("button", { name: "打开并继续" }));
    await waitFor(() => {
      expect(screen.getByTestId("onboarding-step-2")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByText("暂不配置（仅本地笔记）"));
    fireEvent.click(screen.getByRole("button", { name: "下一步" }));
    await waitFor(() => {
      expect(screen.getByTestId("onboarding-step-3")).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getByRole("button", { name: /开始人生初遇深访/ }),
    );
    await waitFor(() => {
      expect(screen.getByTestId("onboarding-step-4")).toBeInTheDocument();
      expect(screen.getByTestId("life-interview-panel")).toBeInTheDocument();
    });

    // Q1: Nickname + life stage + self intro
    fireEvent.change(screen.getByLabelText("希望琥珀怎么称呼你"), {
      target: { value: "小强" },
    });
    fireEvent.click(screen.getByRole("radio", { name: /独立开发/ }));
    fireEvent.change(screen.getByLabelText("一句话介绍现在的自己"), {
      target: { value: "热爱开源软件的开发者" },
    });
    fireEvent.click(screen.getByRole("button", { name: "下一题" }));

    // Q2: Important people (multi-select)
    fireEvent.click(screen.getByRole("checkbox", { name: /父母与家人/ }));
    fireEvent.click(screen.getByRole("checkbox", { name: /能说真话的挚友/ }));
    fireEvent.click(screen.getByRole("button", { name: "下一题" }));

    // Q3: Goals + detail
    fireEvent.click(screen.getByRole("checkbox", { name: /做出自己的代表作品/ }));
    fireEvent.change(screen.getByLabelText("具体目标说明"), {
      target: { value: "把琥珀打磨到 1.0" },
    });
    fireEvent.click(screen.getByRole("button", { name: "下一题" }));

    // Q4: Stressors
    fireEvent.click(screen.getByRole("checkbox", { name: /时间碎片化/ }));
    fireEvent.click(screen.getByRole("button", { name: "下一题" }));

    // Q5: Core values
    fireEvent.click(screen.getByRole("checkbox", { name: /真诚不装/ }));
    fireEvent.click(screen.getByRole("checkbox", { name: /长期主义与复利/ }));
    fireEvent.click(screen.getByRole("button", { name: "下一题" }));

    // Q6: Interests
    fireEvent.click(screen.getByRole("checkbox", { name: /AI 与前沿科技折腾/ }));
    fireEvent.click(screen.getByRole("button", { name: "下一题" }));

    // Q7: Support style + peak energy
    fireEvent.click(screen.getByRole("radio", { name: /先安静听我说完/ }));
    fireEvent.click(screen.getByRole("radio", { name: /夜猫灵感型/ }));
    fireEvent.click(screen.getByRole("button", { name: "下一题" }));

    // Q8: Boundaries + submit
    fireEvent.click(screen.getByRole("checkbox", { name: /不要居高临下地说教/ }));
    fireEvent.click(screen.getByRole("button", { name: "保存并写入五维记忆" }));

    await waitFor(() => {
      expect(savedPayload).not.toBeNull();
    });
    const captured = savedPayload as unknown as Record<string, unknown>;
    expect(captured.nickname).toBe("小强");
    expect(String(captured.lifeStage ?? "")).toContain("独立开发");
    expect(captured.goals).toContain("做出自己的代表作品 / 开源项目");
    expect(captured.boundaries).toContain("不要居高临下地说教或贴标签");
    await waitFor(() => {
      expect(onComplete).toHaveBeenCalledTimes(1);
    });
  });
});
