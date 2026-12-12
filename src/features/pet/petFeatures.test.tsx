import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockInvoke = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

import { App, detectAppRoute } from "../../App";
import { useCompanionStore } from "../../stores/companionStore";
import { useEditorStore } from "../../stores/editorStore";
import { useMemoryStore } from "../../stores/memoryStore";
import { usePetStore } from "../../stores/petStore";
import { DesktopPetWidget } from "./DesktopPetWidget";

describe("Anime UI Theme & Interactive Desktop Pet (琥珀酱 + l2d)", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    usePetStore.getState().reset();
    useEditorStore.getState().reset();
    useCompanionStore.getState().reset();
    useMemoryStore.getState().reset();
  });

  it("switches to Anime theme (data-theme='anime') and routes ?window=desktop-pet", () => {
    expect(detectAppRoute("?window=desktop-pet", "")).toBe("desktop-pet");
    expect(detectAppRoute("", "#/desktop-pet")).toBe("desktop-pet");

    const { unmount } = render(<App />);
    const workbench = screen.getByTestId("ambra-workbench");
    expect(workbench).toHaveAttribute("data-theme", "light");
    expect(screen.getByTestId("desktop-pet-minimized")).toBeInTheDocument();

    // Switching to Anime theme activates data-theme="anime" and expands Ambra-chan!
    fireEvent.click(screen.getByLabelText("切换动漫主题"));
    expect(workbench).toHaveAttribute("data-theme", "anime");
    expect(screen.getByTestId("desktop-pet-widget")).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText("切换动漫主题"));
    expect(workbench).toHaveAttribute("data-theme", "light");
    unmount();

    render(<App initialRoute="desktop-pet" initialTheme="anime" />);
    expect(screen.getByTestId("desktop-pet-standalone")).toHaveAttribute(
      "data-theme",
      "anime",
    );
  });

  it("handles head-pat, cheek-poke, Pi Agent events, L2 candidate jump, Pomodoro diary log, and l2d engine switch", async () => {
    const handlers = new Map<string, Array<(ev: { payload: unknown }) => void>>();
    mockListen.mockImplementation(
      async (eventName: string, cb: (ev: { payload: unknown }) => void) => {
        const list = handlers.get(eventName) ?? [];
        list.push(cb);
        handlers.set(eventName, list);
        return () => {};
      },
    );
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "vault_read_doc") {
        return {
          path: "Daily/2026-12-12.md",
          title: "今日记录",
          content: "# 今日记录",
          frontmatter: {},
          tags: [],
          aiExcluded: false,
          wordCount: 4,
          mtimeMs: 1,
          backlinks: [],
          outlinks: [],
        };
      }
      if (cmd === "vault_write_doc") {
        return { path: "Daily/2026-12-12.md", contentHash: "h", wordCount: 10, mtimeMs: 2 };
      }
      if (cmd === "vault_get_tree") return [];
      if (cmd === "pet_set_desktop_window") return true;
      return null;
    });

    const onNavigateTab = vi.fn();
    usePetStore.getState().setMinimized(false);
    render(<DesktopPetWidget theme="anime" onNavigateTab={onNavigateTab} />);

    await waitFor(() => expect(handlers.has("pet:express")).toBe(true));

    // 1. Head-pat & cheek-poke raise affinity
    const initialAffinity = usePetStore.getState().affinity;
    fireEvent.click(screen.getByLabelText("摸摸琥珀酱的头"));
    expect(usePetStore.getState().affinity).toBe(initialAffinity + 2);
    expect(screen.getByTestId("ambra-anime-avatar")).toHaveAttribute(
      "data-emotion",
      "happy",
    );

    fireEvent.click(screen.getByTestId("pet-hit-body"));
    expect(usePetStore.getState().affinity).toBe(initialAffinity + 3);
    expect(screen.getByTestId("ambra-anime-avatar")).toHaveAttribute(
      "data-emotion",
      "shy",
    );

    // 2. Reacts to Pi Agent pet_express & memory:candidates-updated -> clickable navigation
    act(() => {
      handlers.get("pet:express")?.[0]({
        payload: {
          turnId: "t1",
          emotion: "working",
          bubble: "Pi 工具已为你整理完笔记啦！",
          action: "sparkle",
        },
      });
    });
    expect(screen.getByTestId("desktop-pet-bubble")).toHaveTextContent(
      "Pi 工具已为你整理完笔记啦！",
    );

    act(() => {
      useMemoryStore.setState({ pendingCount: 2 });
    });
    fireEvent.click(screen.getByTestId("desktop-pet-bubble"));
    expect(onNavigateTab).toHaveBeenCalledWith("memory");

    // 3. Focus Pomodoro completion + write to Daily note
    act(() => {
      usePetStore.getState().startFocus(1 / 60); // 1 second
      usePetStore.getState().tickFocus();
    });
    expect(usePetStore.getState().completedPomodoros).toBe(1);
    fireEvent.click(screen.getByText("记入日记"));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "vault_write_doc",
        expect.objectContaining({
          content: expect.stringContaining("完成专注陪伴"),
        }),
      );
    });

    // 4. Switch to open-source l2d Live2D engine & release standalone desktop window
    fireEvent.click(screen.getByLabelText("切换 Live2D 模型"));
    fireEvent.click(screen.getByText("开源 Live2D (l2d)"));
    expect(screen.getByTestId("ambra-live2d-host")).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText("释放透明桌面桌宠"));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("pet_set_desktop_window", {
        open: true,
      });
    });
  });
});
