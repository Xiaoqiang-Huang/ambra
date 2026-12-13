import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppConfig, PrivacyRedactionConfig } from "../../lib/types";

const mockInvoke = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

import { useSettingsStore } from "../../stores/settingsStore";
import { PrivacyRedactionPanel } from "./PrivacyRedactionPanel";

function makeConfig(
  privacyOverrides: Partial<PrivacyRedactionConfig> = {},
): AppConfig {
  return {
    vaultPath: "D:/AmbraVault",
    recentVaults: [],
    theme: "light",
    language: "zh-CN",
    onboardingCompleted: true,
    lifeInterviewCompleted: false,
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
    privacy: {
      enabled: true,
      redactSecrets: true,
      redactPersonal: true,
      imageOcrBlackout: true,
      shapePreserving: true,
      blockPrivateKeys: true,
      customWords: ["机密项目Alpha"],
      allowlist: ["Ambra"],
      ...privacyOverrides,
    },
  };
}

describe("PrivacyRedactionPanel", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    useSettingsStore.getState().reset();
  });

  it("defaults ON with OCR blackout, manages custom words/allowlist, tests redaction, and clears audit log", async () => {
    let config = makeConfig();
    let auditEntries = [
      {
        timestamp: "2026-12-13T03:00:00Z",
        slot: "chat",
        provider: "openai",
        maskedCount: 2,
        imageBlackoutBoxes: 1,
        blocked: false,
        kinds: { PHONE: 1, API_KEY: 1 },
        hints: ["PHONE(11)", "API_KEY(32)"],
      },
    ];

    mockInvoke.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "settings_get") return config;
        if (cmd === "settings_update") {
          const patch = (args?.patch ?? {}) as Partial<AppConfig>;
          config = {
            ...config,
            ...patch,
            privacy: {
              ...config.privacy!,
              ...(patch.privacy ?? {}),
            },
          };
          return config;
        }
        if (cmd === "privacy_get_audit_log") return auditEntries;
        if (cmd === "privacy_clear_audit_log") {
          auditEntries = [];
          return undefined;
        }
        if (cmd === "privacy_test_redaction") {
          const text = String(args?.text ?? "");
          if (text.includes("PRIVATE KEY")) {
            return {
              masked: text,
              hits: [
                {
                  kind: "PRIVATE_KEY",
                  placeholder: "[BLOCKED:PRIVATE_KEY]",
                  action: "block",
                  hint: "PRIVATE_KEY",
                  charLen: 40,
                },
              ],
              blocked: true,
              blockReason: "检测到 PEM 私钥，已阻断云端发送",
            };
          }
          return {
            masked: "我是{{PERSON_aaaaaaaa}}，手机号 {{PHONE_bbbbbbbb}}",
            hits: [
              {
                kind: "PERSON",
                placeholder: "{{PERSON_aaaaaaaa}}",
                action: "mask",
                hint: "PERSON(2)",
                charLen: 2,
              },
              {
                kind: "PHONE",
                placeholder: "{{PHONE_bbbbbbbb}}",
                action: "mask",
                hint: "PHONE(11)",
                charLen: 11,
              },
            ],
            blocked: false,
            blockReason: null,
          };
        }
        return null;
      },
    );

    render(<PrivacyRedactionPanel />);

    // Default-ON status and checkboxes
    await waitFor(() => {
      expect(screen.getByTestId("privacy-shield-status-chip")).toHaveTextContent(
        "默认开启 · 保护中",
      );
    });
    expect(screen.getByLabelText("启用云端 API 自动隐私脱敏")).toBeChecked();
    expect(screen.getByLabelText("云端截图本地 OCR 像素涂黑")).toBeChecked();
    expect(screen.getByLabelText("检测到私钥时阻断云端发送")).toBeChecked();

    // Existing custom word & allowlist items + audit log entry
    expect(screen.getByTestId("privacy-custom-words-list")).toHaveTextContent(
      "机密项目Alpha",
    );
    expect(screen.getByTestId("privacy-allowlist-items")).toHaveTextContent(
      "Ambra",
    );
    expect(screen.getByTestId("privacy-audit-log")).toHaveTextContent(
      "OCR 涂黑 1 处",
    );

    // Toggle OCR blackout off -> persists via settings_update
    fireEvent.click(screen.getByLabelText("云端截图本地 OCR 像素涂黑"));
    await waitFor(() => {
      expect(config.privacy?.imageOcrBlackout).toBe(false);
    });

    // Add & remove custom sensitive word
    fireEvent.change(screen.getByLabelText("添加自定义敏感词"), {
      target: { value: "浦东大道88号" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加敏感词" }));
    await waitFor(() => {
      expect(screen.getByTestId("privacy-custom-words-list")).toHaveTextContent(
        "浦东大道88号",
      );
    });
    fireEvent.click(screen.getByLabelText("移除自定义敏感词 浦东大道88号"));
    await waitFor(() => {
      expect(
        screen.getByTestId("privacy-custom-words-list"),
      ).not.toHaveTextContent("浦东大道88号");
    });

    // Add & remove allowlist item
    fireEvent.change(screen.getByLabelText("添加永不脱敏词条"), {
      target: { value: "OpenSourceTerm" },
    });
    fireEvent.click(screen.getByRole("button", { name: "加入白名单" }));
    await waitFor(() => {
      expect(screen.getByTestId("privacy-allowlist-items")).toHaveTextContent(
        "OpenSourceTerm",
      );
    });
    fireEvent.click(screen.getByLabelText("移出白名单 OpenSourceTerm"));
    await waitFor(() => {
      expect(
        screen.getByTestId("privacy-allowlist-items"),
      ).not.toHaveTextContent("OpenSourceTerm");
    });

    // Live tester: sample fill + test redaction
    fireEvent.click(screen.getByRole("button", { name: "填入示例" }));
    fireEvent.click(screen.getByRole("button", { name: "测试脱敏效果" }));
    await waitFor(() => {
      expect(screen.getByTestId("privacy-test-output")).toHaveTextContent(
        "{{PHONE_bbbbbbbb}}",
      );
    });

    // Live tester: blocked private key
    const fakePemHeader = ["-----BEGIN ", "RSA PRIVATE KEY-----"].join("");
    fireEvent.change(screen.getByLabelText("输入待试测脱敏文本"), {
      target: { value: `${fakePemHeader}\nMIIE...` },
    });
    fireEvent.click(screen.getByRole("button", { name: "测试脱敏效果" }));
    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        "检测到 PEM 私钥，已阻断云端发送",
      );
    });

    // Clear audit log
    fireEvent.click(screen.getByRole("button", { name: "清空记录" }));
    await waitFor(() => {
      expect(screen.getByTestId("privacy-audit-log")).toHaveTextContent(
        "尚无云端出站脱敏记录",
      );
    });
  });
});
