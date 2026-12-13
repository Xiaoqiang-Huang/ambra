import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ToastContainer } from "../../components";
import type {
  AppConfig,
  ScreenSenseStatusDto,
} from "../../lib/types";
import {
  getCacheBytesUsed,
  getLocalDateString,
  useScreenSenseStore,
} from "../../stores/screenSenseStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { BrowserBridgePanel } from "./BrowserBridgePanel";
import { PrivacyBlacklistEditor } from "./PrivacyBlacklistEditor";
import { ScreenSenseConsole } from "./ScreenSenseConsole";
import { SettingsWorkbench } from "./SettingsWorkbench";

const mockInvoke = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

function makeConfig(overrides: Partial<AppConfig> = {}): AppConfig {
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
      processBlacklist: ["1password", "bitwarden"],
      titleBlacklistRegex: ["(?i)(InPrivate|密码)"],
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

function makeStatus(
  overrides: Partial<ScreenSenseStatusDto> = {},
): ScreenSenseStatusDto {
  return {
    enabled: false,
    pausedUntil: null,
    state: "off",
    activeApp: null,
    cacheStats: {
      bytesUsed: 4 * 1024 * 1024,
      fileCount: 3,
      maxBytes: 20 * 1024 * 1024,
    },
    budget: {
      date: getLocalDateString(),
      bucket: "screen_vlm",
      callsUsed: 10,
      limit: 40,
      tokensIn: 1200,
      tokensOut: 300,
    },
    storageMode: "burn-after-analysis",
    ...overrides,
  };
}

describe("ScreenSenseConsole, ScreenConsentModal & PrivacyBlacklistEditor", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockListen.mockResolvedValue(vi.fn());
    useSettingsStore.getState().reset();
    useScreenSenseStore.getState().reset();
  });

  it("defaults to OFF, gates activation behind Consent Modal, and toggles OFF via screen_disable", async () => {
    let config = makeConfig();
    let status = makeStatus({ enabled: false, state: "off" });

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "settings_get") return config;
      if (cmd === "screen_get_status") return status;
      if (cmd === "screen_enable_with_consent") {
        status = makeStatus({
          enabled: true,
          state: "active",
          activeApp: "Code.exe",
        });
        config = {
          ...config,
          screenSense: {
            ...config.screenSense,
            enabled: true,
            consentVersion: Number(args?.consentVersion ?? 1),
          },
        };
        return status;
      }
      if (cmd === "screen_disable") {
        status = makeStatus({ enabled: false, state: "off" });
        return status;
      }
      return null;
    });

    render(
      <>
        <ScreenSenseConsole />
        <ToastContainer />
      </>,
    );

    const toggle = await screen.findByTestId("screen-sense-toggle");
    expect(toggle).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("screen-sense-state-pill")).toHaveTextContent(
      "已关闭",
    );

    // Click toggle ON -> opens Consent Modal; MUST NOT call screen_enable_with_consent yet
    fireEvent.click(toggle);
    expect(screen.getByTestId("screen-consent-modal")).toBeInTheDocument();
    expect(mockInvoke).not.toHaveBeenCalledWith(
      "screen_enable_with_consent",
      expect.anything(),
    );
    expect(screen.getByTestId("consent-vision-disclosure")).toHaveTextContent(
      "本地离线视觉模式 (Ollama)",
    );

    // Cancel keeps it OFF
    fireEvent.click(screen.getByRole("button", { name: "取消（保持关闭）" }));
    await waitFor(() => {
      expect(screen.queryByTestId("screen-consent-modal")).not.toBeInTheDocument();
    });
    expect(mockInvoke).not.toHaveBeenCalledWith(
      "screen_enable_with_consent",
      expect.anything(),
    );
    expect(toggle).toHaveAttribute("aria-checked", "false");

    // Re-open & Confirm -> invokes screen_enable_with_consent(1)
    fireEvent.click(toggle);
    fireEvent.click(screen.getByRole("button", { name: "我已了解并同意开启" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_enable_with_consent", {
        consentVersion: 1,
      });
    });
    await waitFor(() => {
      expect(toggle).toHaveAttribute("aria-checked", "true");
    });
    expect(screen.getByTestId("screen-sense-state-pill")).toHaveTextContent(
      "感知运行中",
    );

    // Toggle OFF
    fireEvent.click(toggle);
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_disable");
    });
    expect(toggle).toHaveAttribute("aria-checked", "false");
  });

  it("switches Consent Modal disclosure between local Ollama, cloud VLM, and unconfigured Vision slot", async () => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "screen_get_status") return makeStatus();
      return null;
    });

    // Cloud OpenAI vision slot
    useSettingsStore.setState({
      config: makeConfig({
        aiSlots: {
          ...makeConfig().aiSlots,
          vision: {
            provider: "openai",
            baseUrl: "https://api.openai.com/v1",
            model: "gpt-4o",
            enabled: true,
          },
        },
        screenSense: {
          ...makeConfig().screenSense,
          storageMode: "ring-buffer",
        },
      }),
    });

    render(<ScreenSenseConsole />);
    fireEvent.click(screen.getByTestId("screen-sense-toggle"));

    expect(screen.getByTestId("consent-vision-disclosure")).toHaveTextContent(
      "云端视觉分析模式 — 15 分钟 2×2 压缩拼图将发送至已配置的云端 VLM API",
    );
    expect(screen.getByTestId("consent-vision-disclosure")).toHaveTextContent(
      "gpt-4o",
    );
    expect(screen.getByTestId("consent-storage-summary")).toHaveTextContent(
      "ring-buffer",
    );

    // Disabled / unconfigured vision slot
    useSettingsStore.setState({
      config: makeConfig({
        aiSlots: {
          ...makeConfig().aiSlots,
          vision: {
            provider: "disabled",
            baseUrl: "",
            model: "",
            enabled: false,
          },
        },
        screenSense: {
          ...makeConfig().screenSense,
          storageMode: "metadata-only",
        },
      }),
    });

    await waitFor(() => {
      expect(screen.getByTestId("consent-vision-disclosure")).toHaveTextContent(
        "尚未配置可用的 Vision VLM 槽位",
      );
    });
    expect(screen.getByTestId("consent-storage-summary")).toHaveTextContent(
      "metadata-only",
    );
  });

  it("renders live disk/budget gauges, storage controls, pause 30m/today, and purge today confirmation", async () => {
    let config = makeConfig();
    let status = makeStatus({
      enabled: true,
      state: "active",
      cacheStats: {
        bytesUsed: 10 * 1024 * 1024,
        fileCount: 7,
        maxBytes: 20 * 1024 * 1024,
      },
      budget: {
        date: getLocalDateString(),
        bucket: "screen_vlm",
        callsUsed: 40,
        limit: 40,
        tokensIn: 5000,
        tokensOut: 1200,
      },
    });

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "settings_get") return config;
      if (cmd === "screen_get_status") return status;
      if (cmd === "settings_update") {
        const patch = (args?.patch ?? {}) as { screenSense?: Partial<AppConfig["screenSense"]> };
        config = {
          ...config,
          screenSense: { ...config.screenSense, ...(patch.screenSense ?? {}) },
        };
        status = {
          ...status,
          storageMode: config.screenSense.storageMode,
          budget: { ...status.budget, limit: config.screenSense.dailyVlmBudget },
        };
        return config;
      }
      if (cmd === "screen_pause") {
        status = {
          ...status,
          state: "paused",
          pausedUntil: args?.minutes ? "2026-12-12T08:00:00Z" : "2026-12-12T23:59:59Z",
        };
        return status;
      }
      if (cmd === "screen_purge_today") {
        status = {
          ...status,
          cacheStats: {
            bytesUsed: 0,
            fileCount: 0,
            maxBytes: 20 * 1024 * 1024,
          },
        };
        return status.cacheStats;
      }
      return null;
    });

    render(
      <>
        <ScreenSenseConsole />
        <ToastContainer />
      </>,
    );

    await waitFor(() => {
      expect(screen.getByTestId("disk-usage-metric")).toHaveTextContent(
        "10.0 MB / 20.0 MB",
      );
    });
    expect(screen.getByTestId("vlm-budget-metric")).toHaveTextContent("40 / 40 次");
    expect(screen.getByTestId("l0-fallback-notice")).toHaveTextContent(
      "今日配额已耗尽：已自动切换为 l0-text-fallback",
    );

    // Switch to ring-buffer -> shows ringMaxMb slider
    fireEvent.change(screen.getByLabelText("缓存存储模式"), {
      target: { value: "ring-buffer" },
    });
    await waitFor(() => {
      expect(screen.getByTestId("ring-max-slider-wrap")).toBeInTheDocument();
    });
    fireEvent.change(screen.getByLabelText("环形缓存上限 MB"), {
      target: { value: "500" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: { screenSense: { ringMaxMb: 500 } },
      });
    });

    // Update daily VLM budget
    fireEvent.change(screen.getByLabelText("每日 VLM 上限"), {
      target: { value: "60" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: { screenSense: { dailyVlmBudget: 60 } },
      });
    });

    // Pause 30m & Pause today
    fireEvent.click(screen.getByRole("button", { name: "暂停 30 分钟" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_pause", { minutes: 30 });
    });
    expect(screen.getByTestId("screen-paused-notice")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "暂停今日" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_pause", {});
    });

    // Purge today confirmation flow
    fireEvent.click(
      screen.getByRole("button", { name: "立即销毁今日缓存与记录" }),
    );
    expect(screen.getByTestId("purge-today-confirm")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(screen.queryByTestId("purge-today-confirm")).not.toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "立即销毁今日缓存与记录" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "确认销毁" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_purge_today");
    });
    expect(screen.getByTestId("disk-usage-metric")).toHaveTextContent(
      "0.0 MB / 20.0 MB",
    );
  });

  it("manages processBlacklist and titleBlacklistRegex with validation", async () => {
    let config = makeConfig();
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "settings_get") return config;
      if (cmd === "screen_add_blacklist_app") {
        const appName = String(args?.appName ?? "");
        config = {
          ...config,
          screenSense: {
            ...config.screenSense,
            processBlacklist: [...config.screenSense.processBlacklist, appName],
          },
        };
        return config;
      }
      if (cmd === "settings_update") {
        const patch = (args?.patch ?? {}) as { screenSense?: Partial<AppConfig["screenSense"]> };
        config = {
          ...config,
          screenSense: { ...config.screenSense, ...(patch.screenSense ?? {}) },
        };
        return config;
      }
      return null;
    });

    render(
      <>
        <PrivacyBlacklistEditor />
        <ToastContainer />
      </>,
    );

    await waitFor(() => {
      expect(screen.getByTestId("process-blacklist-items")).toHaveTextContent(
        "1password",
      );
    });

    // Add process
    fireEvent.change(screen.getByLabelText("添加黑名单进程"), {
      target: { value: "keepassxc" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加进程" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("screen_add_blacklist_app", {
        appName: "keepassxc",
      });
    });
    expect(screen.getByTestId("process-blacklist-items")).toHaveTextContent(
      "keepassxc",
    );

    // Remove process
    fireEvent.click(screen.getByRole("button", { name: "移除黑名单进程 1password" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: {
          screenSense: { processBlacklist: ["bitwarden", "keepassxc"] },
        },
      });
    });

    // Invalid regex is rejected locally
    fireEvent.change(screen.getByLabelText("添加标题正则"), {
      target: { value: "[unclosed" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加规则" }));
    expect(screen.getByRole("alert")).toHaveTextContent("正则表达式无效");

    // Valid regex added & removed
    fireEvent.change(screen.getByLabelText("添加标题正则"), {
      target: { value: "(?i)Payroll" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加规则" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: {
          screenSense: {
            titleBlacklistRegex: ["(?i)(InPrivate|密码)", "(?i)Payroll"],
          },
        },
      });
    });

    fireEvent.click(
      screen.getByRole("button", { name: "移除标题正则 (?i)Payroll" }),
    );
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: {
          screenSense: {
            titleBlacklistRegex: ["(?i)(InPrivate|密码)"],
          },
        },
      });
    });
  });

  it("renders SettingsWorkbench combining ModelSlotsPanel, ScreenSenseConsole, PrivacyBlacklistEditor, and BrowserBridgePanel", async () => {
    const config = makeConfig();
    const status = makeStatus();
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") return config;
      if (cmd === "screen_get_status") return status;
      if (cmd === "ai_has_secret") return false;
      if (cmd === "privacy_get_audit_log") return [];
      if (cmd === "bridge_get_connection_info") {
        return {
          running: true,
          endpoint: "http://127.0.0.1:27183",
          token: "ambra_bridge_tok_0123456789abcdef",
        };
      }
      return null;
    });

    render(<SettingsWorkbench />);

    await waitFor(() => {
      expect(screen.getByTestId("model-slots-panel")).toBeInTheDocument();
    });
    expect(screen.getByTestId("screen-sense-console")).toBeInTheDocument();
    expect(screen.getByTestId("privacy-blacklist-editor")).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByTestId("browser-bridge-panel")).toHaveTextContent(
        "127.0.0.1:27183",
      );
    });
    expect(screen.getByTestId("bridge-status-badge")).toHaveTextContent("运行中");

    // Filter tabs
    fireEvent.click(screen.getByRole("tab", { name: "屏幕感知与预算" }));
    expect(screen.queryByTestId("model-slots-panel")).not.toBeInTheDocument();
    expect(screen.getByTestId("screen-sense-console")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "隐私脱敏与桥接" }));
    expect(screen.queryByTestId("screen-sense-console")).not.toBeInTheDocument();
    expect(screen.getByTestId("privacy-redaction-panel")).toBeInTheDocument();
    expect(screen.getByTestId("privacy-blacklist-editor")).toBeInTheDocument();
    expect(screen.getByTestId("browser-bridge-panel")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "模型与外观" }));
    expect(screen.getByTestId("model-slots-panel")).toBeInTheDocument();
    expect(screen.queryByTestId("privacy-blacklist-editor")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "全部设置" }));
    expect(screen.getByTestId("model-slots-panel")).toBeInTheDocument();
    expect(screen.getByTestId("screen-sense-console")).toBeInTheDocument();
  });

  it("manages BrowserBridgePanel connection info, token mask/copy/regenerate, and port/enabled settings", async () => {
    let config = makeConfig();
    let bridgeRunning = true;
    let bridgeToken = "ambra_secret_token_abcdef123456";
    const writeTextMock = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: writeTextMock },
      configurable: true,
    });

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "settings_get") return config;
      if (cmd === "bridge_get_connection_info") {
        return {
          running: bridgeRunning,
          endpoint: `http://127.0.0.1:${config.browserBridge.port}`,
          token: bridgeToken,
        };
      }
      if (cmd === "bridge_regenerate_token") {
        bridgeToken = "ambra_rotated_token_xyz987654321";
        return {
          endpoint: `http://127.0.0.1:${config.browserBridge.port}`,
          token: bridgeToken,
        };
      }
      if (cmd === "settings_update") {
        const patch = (args?.patch ?? {}) as {
          browserBridge?: Partial<AppConfig["browserBridge"]>;
        };
        config = {
          ...config,
          browserBridge: {
            ...config.browserBridge,
            ...(patch.browserBridge ?? {}),
          },
        };
        bridgeRunning = config.browserBridge.enabled;
        return config;
      }
      return null;
    });

    render(
      <>
        <BrowserBridgePanel />
        <ToastContainer />
      </>,
    );

    await waitFor(() => {
      expect(screen.getByTestId("bridge-status-badge")).toHaveTextContent(
        "运行中",
      );
    });
    expect(screen.getByTestId("bridge-endpoint-value")).toHaveTextContent(
      "http://127.0.0.1:27183",
    );
    expect(screen.getByTestId("bridge-token-value").textContent).toMatch(
      /^•+$/,
    );

    // Show/hide token toggle
    fireEvent.click(screen.getByRole("button", { name: "显示配对令牌" }));
    expect(screen.getByTestId("bridge-token-value")).toHaveTextContent(
      "ambra_secret_token_abcdef123456",
    );
    fireEvent.click(screen.getByRole("button", { name: "隐藏配对令牌" }));
    expect(screen.getByTestId("bridge-token-value").textContent).toMatch(
      /^•+$/,
    );

    // Copy endpoint & token
    fireEvent.click(screen.getByRole("button", { name: "复制端点" }));
    await waitFor(() => {
      expect(writeTextMock).toHaveBeenCalledWith("http://127.0.0.1:27183");
    });

    fireEvent.click(screen.getByRole("button", { name: "复制令牌" }));
    await waitFor(() => {
      expect(writeTextMock).toHaveBeenCalledWith(
        "ambra_secret_token_abcdef123456",
      );
    });

    // Regenerate token
    fireEvent.click(screen.getByRole("button", { name: "重新生成配对令牌" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("bridge_regenerate_token");
    });
    fireEvent.click(screen.getByRole("button", { name: "显示配对令牌" }));
    expect(screen.getByTestId("bridge-token-value")).toHaveTextContent(
      "ambra_rotated_token_xyz987654321",
    );

    // Invalid port rejected locally
    fireEvent.change(screen.getByLabelText("桥接端口"), {
      target: { value: "80" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存端口" }));
    expect(screen.getByRole("alert")).toHaveTextContent("1024–65535");

    // Valid port saved
    fireEvent.change(screen.getByLabelText("桥接端口"), {
      target: { value: "27999" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存端口" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: { browserBridge: { port: 27999 } },
      });
    });
    await waitFor(() => {
      expect(screen.getByTestId("bridge-endpoint-value")).toHaveTextContent(
        "http://127.0.0.1:27999",
      );
    });

    // Toggle bridge disabled
    const toggle = screen.getByTestId("bridge-enabled-toggle");
    expect(toggle).toHaveAttribute("aria-checked", "true");
    fireEvent.click(toggle);
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("settings_update", {
        patch: { browserBridge: { enabled: false } },
      });
    });
    await waitFor(() => {
      expect(screen.getByTestId("bridge-status-badge")).toHaveTextContent(
        "未启动",
      );
    });
  });

  it("handles BrowserBridgePanel IPC error state cleanly", async () => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") return makeConfig();
      if (cmd === "bridge_get_connection_info") {
        throw { code: "Validation", message: "Bridge keyring unavailable" };
      }
      return null;
    });

    render(<BrowserBridgePanel />);
    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Bridge keyring unavailable",
      );
    });
    expect(screen.getByTestId("bridge-status-badge")).toHaveTextContent(
      "未启动",
    );
  });

  it("handles screenSenseStore error branches, cache stat helpers, and status-changed events", async () => {
    expect(getCacheBytesUsed(null)).toBe(0);
    expect(
      getCacheBytesUsed({
        bytesUsed: 150,
        fileCount: 1,
        maxBytes: 1000,
      }),
    ).toBe(150);

    mockInvoke.mockRejectedValue({
      code: "ScreenCaptureUnavailable",
      message: "No display server",
    });

    const store = useScreenSenseStore.getState();
    expect(await store.loadStatus()).toBeNull();
    expect(useScreenSenseStore.getState().error).toBe("No display server");
    store.clearError();
    expect(useScreenSenseStore.getState().error).toBeNull();

    expect(await store.confirmConsent(1)).toBeNull();
    expect(await store.disableScreenSense()).toBeNull();
    expect(await store.pauseScreenSense(30)).toBeNull();
    expect(await store.loadTimeline("2026-12-12")).toEqual([]);
    expect(await store.deleteBlock("blk_missing")).toBe(false);
    expect(await store.purgeToday()).toBe(false);
    expect(await store.generateDailyDraft("2026-12-12")).toBeNull();
    expect(await store.saveDraftToVault("Daily/x.md", "hi")).toBeNull();
    expect(await store.addBlacklistApp("   ")).toBeNull();
    expect(await store.addBlacklistApp("1password")).toBeNull();

    const listeners: Record<string, (e: { payload: unknown }) => void> = {};
    const unlistenSpy = vi.fn();
    mockListen.mockImplementation(
      async (name: string, cb: (e: { payload: unknown }) => void) => {
        listeners[name] = cb;
        return unlistenSpy;
      },
    );

    const stop = await useScreenSenseStore.getState().subscribeScreenEvents();
    listeners["screen:status-changed"]?.({
      payload: makeStatus({ enabled: true, state: "privacy_blocked" }),
    });
    expect(useScreenSenseStore.getState().status?.state).toBe(
      "privacy_blocked",
    );
    stop();
    expect(unlistenSpy).toHaveBeenCalledTimes(2);
  });
});
