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

describe("Desktop Pet (built-in mascot + custom characters + l2d) & appearance entry", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    usePetStore.getState().reset();
    useEditorStore.getState().reset();
    useCompanionStore.getState().reset();
    useMemoryStore.getState().reset();
  });

  it("opens appearance settings from the palette button and routes ?window=desktop-pet", () => {
    expect(detectAppRoute("?window=desktop-pet", "")).toBe("desktop-pet");
    expect(detectAppRoute("", "#/desktop-pet")).toBe("desktop-pet");

    const { unmount } = render(<App />);
    const workbench = screen.getByTestId("ambra-workbench");
    expect(workbench).toHaveAttribute("data-theme", "light");
    expect(screen.getByTestId("desktop-pet-minimized")).toBeInTheDocument();

    // The palette button jumps straight into Settings → 外观与主题
    fireEvent.click(screen.getByLabelText("外观与主题"));
    expect(workbench).toHaveAttribute("data-active-tab", "settings");
    expect(screen.getByTestId("appearance-theme-panel")).toBeInTheDocument();
    expect(screen.queryByTestId("model-slots-panel")).toBeNull();

    // Toggle Zen Focus Mode (Ctrl+Shift+Z) and Left/Right pane resizer double-click reset
    fireEvent.keyDown(window, { key: "Z", ctrlKey: true, shiftKey: true });
    expect(workbench).toHaveAttribute("data-zen-mode", "true");
    expect(workbench).toHaveAttribute("data-left-collapsed", "true");
    fireEvent.keyDown(window, { key: "Z", ctrlKey: true, shiftKey: true });
    expect(workbench).toHaveAttribute("data-zen-mode", "false");

    fireEvent.doubleClick(screen.getByLabelText("调整左侧导航栏宽度"));
    fireEvent.doubleClick(screen.getByLabelText("调整右侧陪伴舱宽度"));

    // Toggle pet visibility via Left Wing cat button
    fireEvent.click(screen.getByLabelText("显示或隐藏桌宠"));
    expect(screen.queryByTestId("desktop-pet-minimized")).toBeNull();
    fireEvent.click(screen.getByLabelText("显示或隐藏桌宠"));
    expect(screen.getByTestId("desktop-pet-widget")).toBeInTheDocument();

    // Clicking the settings nav item resets the section filter to "all"
    fireEvent.click(screen.getByRole("button", { name: "系统设置" }));
    expect(screen.getByTestId("model-slots-panel")).toBeInTheDocument();
    unmount();

    render(<App initialRoute="desktop-pet" initialTheme="dark" />);
    expect(screen.getByTestId("desktop-pet-standalone")).toHaveAttribute(
      "data-theme",
      "dark",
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
    render(<DesktopPetWidget theme="dark" onNavigateTab={onNavigateTab} />);

    await waitFor(() => expect(handlers.has("pet:express")).toBe(true));

    // 1. Head-pat & cheek-poke raise affinity; TieShan Kun 8x9 sprite-sheet row follows the emotion
    const initialAffinity = usePetStore.getState().affinity;
    fireEvent.click(screen.getByLabelText("摸头打气"));
    expect(usePetStore.getState().affinity).toBe(initialAffinity + 2);
    expect(screen.getByTestId("ambra-builtin-avatar")).toHaveAttribute(
      "data-emotion",
      "happy",
    );
    expect(screen.getByTestId("ambra-builtin-avatar")).toHaveAttribute("data-row", "4");
    expect(screen.getByTestId("mascot-basketball")).toHaveAttribute("data-anim", "is-spin");

    fireEvent.click(screen.getByTestId("pet-hit-body"));
    expect(usePetStore.getState().affinity).toBe(initialAffinity + 3);
    expect(screen.getByTestId("ambra-builtin-avatar")).toHaveAttribute(
      "data-emotion",
      "shy",
    );
    expect(screen.getByTestId("ambra-builtin-avatar")).toHaveAttribute("data-row", "3");
    expect(screen.getByTestId("mascot-basketball")).toHaveAttribute("data-anim", "is-hug");

    fireEvent.click(screen.getByTestId("pet-hit-head"));
    expect(usePetStore.getState().affinity).toBe(initialAffinity + 5);
    fireEvent.click(screen.getByLabelText("传球律动"));
    expect(usePetStore.getState().affinity).toBe(initialAffinity + 6);
    expect(screen.getByTestId("desktop-pet-bubble").textContent).not.toBe("");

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

    // 5. Quick Capture, Quick Chat, Today Diary, Pomodoro start/pause, Pi tool events & Minimize/Restore
    fireEvent.click(screen.getByLabelText("桌宠记闪念"));
    fireEvent.change(screen.getByLabelText("桌宠快速记闪念"), {
      target: { value: "桌宠记录的灵感" },
    });
    mockInvoke.mockImplementationOnce(async () => ({
      path: "Inbox/QuickCapture-2026-12-12.md",
      savedAt: "2026-12-12T10:00:00Z",
    }));
    fireEvent.click(screen.getByLabelText("提交桌宠输入"));
    await waitFor(() => {
      expect(screen.getByTestId("desktop-pet-bubble")).toHaveTextContent(
        "闪念已存好",
      );
    });

    fireEvent.click(screen.getByLabelText("桌宠快聊"));
    fireEvent.change(screen.getByLabelText("向桌宠发送快聊"), {
      target: { value: "你好呀" },
    });
    fireEvent.click(screen.getByLabelText("提交桌宠输入"));

    fireEvent.click(screen.getByLabelText("打开今日日记"));
    await waitFor(() => {
      expect(onNavigateTab).toHaveBeenCalledWith("editor");
    });

    fireEvent.click(screen.getByLabelText("开启桌宠专注番茄钟"));
    expect(usePetStore.getState().focusRunning).toBe(true);
    fireEvent.click(screen.getByLabelText("暂停桌宠番茄钟"));
    expect(usePetStore.getState().focusRunning).toBe(false);
    usePetStore.getState().resetFocus(25);

    act(() => {
      handlers.get("pi:agent-event")?.[0]({
        payload: {
          type: "tool_execution_start",
          turnId: "t_pi",
          toolCallId: "c1",
          toolName: "vault_write_note",
          toolLabel: "写入闪念或日记",
          args: {},
        },
      });
      handlers.get("pi:agent-event")?.[0]({
        payload: {
          type: "tool_execution_end",
          turnId: "t_pi",
          toolCallId: "c1",
          toolName: "vault_write_note",
          toolLabel: "写入闪念或日记",
          preview: "ok",
          details: {},
          isError: false,
        },
      });
      handlers.get("companion:proactive-message")?.[0]({
        payload: {
          sessionId: "s1",
          reason: "check_in",
          message: {
            id: "m_p",
            sessionId: "s1",
            role: "assistant",
            bubbles: ["记得喝口温水休息一下哦~"],
            innerThought: null,
            citations: [],
            origin: "proactive",
            createdAt: "2026-12-12T10:00:00Z",
          },
        },
      });
    });
    expect(screen.getByTestId("desktop-pet-bubble")).toHaveTextContent(
      "记得喝口温水休息一下哦~",
    );

    fireEvent.click(screen.getByLabelText("最小化桌宠"));
    expect(screen.getByTestId("desktop-pet-minimized")).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText("唤醒桌宠"));
    expect(screen.getByTestId("desktop-pet-widget")).toBeInTheDocument();

    // 6. Active spritesheet character renders SpriteSheetPet in DesktopPetWidget
    act(() => {
      usePetStore.setState({
        characterId: "tieshan-kun",
        characters: [
          {
            manifest: {
              schema: 1,
              id: "tieshan-kun",
              name: "TieShan Kun",
              author: "Codex",
              version: "1.0.0",
              renderer: "spritesheet",
              spritesheet: {
                image: "spritesheet.webp",
                cols: 8,
                rows: 9,
                frameWidth: 192,
                frameHeight: 208,
                fps: 8,
                states: { idle: { row: 0, frames: 6 }, happy: { row: 4, frames: 5 } },
              },
            },
            dir: "D:/pets/tieshan-kun",
            statePaths: {},
            spritesheetPath: "D:/pets/tieshan-kun/spritesheet.webp",
            soundPath: null,
            modelPath: null,
          },
        ],
      });
    });
    expect(screen.getByTestId("spritesheet-pet")).toBeInTheDocument();
  });

  it("syncs companion mood to pet emotion and renders standalone mini-chat replies", async () => {
    const handlers = new Map<string, Array<(ev: { payload: unknown }) => void>>();
    mockListen.mockImplementation(
      async (eventName: string, cb: (ev: { payload: unknown }) => void) => {
        const list = handlers.get(eventName) ?? [];
        list.push(cb);
        handlers.set(eventName, list);
        return () => {};
      },
    );
    mockInvoke.mockResolvedValue(null);

    usePetStore.getState().setMinimized(false);
    render(<DesktopPetWidget theme="light" standalone />);

    await waitFor(() => {
      expect(handlers.has("companion:state-updated")).toBe(true);
      expect(handlers.has("chat:turn-complete")).toBe(true);
    });

    const emit = (name: string, payload: unknown) => {
      for (const cb of handlers.get(name) ?? []) {
        cb({ payload });
      }
    };

    act(() => {
      emit("companion:state-updated", {
        relationMode: "companion",
        moodValence: 0.6,
        moodArousal: 0.4,
      });
    });
    expect(usePetStore.getState().emotion).toBe("happy");

    act(() => {
      emit("companion:state-updated", {
        relationMode: "intimate",
        moodValence: 0.3,
        moodArousal: 0.4,
      });
    });
    expect(usePetStore.getState().emotion).toBe("shy");

    act(() => {
      emit("companion:state-updated", {
        relationMode: "twin",
        moodValence: -0.5,
        moodArousal: 0.2,
      });
    });
    expect(usePetStore.getState().emotion).toBe("sleepy");

    act(() => {
      emit("companion:state-updated", {
        relationMode: "twin",
        moodValence: 0.1,
        moodArousal: 0.75,
      });
    });
    expect(usePetStore.getState().emotion).toBe("focus");

    act(() => {
      emit("companion:state-updated", {
        relationMode: "twin",
        moodValence: 0.0,
        moodArousal: 0.3,
      });
    });
    expect(usePetStore.getState().emotion).toBe("idle");

    act(() => {
      emit("chat:turn-complete", {
        turnId: "turn_pet_1",
        bubbles: [
          "这是一条在独立桌宠窗口中直接回显的超长回复，用来验证当主窗口最小化或关闭陪伴舱时桌宠依然能正常展示并合理截断显示给用户看的内容，确保超过七十二个字符之后自动添加省略号提示。",
        ],
        moodValence: 0.55,
        moodArousal: 0.45,
      });
    });
    expect(screen.getByTestId("desktop-pet-bubble").textContent).toContain(
      "这是一条在独立桌宠窗口中直接回显的超长回复",
    );
    expect(screen.getByTestId("desktop-pet-bubble").textContent?.endsWith("…")).toBe(
      true,
    );
  });
});
