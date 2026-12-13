import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AssistantTurnPayload,
  ChatMessageDto,
  ChatSessionDto,
  ChatTurnCancelledEvent,
  ChatTurnDeltaEvent,
  ChatTurnErrorEvent,
  CompanionProactiveMessageEvent,
  CompanionStateDto,
  OpenLoopDto,
} from "../../lib/types";

const mockInvoke = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

import { App } from "../../App";
import {
  computeBubbleDelayMs,
  useCompanionStore,
} from "../../stores/companionStore";
import { useEditorStore } from "../../stores/editorStore";
import { useSettingsStore } from "../../stores/settingsStore";
import {
  BubbleStream,
  ChatCabin,
  InnerThoughtFold,
  ModeSwitcher,
  OpenLoopsBar,
  RoundtablePanel,
} from "./index";

function makeSession(
  id: string,
  overrides: Partial<ChatSessionDto> = {},
): ChatSessionDto {
  return {
    id,
    title: `会话 ${id}`,
    mode: "companion",
    createdAt: "2026-12-12T05:00:00Z",
    updatedAt: "2026-12-12T05:00:00Z",
    ...overrides,
  };
}

function makeState(
  overrides: Partial<CompanionStateDto> = {},
): CompanionStateDto {
  return {
    relationMode: "twin",
    moodValence: 0.32,
    moodArousal: 0.45,
    moodLabel: "清醒敏锐",
    moodReason: "讨论进展顺利",
    lastUserInteractionAt: "2026-12-12T06:00:00Z",
    lastProactiveAt: null,
    todayProactiveCount: 0,
    updatedAt: "2026-12-12T06:00:00Z",
    ...overrides,
  };
}

function makeOpenLoop(
  id: string,
  overrides: Partial<OpenLoopDto> = {},
): OpenLoopDto {
  return {
    id,
    topic: `跟进事项 ${id}`,
    detail: `详细内容 ${id}`,
    emotionalWeight: 0.78,
    dueAfter: "2026-12-13T09:00:00Z",
    expiresAt: "2026-12-20T09:00:00Z",
    sourceRef: "Notes/Plan.md",
    status: "open",
    createdAt: "2026-12-12T05:00:00Z",
    updatedAt: "2026-12-12T05:00:00Z",
    ...overrides,
  };
}

function setupEventBus() {
  const listeners = new Map<string, ((e: { payload: unknown }) => void)[]>();
  const unlistenSpy = vi.fn();

  mockListen.mockImplementation(
    async (event: string, cb: (e: { payload: unknown }) => void) => {
      const list = listeners.get(event) ?? [];
      list.push(cb);
      listeners.set(event, list);
      return () => {
        unlistenSpy(event);
      };
    },
  );

  const emit = <T,>(event: string, payload: T) => {
    const list = listeners.get(event) ?? [];
    for (const cb of list) {
      cb({ payload });
    }
  };

  return { emit, unlistenSpy };
}

describe("computeBubbleDelayMs", () => {
  it("clamps delay to [600, 1800] based on 500 + len * 35", () => {
    expect(computeBubbleDelayMs("hi")).toBe(600);
    expect(computeBubbleDelayMs("a".repeat(10))).toBe(850);
    expect(computeBubbleDelayMs("a".repeat(50))).toBe(1800);
  });
});

describe("useCompanionStore & BubbleDispatcher", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    useCompanionStore.getState().reset();
    useEditorStore.getState().reset();
  });

  afterEach(() => {
    vi.useRealTimers();
    useCompanionStore.getState().reset();
  });

  it("delivers bubbles sequentially via timers and captures interruptedUnreadBubbles on mid-dispatch user interruption", async () => {
    vi.useFakeTimers();
    const { emit, unlistenSpy } = setupEventBus();

    useCompanionStore.setState({
      sessions: [makeSession("sess_1")],
      activeSessionId: "sess_1",
      messagesBySession: { sess_1: [] },
    });

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "chat_send_message") {
        return { turnId: "turn_next" };
      }
      return null;
    });

    const unlisten = await useCompanionStore
      .getState()
      .subscribeCompanionEvents();

    const b1 = "第一句简短回应";
    const b2 = "第二句需要被中断的未读气泡内容";
    const b3 = "第三句同样尚未展示的气泡";
    const expectedDelay1 = computeBubbleDelayMs(b1);

    const payload: AssistantTurnPayload = {
      turnId: "turn_1",
      sessionId: "sess_1",
      innerThought: "用户刚才略显焦虑，先稳定节奏",
      bubbles: [b1, b2, b3],
      moodLabel: "温和关切",
      moodValence: 0.45,
      moodArousal: 0.38,
      citations: ["日记/2026-12-12.md"],
      newOpenLoops: [makeOpenLoop("loop_new")],
      usedFastPath: true,
    };

    act(() => {
      emit("chat:turn-complete", payload);
    });

    expect(useCompanionStore.getState().isTypingBubble).toBe(true);
    expect(useCompanionStore.getState().dispatchingQueue?.remainingBubbles).toEqual([
      b1,
      b2,
      b3,
    ]);
    expect(useCompanionStore.getState().openLoops).toHaveLength(1);

    // Advance by first bubble delay -> b1 revealed, b2 & b3 still pending
    act(() => {
      vi.advanceTimersByTime(expectedDelay1);
    });

    const midQueue = useCompanionStore.getState().dispatchingQueue;
    expect(midQueue?.shownBubbles).toEqual([b1]);
    expect(midQueue?.remainingBubbles).toEqual([b2, b3]);
    expect(useCompanionStore.getState().isTypingBubble).toBe(true);

    // User interrupts mid-dispatch by sending a new message!
    let nextTurnId: string | null = null;
    await act(async () => {
      nextTurnId = await useCompanionStore
        .getState()
        .sendMessage("等等，我想先换个角度聊", "auto", "Notes/Focus.md");
    });

    expect(nextTurnId).toBe("turn_next");
    expect(mockInvoke).toHaveBeenCalledWith("chat_send_message", {
      sessionId: "sess_1",
      text: "等等，我想先换个角度聊",
      mode: "auto",
      contextDocPath: "Notes/Focus.md",
      interruptedUnreadBubbles: [b2, b3],
    });

    // Dispatch queue cancelled, shown bubble frozen as interrupted assistant message,
    // and interruptedUnreadBubbles cleared once sent.
    expect(useCompanionStore.getState().dispatchingQueue).toBeNull();
    expect(useCompanionStore.getState().isTypingBubble).toBe(false);
    expect(useCompanionStore.getState().interruptedUnreadBubbles).toEqual([]);

    const msgs = useCompanionStore.getState().messagesBySession.sess_1;
    expect(msgs).toHaveLength(2);
    expect(msgs[0].role).toBe("assistant");
    expect(msgs[0].bubbles).toEqual([b1]);
    expect(
      useCompanionStore.getState().interruptedMessageIds[msgs[0].id],
    ).toBe(true);
    expect(msgs[1].role).toBe("user");
    expect(msgs[1].bubbles).toEqual(["等等，我想先换个角度聊"]);

    // Advancing timers further must not resurrect old bubbles
    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(useCompanionStore.getState().messagesBySession.sess_1).toHaveLength(2);

    unlisten();
    expect(unlistenSpy).toHaveBeenCalledTimes(7);
  });

  it("completes full sequential bubble delivery when not interrupted", async () => {
    vi.useFakeTimers();
    const { emit } = setupEventBus();

    useCompanionStore.setState({
      sessions: [makeSession("sess_1")],
      activeSessionId: "sess_1",
      messagesBySession: { sess_1: [] },
    });

    const unlisten = await useCompanionStore
      .getState()
      .subscribeCompanionEvents();

    act(() => {
      emit<AssistantTurnPayload>("chat:turn-complete", {
        turnId: "turn_done",
        sessionId: "sess_1",
        innerThought: "内在独白",
        bubbles: ["第一条", "第二条"],
        moodLabel: "平静",
        moodValence: 0.2,
        moodArousal: 0.3,
        citations: [],
        newOpenLoops: [],
        usedFastPath: true,
      });
    });

    act(() => {
      vi.advanceTimersByTime(computeBubbleDelayMs("第一条"));
    });
    expect(useCompanionStore.getState().dispatchingQueue?.shownBubbles).toEqual([
      "第一条",
    ]);

    act(() => {
      vi.advanceTimersByTime(computeBubbleDelayMs("第二条"));
    });
    expect(useCompanionStore.getState().dispatchingQueue).toBeNull();
    expect(useCompanionStore.getState().isTypingBubble).toBe(false);
    expect(useCompanionStore.getState().messagesBySession.sess_1).toHaveLength(1);
    expect(
      useCompanionStore.getState().messagesBySession.sess_1[0].bubbles,
    ).toEqual(["第一条", "第二条"]);

    unlisten();
  });

  it("resets streaming state cleanly on chat:turn-error, chat:turn-cancelled, and cancels active turn on new send", async () => {
    const { emit } = setupEventBus();
    mockInvoke.mockResolvedValue({ turnId: "turn_new" });

    const unlisten = await useCompanionStore
      .getState()
      .subscribeCompanionEvents();

    act(() => {
      emit<ChatTurnDeltaEvent>("chat:turn-delta", {
        turnId: "turn_a",
        delta: "经历检索中...",
        phase: "roundtable",
        role: "experience-memory",
        round: 1,
      });
      emit<ChatTurnDeltaEvent>("chat:turn-delta", {
        turnId: "turn_a",
        delta: "补充线索",
        phase: "roundtable",
        role: "experience-memory",
        round: 1,
      });
    });

    expect(useCompanionStore.getState().activeTurnId).toBe("turn_a");
    expect(useCompanionStore.getState().turnPhase).toBe("roundtable");
    expect(useCompanionStore.getState().streamingDeltas[0].text).toBe(
      "经历检索中...补充线索",
    );

    act(() => {
      emit<ChatTurnErrorEvent>("chat:turn-error", {
        turnId: "turn_a",
        sessionId: "sess_1",
        error: { code: "AiProvider", message: "API 限流" },
      });
    });

    expect(useCompanionStore.getState().activeTurnId).toBeNull();
    expect(useCompanionStore.getState().turnPhase).toBeNull();
    expect(useCompanionStore.getState().streamingDeltas).toEqual([]);
    expect(useCompanionStore.getState().isTypingBubble).toBe(false);
    expect(useCompanionStore.getState().turnError).toBe("API 限流");

    // Cancelled event clears active turn without error
    useCompanionStore.setState({
      activeTurnId: "turn_b",
      turnPhase: "thinking",
      isTypingBubble: true,
    });
    act(() => {
      emit<ChatTurnCancelledEvent>("chat:turn-cancelled", {
        turnId: "turn_b",
        sessionId: "sess_1",
      });
    });
    expect(useCompanionStore.getState().activeTurnId).toBeNull();
    expect(useCompanionStore.getState().turnPhase).toBeNull();
    expect(useCompanionStore.getState().isTypingBubble).toBe(false);

    // State update & proactive message events
    act(() => {
      emit("companion:state-updated", makeState({ relationMode: "intimate" }));
      const proactiveMsg: ChatMessageDto = {
        id: "pro_1",
        sessionId: "sess_1",
        role: "assistant",
        bubbles: ["夜深了，记得休息"],
        innerThought: null,
        citations: [],
        origin: "proactive",
        createdAt: "2026-12-12T23:40:00Z",
      };
      emit<CompanionProactiveMessageEvent>("companion:proactive-message", {
        sessionId: "sess_1",
        message: proactiveMsg,
        reason: "late-night",
      });
      // Duplicate proactive event ignored
      emit<CompanionProactiveMessageEvent>("companion:proactive-message", {
        sessionId: "sess_1",
        message: proactiveMsg,
        reason: "late-night",
      });
    });

    expect(useCompanionStore.getState().companionState?.relationMode).toBe(
      "intimate",
    );
    expect(useCompanionStore.getState().messagesBySession.sess_1).toHaveLength(1);

    // Sending while activeTurnId exists cancels old turn first
    useCompanionStore.setState({
      sessions: [makeSession("sess_1")],
      activeSessionId: "sess_1",
      activeTurnId: "turn_inflight",
    });
    await act(async () => {
      await useCompanionStore.getState().sendMessage("新问题", "auto");
    });
    expect(mockInvoke).toHaveBeenCalledWith("chat_cancel_turn", {
      turnId: "turn_inflight",
    });
    expect(mockInvoke).toHaveBeenCalledWith("chat_send_message", {
      sessionId: "sess_1",
      text: "新问题",
      mode: "auto",
    });

    unlisten();
  });

  it("handles IPC errors gracefully in store actions", async () => {
    mockInvoke.mockRejectedValue(new Error("Companion IPC offline"));
    mockListen.mockRejectedValue(new Error("Bus offline"));

    await useCompanionStore.getState().loadInitial();
    expect(useCompanionStore.getState().turnError).toBe("Companion IPC offline");

    expect(await useCompanionStore.getState().createSession()).toBeNull();
    expect(await useCompanionStore.getState().selectSession("s1")).toEqual([]);
    expect(await useCompanionStore.getState().setRelationMode("twin")).toBeNull();
    expect(
      await useCompanionStore.getState().resolveOpenLoop("l1", "resolved"),
    ).toBe(false);

    useCompanionStore.setState({ activeTurnId: "t1" });
    expect(
      await useCompanionStore.getState().interjectRoundtable("补充一点"),
    ).toBe(false);
    await useCompanionStore.getState().cancelActiveTurn();
    expect(useCompanionStore.getState().activeTurnId).toBeNull();

    const stop = await useCompanionStore.getState().subscribeCompanionEvents();
    stop();
  });
});

describe("Companion M3 UI components", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    window.localStorage.removeItem("ambra.intimate.boundaryAck");
    useCompanionStore.getState().reset();
    useEditorStore.getState().reset();
  });

  it("ModeSwitcher switches twin / companion / intimate and renders mood aura badge", async () => {
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "companion_set_mode") {
        const mode = (args?.relationMode as "twin" | "companion" | "intimate") ?? "twin";
        return makeState({ relationMode: mode });
      }
      if (cmd === "companion_get_relationship_profile") {
        return {
          userNickname: "",
          companionName: "Ambra",
          sharedInsideJokes: "",
          anniversaries: "",
          intimateBoundaryAck: false,
        };
      }
      if (cmd === "companion_save_relationship_profile") {
        const profile = args?.profile as Record<string, unknown> | undefined;
        return {
          userNickname: "",
          companionName: "Ambra",
          sharedInsideJokes: "",
          anniversaries: "",
          intimateBoundaryAck: Boolean(profile?.intimateBoundaryAck),
        };
      }
      return null;
    });
    useCompanionStore.setState({
      companionState: makeState({
        relationMode: "twin",
        moodLabel: "温暖愉悦",
        moodValence: 0.52,
        moodArousal: 0.41,
      }),
    });

    render(<ModeSwitcher />);

    expect(screen.getByTestId("relation-mode-twin")).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByTestId("mood-aura-badge")).toHaveTextContent("温暖愉悦");
    expect(screen.getByTestId("mood-aura-badge")).toHaveTextContent(
      "V +0.52 · A 0.41",
    );

    fireEvent.click(screen.getByTestId("relation-mode-companion"));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("companion_set_mode", {
        relationMode: "companion",
      });
    });

    // Switching to intimate mode first requires confirming the healthy-boundary notice
    fireEvent.click(screen.getByTestId("relation-mode-intimate"));
    expect(screen.getByTestId("intimate-boundary-notice")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("confirm-intimate-mode-btn"));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "companion_save_relationship_profile",
        {
          profile: expect.objectContaining({ intimateBoundaryAck: true }),
        },
      );
      expect(mockInvoke).toHaveBeenCalledWith("companion_set_mode", {
        relationMode: "intimate",
      });
    });
  });

  it("InnerThoughtFold is collapsed by default and toggles thought visibility", () => {
    render(<InnerThoughtFold innerThought="其实他更在意时间边界" />);

    const toggle = screen.getByRole("button", { name: /TA 在想什么/ });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(
      screen.queryByTestId("inner-thought-content"),
    ).not.toBeInTheDocument();

    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByTestId("inner-thought-content")).toHaveTextContent(
      "其实他更在意时间边界",
    );

    fireEvent.click(toggle);
    expect(
      screen.queryByTestId("inner-thought-content"),
    ).not.toBeInTheDocument();
  });

  it("RoundtablePanel renders all 4 roles across Round 1/2 and sends interjection", async () => {
    mockInvoke.mockResolvedValue(undefined);
    useCompanionStore.setState({
      activeTurnId: "turn_rt",
      turnPhase: "roundtable",
      streamingDeltas: [
        {
          role: "experience-memory",
          round: 1,
          text: "去年类似项目曾因范围蔓延延迟",
        },
        {
          role: "psychological-reflection",
          round: 1,
          text: "担心让别人失望而难说不",
        },
        {
          role: "project-knowledge",
          round: 1,
          text: "当前 Milestone 还剩 3 天",
        },
        {
          role: "blind-spot-scrutiny",
          round: 1,
          text: "把完美主义伪装成了负责任",
        },
      ],
    });

    render(<RoundtablePanel />);

    expect(
      screen.getByTestId("roundtable-role-experience-memory"),
    ).toHaveTextContent("去年类似项目曾因范围蔓延延迟");
    expect(
      screen.getByTestId("roundtable-role-psychological-reflection"),
    ).toHaveTextContent("担心让别人失望而难说不");
    expect(
      screen.getByTestId("roundtable-role-project-knowledge"),
    ).toHaveTextContent("当前 Milestone 还剩 3 天");
    expect(
      screen.getByTestId("roundtable-role-blind-spot-scrutiny"),
    ).toHaveTextContent("把完美主义伪装成了负责任");

    const input = screen.getByLabelText("插话或补充视角");
    fireEvent.change(input, { target: { value: "但我答应过本周给答复" } });
    fireEvent.submit(input.closest("form")!);

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_interject_roundtable", {
        turnId: "turn_rt",
        text: "但我答应过本周给答复",
      });
    });

    // Switch to Round 2 tab
    fireEvent.click(screen.getByRole("tab", { name: "Round 2 · 交叉质询" }));
    expect(
      screen.getByRole("tab", { name: "Round 2 · 交叉质询" }),
    ).toHaveAttribute("aria-selected", "true");
  });

  it("OpenLoopsBar expands open loops and resolves or dismisses items", async () => {
    mockInvoke.mockResolvedValue(undefined);
    useCompanionStore.setState({
      openLoops: [
        makeOpenLoop("loop_1", { topic: "周五前确认发布清单" }),
        makeOpenLoop("loop_2", { topic: "复盘睡眠节奏" }),
      ],
    });

    render(<OpenLoopsBar />);

    const summary = screen.getByRole("button", { name: /未闭环挂念 \(2\)/ });
    fireEvent.click(summary);

    const item1 = screen.getByTestId("open-loop-item-loop_1");
    expect(item1).toHaveTextContent("情绪权重 0.78");
    expect(item1).toHaveTextContent("跟进 2026-12-13");

    fireEvent.click(within(item1).getByRole("button", { name: /标记已解决/ }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("companion_resolve_loop", {
        loopId: "loop_1",
        status: "resolved",
      });
    });
    expect(
      screen.queryByTestId("open-loop-item-loop_1"),
    ).not.toBeInTheDocument();

    const item2 = screen.getByTestId("open-loop-item-loop_2");
    fireEvent.click(within(item2).getByRole("button", { name: /略过/ }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("companion_resolve_loop", {
        loopId: "loop_2",
        status: "expired",
      });
    });
  });

  it("BubbleStream shows typing shimmer, live bubbles, citations, and interrupted badge", () => {
    const onOpenCitation = vi.fn();
    render(
      <BubbleStream
        messages={[
          {
            id: "m1",
            sessionId: "s1",
            role: "assistant",
            bubbles: ["部分展示的气泡"],
            innerThought: "内在判断",
            citations: ["Notes/Plan.md"],
            origin: "proactive",
            createdAt: "2026-12-12T06:00:00Z",
          },
        ]}
        interruptedMessageIds={{ m1: true }}
        dispatchingQueue={{
          turnId: "t2",
          sessionId: "s1",
          shownBubbles: ["正在逐条弹出"],
          remainingBubbles: ["下一条"],
          citations: [],
        }}
        isTypingBubble
        onOpenCitation={onOpenCitation}
      />,
    );

    expect(screen.getByText("主动关怀脉冲")).toBeInTheDocument();
    expect(screen.getByTestId("interrupted-badge-m1")).toBeInTheDocument();
    expect(screen.getByTestId("dispatching-turn-group")).toHaveTextContent(
      "正在逐条弹出",
    );
    expect(screen.getByTestId("typing-bubble-shimmer")).toHaveTextContent(
      "正在输入...",
    );

    fireEvent.click(screen.getByRole("button", { name: "Notes/Plan.md" }));
    expect(onOpenCitation).toHaveBeenCalledWith("Notes/Plan.md");
  });

  it("ChatCabin integrates session switching, active note context, mode toggle, composer, cancel, and App right cabin", async () => {
    const { emit, unlistenSpy } = setupEventBus();
    const s1 = makeSession("s1", { title: "日常对话" });
    const s2 = makeSession("s2", { title: "圆桌推演", mode: "roundtable" });

    useEditorStore.setState({ activeTabPath: "Notes/Architecture.md" });

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "chat_list_sessions") return [s1];
      if (cmd === "companion_get_state") return makeState();
      if (cmd === "companion_list_open_loops") return [makeOpenLoop("lp1")];
      if (cmd === "chat_get_messages") return [];
      if (cmd === "chat_create_session") return s2;
      if (cmd === "chat_send_message") return { turnId: "turn_live" };
      if (cmd === "chat_cancel_turn") return undefined;
      return null;
    });

    const { unmount } = render(<App autoBootstrap />);

    expect(screen.getByTestId("default-right-cabin")).toBeInTheDocument();
    expect(screen.getByTestId("chat-cabin")).toBeInTheDocument();

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_list_sessions");
    });
    await waitFor(() => {
      expect(mockListen).toHaveBeenCalledWith(
        "chat:turn-complete",
        expect.any(Function),
      );
    });

    // Create new session
    fireEvent.click(screen.getByRole("button", { name: "新建对话会话" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_create_session", {
        mode: "companion",
      });
    });

    // Toggle Roundtable mode -> RoundtablePanel renders
    fireEvent.click(screen.getByRole("button", { name: "议会圆桌" }));
    expect(screen.getByTestId("roundtable-panel")).toBeInTheDocument();

    // Send message via Enter with active doc reference
    const composer = screen.getByLabelText("向 Ambra 发送消息");
    fireEvent.change(composer, { target: { value: "帮我权衡这个架构方案" } });
    fireEvent.keyDown(composer, { key: "Enter", shiftKey: false });

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_send_message", {
        sessionId: "s2",
        text: "帮我权衡这个架构方案",
        mode: "roundtable",
        contextDocPath: "Notes/Architecture.md",
      });
    });

    // Cancel active turn from Stop button
    fireEvent.click(screen.getByRole("button", { name: "停止当前回复" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_cancel_turn", {
        turnId: "turn_live",
      });
    });

    // Trigger error alert and dismiss it
    act(() => {
      emit<ChatTurnErrorEvent>("chat:turn-error", {
        turnId: "turn_live",
        sessionId: "s2",
        error: { code: "Validation", message: "模型未配置" },
      });
    });
    expect(screen.getByRole("alert")).toHaveTextContent("模型未配置");
    fireEvent.click(screen.getByRole("button", { name: "关闭对话错误" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    // Also render standalone ChatCabin with autoInit=false for explicit branch coverage
    const standalone = render(<ChatCabin autoInit={false} />);
    expect(standalone.getAllByTestId("chat-cabin")).toHaveLength(2);
    standalone.unmount();

    unmount();
    expect(unlistenSpy).toHaveBeenCalled();
  });

  it("covers session switching, innerThought toggle, doc context toggle, live citations, and cancel mid-dispatch", async () => {
    const s1 = makeSession("s1", { title: "会话一" });
    const s2 = makeSession("s2", { title: "会话二" });

    useEditorStore.setState({ activeTabPath: "Notes/Daily.md" });
    useCompanionStore.setState({
      sessions: [s1, s2],
      activeSessionId: "s1",
      messagesBySession: { s1: [], s2: [] },
      activeTurnId: "t_think",
      turnPhase: "reply",
      streamingDeltas: [{ text: "正在流式回复片段" }],
    });

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "chat_get_messages") return [];
      if (cmd === "chat_send_message") return { turnId: "t_next" };
      if (cmd === "chat_cancel_turn") return undefined;
      return null;
    });

    render(<ChatCabin autoInit={false} />);

    // Streaming reply preview renders in BubbleStream
    expect(screen.getByTestId("streaming-thinking-indicator")).toHaveTextContent(
      "正在流式回复片段",
    );

    // Switch session via select dropdown
    fireEvent.change(screen.getByLabelText("切换对话会话"), {
      target: { value: "s2" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_get_messages", {
        sessionId: "s2",
      });
    });

    // Toggle innerThought default & active doc inclusion, then send via button
    fireEvent.click(screen.getByRole("button", { name: "默认展开内心独白" }));
    expect(useCompanionStore.getState().showInnerThought).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: /引用：Daily/ }));
    const textarea = screen.getByLabelText("向 Ambra 发送消息");
    fireEvent.change(textarea, { target: { value: "不带笔记直接发送" } });
    fireEvent.click(screen.getByRole("button", { name: "发送消息" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_send_message", {
        sessionId: "s2",
        text: "不带笔记直接发送",
        mode: "auto",
      });
    });

    // Dispatching queue with innerThought and citations + cancelActiveTurn mid-dispatch
    act(() => {
      useCompanionStore.getState().setBubbleDelayResolver(() => 50);
      useCompanionStore.getState().setShowInnerThought(false);
      useCompanionStore.setState({
        activeTurnId: "t_disp",
        dispatchingQueue: {
          turnId: "t_disp",
          sessionId: "s2",
          shownBubbles: ["已展示气泡"],
          remainingBubbles: ["未展示气泡"],
          innerThought: "实时独白",
          citations: ["Notes/Ref.md"],
        },
        isTypingBubble: true,
      });
    });

    expect(screen.getByTestId("dispatching-turn-group")).toHaveTextContent(
      "Notes/Ref.md",
    );

    await act(async () => {
      await useCompanionStore.getState().cancelActiveTurn();
    });
    expect(useCompanionStore.getState().dispatchingQueue).toBeNull();
    expect(useCompanionStore.getState().messagesBySession.s2).toHaveLength(2);
  });

  it("debounces and merges rapid short inputs when inputDebounceMs > 0", async () => {
    useSettingsStore.setState({
      config: {
        companion: {
          relationMode: "companion",
          inputDebounceMs: 60,
          quietHoursStart: "23:30",
          quietHoursEnd: "08:00",
          proactiveCooldownMinutes: 240,
          proactiveDailyLimit: 2,
          proactiveNotificationsEnabled: true,
          nightRuminationHour: 23,
        },
      } as never,
    });
    useCompanionStore.setState({
      sessions: [makeSession("s_deb")],
      activeSessionId: "s_deb",
      messagesBySession: { s_deb: [] },
      companionState: makeState(),
    });
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "chat_send_message") return { turnId: "t_deb_1" };
      return null;
    });

    render(<ChatCabin autoInit={false} />);
    const textarea = screen.getByLabelText("向 Ambra 发送消息");

    fireEvent.change(textarea, { target: { value: "刚开完会" } });
    fireEvent.click(screen.getByRole("button", { name: "发送消息" }));
    expect(screen.getByTestId("input-debounce-bar")).toBeInTheDocument();

    fireEvent.change(textarea, { target: { value: "今天有点累" } });
    fireEvent.click(screen.getByRole("button", { name: "发送消息" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_send_message", {
        sessionId: "s_deb",
        text: "刚开完会\n今天有点累",
        mode: "auto",
      });
    });
    const sendCalls = mockInvoke.mock.calls.filter(
      ([c]) => c === "chat_send_message",
    );
    expect(sendCalls).toHaveLength(1);
    useSettingsStore.getState().reset();
  });

  it("ignores IME composition Enter key, fills starter prompts, and triggers cross-tab citation navigation", async () => {
    useCompanionStore.setState({
      sessions: [makeSession("s_ime")],
      activeSessionId: "s_ime",
      messagesBySession: { s_ime: [] },
      companionState: makeState(),
    });
    mockInvoke.mockResolvedValue({ turnId: "t_ime" });

    const onNavigateToEditor = vi.fn();
    render(
      <ChatCabin autoInit={false} onNavigateToEditor={onNavigateToEditor} />,
    );

    // Click conversation starter capsule -> fills draft and selects mode
    fireEvent.click(
      screen.getByRole("button", { name: "开启四角色议会圆桌" }),
    );
    const textarea = screen.getByLabelText("向 Ambra 发送消息");
    expect((textarea as HTMLTextAreaElement).value).toContain("四角色内在议会");

    // Pressing Enter during IME composition (keyCode 229) must NOT send
    fireEvent.keyDown(textarea, { key: "Enter", keyCode: 229 });
    expect(mockInvoke).not.toHaveBeenCalledWith(
      "chat_send_message",
      expect.anything(),
    );

    // Clicking a citation navigates center stage back to editor
    act(() => {
      useCompanionStore.setState({
        messagesBySession: {
          s_ime: [
            {
              id: "m_cit",
              sessionId: "s_ime",
              role: "assistant",
              bubbles: ["参见这篇设计"],
              innerThought: null,
              citations: ["Notes/Spec.md"],
              origin: "dialogue",
              createdAt: "2026-12-12T06:00:00Z",
            },
          ],
        },
      });
    });
    fireEvent.click(screen.getByRole("button", { name: /Notes\/Spec\.md/ }));
    expect(onNavigateToEditor).toHaveBeenCalledWith("Notes/Spec.md");
  });

  it("streams Pi Agent live tool trace pills and sends mid-turn steering via chat_steer_turn", async () => {
    const piListeners: Array<(ev: { payload: unknown }) => void> = [];
    mockListen.mockImplementation(
      async (eventName: string, cb: (ev: { payload: unknown }) => void) => {
        if (eventName === "pi:agent-event") {
          piListeners.push(cb);
        }
        return () => {};
      },
    );
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "chat_list_sessions") return [makeSession("s_pi")];
      if (cmd === "companion_get_state") return makeState();
      if (cmd === "companion_list_open_loops") return [];
      if (cmd === "chat_get_messages") return [];
      if (cmd === "chat_steer_turn") return undefined;
      return undefined;
    });

    render(<ChatCabin />);
    await waitFor(() => expect(piListeners.length).toBeGreaterThan(0));

    act(() => {
      useCompanionStore.setState({
        activeTurnId: "turn_pi_live",
        turnPhase: "thinking",
      });
      piListeners[0]({
        payload: {
          type: "tool_execution_start",
          turnId: "turn_pi_live",
          toolCallId: "tc_1",
          toolName: "vault_search",
          toolLabel: "检索本地笔记",
          args: { query: "Ambra" },
        },
      });
    });

    expect(screen.getByTestId("active-pi-tool-traces")).toHaveTextContent(
      "Pi · 检索本地笔记",
    );

    act(() => {
      piListeners[0]({
        payload: {
          type: "tool_execution_end",
          turnId: "turn_pi_live",
          toolCallId: "tc_1",
          toolName: "vault_search",
          toolLabel: "检索本地笔记",
          preview: "Found Welcome.md",
          details: {},
          isError: false,
        },
      });
    });

    const textarea = screen.getByLabelText("向 Ambra 发送消息");
    fireEvent.change(textarea, {
      target: { value: "只看最近一周的日记即可" },
    });
    fireEvent.click(screen.getByLabelText("Pi 实时纠偏插话"));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("chat_steer_turn", {
        turnId: "turn_pi_live",
        text: "只看最近一周的日记即可",
      });
    });
  });
});
