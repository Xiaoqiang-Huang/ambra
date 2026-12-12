import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App, detectAppRoute } from "./App";

const mockInvoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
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
  });

  it("renders 3-pane layout, toggles theme, left wing, and right cabin", () => {
    render(<App />);

    const workbench = screen.getByTestId("ambra-workbench");
    expect(workbench).toHaveAttribute("data-theme", "light");
    expect(workbench).toHaveAttribute("data-left-collapsed", "false");
    expect(workbench).toHaveAttribute("data-cabin-mode", "expanded");
    expect(screen.getByTestId("default-center-paper")).toBeInTheDocument();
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
  });

  it("switches center tabs and responds to screen-sense status pill", () => {
    render(
      <App
        screenStatus={{ enabled: true, state: "active" }}
      />,
    );

    expect(screen.getByText("屏幕感知 · active")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "五维记忆" }));
    expect(screen.getByText("Ambra / 五维记忆")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /屏幕感知 · active/ }));
    expect(screen.getByText("Ambra / 屏幕时间轴")).toBeInTheDocument();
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
});
