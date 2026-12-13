import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App, detectAppRoute } from "./App";
import { useEditorStore } from "./stores/editorStore";
import { useSettingsStore } from "./stores/settingsStore";
import { useVaultStore } from "./stores/vaultStore";

const mockInvoke = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

describe("detectAppRoute", () => {
  it("detects quick-capture via query param or hash route", () => {
    expect(detectAppRoute("?window=quick-capture", "")).toBe("quick-capture");
    expect(detectAppRoute("", "#/quick-capture")).toBe("quick-capture");
    expect(detectAppRoute("", "#/quick-capture?source=tray")).toBe(
      "quick-capture",
    );
    expect(detectAppRoute("", "")).toBe("main");
  });
});

describe("App 3-pane Luminous Glass shell", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    useVaultStore.getState().reset();
    useEditorStore.getState().reset();
    useSettingsStore.getState().reset();
  });

  it("renders 3-pane layout with wired M1 views, toggles theme, left wing, and right cabin", async () => {
    mockInvoke.mockResolvedValue({ nodes: [], edges: [] });

    render(<App />);

    const workbench = screen.getByTestId("ambra-workbench");
    expect(workbench).toHaveAttribute("data-theme", "light");
    expect(workbench).toHaveAttribute("data-left-collapsed", "false");
    expect(workbench).toHaveAttribute("data-cabin-mode", "expanded");
    expect(screen.getByTestId("vault-workbench")).toBeInTheDocument();
    expect(screen.getByTestId("vault-file-tree")).toBeInTheDocument();
    expect(screen.getByTestId("default-right-cabin")).toBeInTheDocument();

    // Theme toggle -> dark -> light
    const themeBtn = screen.getByRole("button", { name: "切换明暗主题" });
    fireEvent.click(themeBtn);
    expect(workbench).toHaveAttribute("data-theme", "dark");
    fireEvent.click(themeBtn);
    expect(workbench).toHaveAttribute("data-theme", "light");

    // Left wing collapse -> expand
    fireEvent.click(screen.getByRole("button", { name: "折叠侧边栏" }));
    expect(workbench).toHaveAttribute("data-left-collapsed", "true");
    fireEvent.click(screen.getByRole("button", { name: "展开侧边栏" }));
    expect(workbench).toHaveAttribute("data-left-collapsed", "false");

    // Right cabin -> ribbon -> expand -> collapsed -> expand
    fireEvent.click(screen.getByRole("button", { name: "收起为呼吸球" }));
    expect(workbench).toHaveAttribute("data-cabin-mode", "ribbon");
    fireEvent.click(screen.getByText("陪伴舱已收起 · 点击展开"));
    expect(workbench).toHaveAttribute("data-cabin-mode", "expanded");

    fireEvent.click(screen.getByRole("button", { name: "折叠陪伴舱" }));
    expect(workbench).toHaveAttribute("data-cabin-mode", "collapsed");
    fireEvent.click(screen.getByRole("button", { name: "展开陪伴舱" }));
    expect(workbench).toHaveAttribute("data-cabin-mode", "expanded");

    // Global shortcuts: Ctrl+O opens QuickSwitcher, Ctrl+Shift+F switches to search
    fireEvent.keyDown(window, { key: "o", ctrlKey: true });
    expect(screen.getByTestId("quick-switcher")).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });

    fireEvent.keyDown(window, { key: "F", ctrlKey: true, shiftKey: true });
    expect(screen.getByTestId("global-search")).toBeInTheDocument();

    // Graph view tab
    fireEvent.click(screen.getByRole("button", { name: "知识图谱" }));
    await waitFor(() => {
      expect(screen.getByTestId("graph-view")).toBeInTheDocument();
    });
  });

  it("switches center tabs including M2/M4 placeholders and responds to screen-sense status pill", () => {
    render(
      <App
        screenStatus={{ enabled: true, state: "active" }}
      />,
    );

    expect(screen.getByText("屏幕感知 · active")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "五维记忆" }));
    expect(screen.getByText("Ambra / 五维记忆")).toBeInTheDocument();
    expect(screen.getByTestId("default-center-paper")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /屏幕感知 · active/ }));
    expect(screen.getByText("Ambra / 屏幕时间轴")).toBeInTheDocument();
    expect(screen.getByTestId("default-center-paper")).toBeInTheDocument();
  });

  it("renders OnboardingWizard by default when onboardingCompleted is false", () => {
    render(<App onboardingCompleted={false} />);
    expect(screen.getByTestId("onboarding-gate-host")).toBeInTheDocument();
    expect(screen.getByTestId("onboarding-wizard")).toBeInTheDocument();
  });

  it("supports extension slots (CenterViewSlot, RightCabinSlot, SettingsSlot, OnboardingGate)", () => {
    const onComplete = vi.fn();
    render(
      <App
        onboardingCompleted={false}
        onCompleteOnboarding={onComplete}
        OnboardingGate={({ completeOnboarding }) => (
          <button type="button" onClick={completeOnboarding}>
            完成引导
          </button>
        )}
        CenterViewSlot={({ activeTab }) => (
          <div data-testid="custom-center">{activeTab}</div>
        )}
        RightCabinSlot={<div data-testid="custom-cabin">Custom Cabin</div>}
        SettingsSlot={({ theme }) => (
          <div data-testid="custom-settings">Settings:{theme}</div>
        )}
      />,
    );

    expect(screen.getByTestId("onboarding-gate-host")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "完成引导" }));
    expect(onComplete).toHaveBeenCalledTimes(1);

    expect(screen.getByTestId("custom-center")).toHaveTextContent("editor");
    expect(screen.getByTestId("custom-cabin")).toHaveTextContent("Custom Cabin");

    fireEvent.click(screen.getByRole("button", { name: "系统设置" }));
    expect(screen.getByTestId("custom-settings")).toHaveTextContent(
      "Settings:light",
    );
  });

  it("renders quick-capture route and saves via quick_capture_save IPC", async () => {
    mockInvoke.mockResolvedValueOnce({
      path: "Inbox/QuickCapture-2026-12-12.md",
      savedAt: "2026-12-12T05:30:00Z",
    });

    render(<App initialRoute="quick-capture" />);

    expect(screen.getByTestId("quick-capture-view")).toBeInTheDocument();
    const textarea = screen.getByPlaceholderText(/记录此刻想法/);
    fireEvent.change(textarea, { target: { value: "Remember to test NSIS" } });
    fireEvent.click(screen.getByRole("button", { name: "保存闪念" }));

    await waitFor(() => {
      expect(screen.getByTestId("quick-capture-feedback")).toHaveTextContent(
        "已存入 Inbox/QuickCapture-2026-12-12.md",
      );
    });
    expect(mockInvoke).toHaveBeenCalledWith("quick_capture_save", {
      text: "Remember to test NSIS",
    });
  });

  it("renders custom QuickCaptureRoute slot and handles quick-capture errors", async () => {
    const { unmount } = render(
      <App
        initialRoute="quick-capture"
        QuickCaptureRoute={({ theme }) => (
          <div data-testid="custom-quick-capture">{theme}</div>
        )}
      />,
    );
    expect(screen.getByTestId("custom-quick-capture")).toHaveTextContent(
      "light",
    );
    unmount();

    mockInvoke.mockRejectedValueOnce({
      code: "VaultIo",
      message: "No active vault",
    });
    render(<App initialRoute="quick-capture" initialTheme="dark" />);
    const textarea = screen.getByPlaceholderText(/记录此刻想法/);
    fireEvent.change(textarea, { target: { value: "Ctrl+Enter note" } });
    fireEvent.keyDown(textarea, { key: "Enter", ctrlKey: true });

    await waitFor(() => {
      expect(screen.getByTestId("quick-capture-feedback")).toHaveTextContent(
        "No active vault",
      );
    });
  });

  it("bootstraps settings, vault, and watcher events when autoBootstrap is enabled", async () => {
    const unlisten = vi.fn();
    mockListen.mockResolvedValue(unlisten);
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") {
        return {
          vaultPath: "D:/BootVault",
          recentVaults: [],
          theme: "dark",
          language: "zh-CN",
          onboardingCompleted: true,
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
        };
      }
      if (cmd === "vault_open_or_create") {
        return {
          vaultId: "boot",
          rootPath: "D:/BootVault",
          name: "BootVault",
          docCount: 0,
        };
      }
      if (cmd === "vault_get_tree") return [];
      return null;
    });

    const { unmount } = render(<App autoBootstrap />);
    await waitFor(() => {
      expect(screen.getByTestId("ambra-workbench")).toHaveAttribute(
        "data-theme",
        "dark",
      );
    });
    expect(mockInvoke).toHaveBeenCalledWith("vault_open_or_create", {
      path: "D:/BootVault",
      createIfMissing: false,
    });
    expect(mockListen).toHaveBeenCalledWith(
      "vault:index-updated",
      expect.any(Function),
    );
    expect(mockListen).toHaveBeenCalledWith(
      "companion:state-updated",
      expect.any(Function),
    );
    expect(mockListen).toHaveBeenCalledWith(
      "memory:candidates-updated",
      expect.any(Function),
    );
    expect(mockListen).toHaveBeenCalledWith(
      "pet:express",
      expect.any(Function),
    );
    const registeredCount = mockListen.mock.calls.length;
    expect(registeredCount).toBeGreaterThanOrEqual(3);
    unmount();
    expect(unlisten).toHaveBeenCalledTimes(registeredCount);
  });
});
