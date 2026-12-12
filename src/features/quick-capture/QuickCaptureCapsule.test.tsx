import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { QuickCaptureCapsule } from "./QuickCaptureCapsule";

const mockInvoke = vi.fn();
const mockListen = vi.fn();
const mockHide = vi.fn();
const mockGetCurrentWebviewWindow = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => mockGetCurrentWebviewWindow(),
}));

describe("QuickCaptureCapsule", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockHide.mockReset();
    mockGetCurrentWebviewWindow.mockReset();

    mockListen.mockResolvedValue(vi.fn());
    mockHide.mockResolvedValue(undefined);
    mockGetCurrentWebviewWindow.mockReturnValue({ hide: mockHide });
  });

  it("renders capsule shell, auto-focuses textarea on mount, and ignores empty save", () => {
    render(<QuickCaptureCapsule theme="dark" />);

    const view = screen.getByTestId("quick-capture-view");
    expect(view).toHaveAttribute("data-theme", "dark");

    const textarea = screen.getByPlaceholderText(/记录此刻想法/);
    expect(textarea).toHaveFocus();

    const saveBtn = screen.getByRole("button", { name: "保存闪念" });
    expect(saveBtn).toBeDisabled();

    fireEvent.keyDown(textarea, { key: "Enter", ctrlKey: true });
    expect(mockInvoke).not.toHaveBeenCalled();

    expect(screen.getByRole("button", { name: "#随想" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
    expect(screen.getByRole("button", { name: "#待办" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
    expect(screen.getByRole("button", { name: "#灵感" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });

  it("supports preset tag toggling, custom tag add/normalize/dedup/remove, and Ctrl+Enter save", async () => {
    mockInvoke.mockResolvedValueOnce({
      path: "Inbox/QuickCapture-2026-12-12.md",
      savedAt: "2026-12-12T06:50:00Z",
    });

    render(<QuickCaptureCapsule theme="light" />);

    const textarea = screen.getByPlaceholderText(/记录此刻想法/);
    const customInput = screen.getByLabelText("自定义标签");
    const addBtn = screen.getByRole("button", { name: "添加标签" });

    // Select and deselect preset tag
    const ideaChip = screen.getByRole("button", { name: "#灵感" });
    fireEvent.click(ideaChip);
    expect(ideaChip).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(ideaChip);
    expect(ideaChip).toHaveAttribute("aria-pressed", "false");

    // Select #随想
    fireEvent.click(screen.getByRole("button", { name: "#随想" }));

    // Blank custom tag input should do nothing
    fireEvent.change(customInput, { target: { value: "  ###  " } });
    fireEvent.keyDown(customInput, { key: "Enter" });
    expect(customInput).toHaveValue("");

    // Add custom tag via Enter with leading #
    fireEvent.change(customInput, { target: { value: "#项目复盘" } });
    fireEvent.keyDown(customInput, { key: "Enter" });
    expect(customInput).toHaveValue("");
    expect(screen.getByRole("button", { name: "#项目复盘" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );

    // Duplicate preset tag via custom input selects existing preset without duplicating
    fireEvent.change(customInput, { target: { value: "#待办" } });
    fireEvent.click(addBtn);
    expect(screen.getAllByRole("button", { name: "#待办" })).toHaveLength(1);
    expect(screen.getByRole("button", { name: "#待办" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );

    // Add another custom tag via + button, then remove it
    fireEvent.change(customInput, { target: { value: "临时" } });
    fireEvent.click(addBtn);
    expect(screen.getByRole("button", { name: "#临时" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "移除标签 临时" }));
    expect(
      screen.queryByRole("button", { name: "#临时" }),
    ).not.toBeInTheDocument();

    // Save via Ctrl+Enter
    fireEvent.change(textarea, { target: { value: "  整理 M3 测试用例  " } });
    fireEvent.keyDown(textarea, { key: "Enter", ctrlKey: true });

    await waitFor(() => {
      expect(screen.getByTestId("quick-capture-feedback")).toHaveTextContent(
        "已存入 Inbox/QuickCapture-2026-12-12.md",
      );
    });

    expect(mockInvoke).toHaveBeenCalledWith("quick_capture_save", {
      text: "整理 M3 测试用例",
      tags: ["随想", "项目复盘", "待办"],
    });
    expect(textarea).toHaveValue("");
    expect(screen.getByRole("button", { name: "#随想" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
    expect(
      screen.queryByRole("button", { name: "#项目复盘" }),
    ).not.toBeInTheDocument();
    expect(mockHide).not.toHaveBeenCalled();
  });

  it("supports Cmd+Enter save and optional hideOnSave without crashing outside Tauri", async () => {
    mockInvoke
      .mockResolvedValueOnce({
        path: "Inbox/QuickCapture-2026-12-12.md",
        savedAt: "2026-12-12T06:51:00Z",
      })
      .mockResolvedValueOnce({
        path: "Inbox/QuickCapture-2026-12-12.md",
        savedAt: "2026-12-12T06:52:00Z",
      });

    render(<QuickCaptureCapsule theme="light" />);

    // Toggle "保存后收起"
    const autoHideBtn = screen.getByRole("button", { name: "保存后收起" });
    expect(autoHideBtn).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(autoHideBtn);
    expect(autoHideBtn).toHaveAttribute("aria-pressed", "true");

    const textarea = screen.getByPlaceholderText(/记录此刻想法/);
    fireEvent.change(textarea, { target: { value: "Cmd+Enter capture" } });
    fireEvent.keyDown(textarea, { key: "Enter", metaKey: true });

    await waitFor(() => {
      expect(mockHide).toHaveBeenCalledTimes(1);
    });
    expect(mockInvoke).toHaveBeenCalledWith("quick_capture_save", {
      text: "Cmd+Enter capture",
    });

    // Outside Tauri runtime: getCurrentWebviewWindow throws synchronously
    mockGetCurrentWebviewWindow.mockImplementationOnce(() => {
      throw new Error("Tauri internals unavailable");
    });

    fireEvent.change(textarea, { target: { value: "Browser fallback" } });
    fireEvent.click(screen.getByRole("button", { name: "保存闪念" }));

    await waitFor(() => {
      expect(screen.getByTestId("quick-capture-feedback")).toHaveTextContent(
        "已存入 Inbox/QuickCapture-2026-12-12.md",
      );
    });
  });

  it("formats IPC errors via formatAmbraError and clears error on Escape or close button", async () => {
    mockInvoke.mockRejectedValueOnce({
      code: "VaultIo",
      message: "No active vault",
    });

    render(<QuickCaptureCapsule theme="light" />);

    const textarea = screen.getByPlaceholderText(/记录此刻想法/);
    fireEvent.change(textarea, { target: { value: "Will fail" } });
    fireEvent.click(screen.getByRole("button", { name: "保存闪念" }));

    await waitFor(() => {
      const feedback = screen.getByTestId("quick-capture-feedback");
      expect(feedback).toHaveTextContent("No active vault");
      expect(feedback).toHaveClass("is-error");
    });

    // Escape clears error and hides window safely
    fireEvent.keyDown(window, { key: "Escape" });

    expect(screen.getByTestId("quick-capture-feedback")).toHaveTextContent(
      "本地优先 · 零上传",
    );
    expect(screen.getByTestId("quick-capture-feedback")).not.toHaveClass(
      "is-error",
    );
    expect(mockHide).toHaveBeenCalledTimes(1);

    // Close button also hides safely even when hide() rejects
    mockHide.mockRejectedValueOnce(new Error("hide rejected"));
    fireEvent.click(screen.getByTestId("quick-capture-close"));
    await waitFor(() => {
      expect(mockHide).toHaveBeenCalledTimes(2);
    });
  });

  it("re-focuses textarea when quick-capture:open Tauri event fires and cleans up listener", async () => {
    let openHandler: ((event: { payload: Record<string, never> }) => void) | undefined;
    const unlisten = vi.fn();

    mockListen.mockImplementation(
      async (
        eventName: string,
        handler: (event: { payload: Record<string, never> }) => void,
      ) => {
        if (eventName === "quick-capture:open") {
          openHandler = handler;
        }
        return unlisten;
      },
    );

    mockInvoke.mockRejectedValueOnce(new Error("Temporary save failure"));

    const onQuickCaptureOpen = vi.fn();
    const { unmount } = render(
      <QuickCaptureCapsule
        theme="light"
        onQuickCaptureOpen={onQuickCaptureOpen}
      />,
    );

    await waitFor(() => {
      expect(mockListen).toHaveBeenCalledWith(
        "quick-capture:open",
        expect.any(Function),
      );
    });

    const textarea = screen.getByPlaceholderText(/记录此刻想法/);
    const closeBtn = screen.getByTestId("quick-capture-close");

    // Trigger an error so we also verify quick-capture:open clears stale error
    fireEvent.change(textarea, { target: { value: "Test" } });
    fireEvent.click(screen.getByRole("button", { name: "保存闪念" }));
    await waitFor(() => {
      expect(screen.getByTestId("quick-capture-feedback")).toHaveTextContent(
        "Temporary save failure",
      );
    });

    closeBtn.focus();
    expect(textarea).not.toHaveFocus();

    act(() => {
      openHandler?.({ payload: {} });
    });

    expect(textarea).toHaveFocus();
    expect(onQuickCaptureOpen).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("quick-capture-feedback")).toHaveTextContent(
      "本地优先 · 零上传",
    );

    unmount();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("handles unmounting before listen resolves and listen rejection", async () => {
    let resolveListen: ((fn: () => void) => void) | undefined;
    const lateUnlisten = vi.fn();

    mockListen.mockImplementationOnce(
      () =>
        new Promise<() => void>((resolve) => {
          resolveListen = resolve;
        }),
    );

    const { unmount } = render(<QuickCaptureCapsule theme="light" />);
    unmount();

    await act(async () => {
      resolveListen?.(lateUnlisten);
    });
    expect(lateUnlisten).toHaveBeenCalledTimes(1);

    mockListen.mockRejectedValueOnce(new Error("event bus unavailable"));
    const second = render(<QuickCaptureCapsule theme="light" />);
    await waitFor(() => {
      expect(mockListen).toHaveBeenCalledTimes(2);
    });
    second.unmount();
  });
});
