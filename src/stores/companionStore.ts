import type { UnlistenFn } from "@tauri-apps/api/event";
import { create } from "zustand";
import {
  chatCancelTurn,
  chatCreateSession,
  chatFollowupTurn,
  chatGetMessages,
  chatInterjectRoundtable,
  chatListSessions,
  chatSendMessage,
  chatSteerTurn,
  companionGetState,
  companionListOpenLoops,
  companionResolveLoop,
  companionSetMode,
  formatAmbraError,
  listenAmbraEvent,
} from "../lib/ipc";
import type {
  AssistantTurnPayload,
  ChatMessageDto,
  ChatSendMode,
  ChatSessionDto,
  ChatSessionMode,
  CompanionRelationMode,
  CompanionStateDto,
  InnerMindRoleId,
  OpenLoopDto,
} from "../lib/types";
import { usePetStore } from "./petStore";

export type TurnPhase = "thinking" | "roundtable" | "reply";

export interface StreamingDeltaItem {
  role?: InnerMindRoleId;
  round?: 1 | 2;
  text: string;
}

export interface PiToolTraceItem {
  toolCallId: string;
  toolName: string;
  toolLabel: string;
  status: "running" | "done" | "error";
  preview?: string;
}

export interface DispatchingQueueState {
  turnId: string;
  sessionId: string;
  remainingBubbles: string[];
  shownBubbles: string[];
  innerThought?: string;
  citations: string[];
}

export function computeBubbleDelayMs(
  bubble: string,
  mode?: CompanionRelationMode,
  valence?: number,
): number {
  const base = Math.min(1800, Math.max(600, 500 + bubble.length * 35));
  const modeMult =
    mode === "twin" ? 0.85 : mode === "intimate" ? 1.15 : 1.0;
  const moodMult = typeof valence === "number" && valence <= -0.2 ? 1.12 : 1.0;
  return Math.min(2200, Math.max(600, Math.round(base * modeMult * moodMult)));
}

export interface CompanionStoreState {
  sessions: ChatSessionDto[];
  activeSessionId: string | null;
  messagesBySession: Record<string, ChatMessageDto[]>;
  interruptedMessageIds: Record<string, boolean>;
  companionState: CompanionStateDto | null;
  openLoops: OpenLoopDto[];
  activeTurnId: string | null;
  turnPhase: TurnPhase | null;
  streamingDeltas: StreamingDeltaItem[];
  activeToolTraces: PiToolTraceItem[];
  toolTracesByMessageId: Record<string, PiToolTraceItem[]>;
  turnError: string | null;
  dispatchingQueue: DispatchingQueueState | null;
  interruptedUnreadBubbles: string[];
  isTypingBubble: boolean;
  showInnerThought: boolean;
  loading: boolean;
  sending: boolean;
  getBubbleDelayMs: (bubble: string) => number;

  setBubbleDelayResolver: (resolver: (bubble: string) => number) => void;
  toggleShowInnerThought: () => void;
  setShowInnerThought: (show: boolean) => void;
  clearError: () => void;
  reset: () => void;

  loadInitial: () => Promise<boolean>;
  createSession: (
    title?: string,
    mode?: "companion" | "roundtable",
  ) => Promise<ChatSessionDto | null>;
  selectSession: (id: string) => Promise<ChatMessageDto[]>;
  setRelationMode: (
    mode: CompanionRelationMode,
  ) => Promise<CompanionStateDto | null>;
  resolveOpenLoop: (
    loopId: string,
    status: "resolved" | "expired",
  ) => Promise<boolean>;
  sendMessage: (
    text: string,
    mode: ChatSendMode,
    contextDocPath?: string,
  ) => Promise<string | null>;
  interjectRoundtable: (text: string) => Promise<boolean>;
  steerActiveTurn: (text: string) => Promise<boolean>;
  followupActiveTurn: (text: string) => Promise<boolean>;
  cancelActiveTurn: () => Promise<void>;
  subscribeCompanionEvents: () => Promise<UnlistenFn>;
}

let activeBubbleTimer: ReturnType<typeof setTimeout> | null = null;
let activeSubRefCount = 0;
let sharedSubUnlisteners: UnlistenFn[] = [];
let sharedSubInitPromise: Promise<void> | null = null;

function clearActiveBubbleTimer(): void {
  if (activeBubbleTimer !== null) {
    clearTimeout(activeBubbleTimer);
    activeBubbleTimer = null;
  }
}

function isCompanionStateDto(value: unknown): value is CompanionStateDto {
  return (
    typeof value === "object" &&
    value !== null &&
    "relationMode" in value &&
    "moodValence" in value &&
    "moodArousal" in value
  );
}

function createMessageId(prefix: string): string {
  return `${prefix}_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
}

const INITIAL_STATE = {
  sessions: [] as ChatSessionDto[],
  activeSessionId: null as string | null,
  messagesBySession: {} as Record<string, ChatMessageDto[]>,
  interruptedMessageIds: {} as Record<string, boolean>,
  companionState: null as CompanionStateDto | null,
  openLoops: [] as OpenLoopDto[],
  activeTurnId: null as string | null,
  turnPhase: null as TurnPhase | null,
  streamingDeltas: [] as StreamingDeltaItem[],
  activeToolTraces: [] as PiToolTraceItem[],
  toolTracesByMessageId: {} as Record<string, PiToolTraceItem[]>,
  turnError: null as string | null,
  dispatchingQueue: null as DispatchingQueueState | null,
  interruptedUnreadBubbles: [] as string[],
  isTypingBubble: false,
  showInnerThought: false,
  loading: false,
  sending: false,
  getBubbleDelayMs: computeBubbleDelayMs,
};

function scheduleNextBubbleTick(
  get: () => CompanionStoreState,
  set: (
    partial:
      | Partial<CompanionStoreState>
      | ((state: CompanionStoreState) => Partial<CompanionStoreState>),
  ) => void,
): void {
  clearActiveBubbleTimer();
  const state = get();
  const queue = state.dispatchingQueue;
  if (!queue || queue.remainingBubbles.length === 0) {
    return;
  }

  const nextBubble = queue.remainingBubbles[0];
  const delayMs =
    state.getBubbleDelayMs === computeBubbleDelayMs
      ? computeBubbleDelayMs(
          nextBubble,
          state.companionState?.relationMode,
          state.companionState?.moodValence,
        )
      : state.getBubbleDelayMs(nextBubble);

  activeBubbleTimer = setTimeout(() => {
    activeBubbleTimer = null;
    const latest = get();
    const current = latest.dispatchingQueue;
    if (!current || current.remainingBubbles.length === 0) {
      return;
    }

    const [revealed, ...rest] = current.remainingBubbles;
    const updatedShown = [...current.shownBubbles, revealed];

    if (rest.length === 0) {
      const committedMsg: ChatMessageDto = {
        id: `msg_${current.turnId}`,
        sessionId: current.sessionId,
        role: "assistant",
        bubbles: updatedShown,
        innerThought: current.innerThought ?? null,
        citations: current.citations,
        origin: "dialogue",
        createdAt: new Date().toISOString(),
      };
      const prevMessages = latest.messagesBySession[current.sessionId] ?? [];
      set({
        messagesBySession: {
          ...latest.messagesBySession,
          [current.sessionId]: [...prevMessages, committedMsg],
        },
        dispatchingQueue: null,
        isTypingBubble: false,
      });
      return;
    }

    set({
      dispatchingQueue: {
        ...current,
        remainingBubbles: rest,
        shownBubbles: updatedShown,
      },
      isTypingBubble: true,
    });
    scheduleNextBubbleTick(get, set);
  }, delayMs);
}

function handleTurnCompletePayload(
  payload: AssistantTurnPayload,
  get: () => CompanionStoreState,
  set: (
    partial:
      | Partial<CompanionStoreState>
      | ((state: CompanionStoreState) => Partial<CompanionStoreState>),
  ) => void,
): void {
  clearActiveBubbleTimer();

  set((curr) => {
    const nextState: CompanionStateDto = curr.companionState
      ? {
          ...curr.companionState,
          moodLabel: payload.moodLabel,
          moodValence: payload.moodValence,
          moodArousal: payload.moodArousal,
          updatedAt: new Date().toISOString(),
        }
      : {
          relationMode: "twin",
          moodValence: payload.moodValence,
          moodArousal: payload.moodArousal,
          moodLabel: payload.moodLabel,
          moodReason: "",
          lastUserInteractionAt: new Date().toISOString(),
          lastProactiveAt: null,
          todayProactiveCount: 0,
          updatedAt: new Date().toISOString(),
        };

    const existingLoopIds = new Set(curr.openLoops.map((l) => l.id));
    const incomingLoops = Array.isArray(payload.newOpenLoops)
      ? payload.newOpenLoops.filter((l) => !existingLoopIds.has(l.id))
      : [];

    const bubbles = Array.isArray(payload.bubbles)
      ? payload.bubbles.filter((b) => b.length > 0)
      : [];

    const finishedTraces =
      curr.activeTurnId === payload.turnId ? curr.activeToolTraces : [];
    const nextTracesMap =
      finishedTraces.length > 0
        ? {
            ...curr.toolTracesByMessageId,
            [`msg_${payload.turnId}`]: finishedTraces,
          }
        : curr.toolTracesByMessageId;

    return {
      companionState: nextState,
      openLoops:
        incomingLoops.length > 0
          ? [...incomingLoops, ...curr.openLoops]
          : curr.openLoops,
      activeTurnId:
        curr.activeTurnId === payload.turnId ? null : curr.activeTurnId,
      turnPhase: curr.activeTurnId === payload.turnId ? null : curr.turnPhase,
      streamingDeltas:
        curr.activeTurnId === payload.turnId ? [] : curr.streamingDeltas,
      activeToolTraces:
        curr.activeTurnId === payload.turnId ? [] : curr.activeToolTraces,
      toolTracesByMessageId: nextTracesMap,
      turnError: null,
      dispatchingQueue:
        bubbles.length > 0
          ? {
              turnId: payload.turnId,
              sessionId: payload.sessionId,
              remainingBubbles: bubbles,
              shownBubbles: [],
              innerThought: payload.innerThought ?? undefined,
              citations: Array.isArray(payload.citations)
                ? payload.citations
                : [],
            }
          : null,
      isTypingBubble: bubbles.length > 0,
    };
  });

  if (get().dispatchingQueue) {
    scheduleNextBubbleTick(get, set);
  }
}

export const useCompanionStore = create<CompanionStoreState>((set, get) => ({
  ...INITIAL_STATE,

  setBubbleDelayResolver: (resolver) => set({ getBubbleDelayMs: resolver }),
  toggleShowInnerThought: () =>
    set((s) => ({ showInnerThought: !s.showInnerThought })),
  setShowInnerThought: (showInnerThought) => set({ showInnerThought }),
  clearError: () => set({ turnError: null }),

  reset: () => {
    clearActiveBubbleTimer();
    for (const unlisten of sharedSubUnlisteners) {
      unlisten();
    }
    sharedSubUnlisteners = [];
    sharedSubInitPromise = null;
    activeSubRefCount = 0;
    set({ ...INITIAL_STATE });
  },

  loadInitial: async () => {
    set({ loading: true });
    try {
      const [sessionsRes, stateRes, loopsRes] = await Promise.all([
        chatListSessions(),
        companionGetState(),
        companionListOpenLoops("open"),
      ]);

      const sessions = Array.isArray(sessionsRes) ? sessionsRes : [];
      const companionState = isCompanionStateDto(stateRes) ? stateRes : null;
      const openLoops = Array.isArray(loopsRes) ? loopsRes : [];
      if (companionState?.petAffinity !== undefined) {
        usePetStore
          .getState()
          .syncAffinityFromBackend(companionState.petAffinity);
      }

      const currentActive = get().activeSessionId;
      const nextActiveId =
        currentActive && sessions.some((s) => s.id === currentActive)
          ? currentActive
          : (sessions[0]?.id ?? null);

      set({
        sessions,
        companionState,
        openLoops,
        activeSessionId: nextActiveId,
        loading: false,
      });

      if (nextActiveId) {
        await get().selectSession(nextActiveId);
      }

      return Boolean(
        companionState !== null || sessions.length > 0 || openLoops.length > 0,
      );
    } catch (err) {
      set({ turnError: formatAmbraError(err).message, loading: false });
      return false;
    }
  },

  createSession: async (title, mode) => {
    set({ turnError: null });
    try {
      const created = await chatCreateSession(title, mode);
      if (!created || typeof created.id !== "string") {
        return null;
      }
      set((state) => ({
        sessions: [
          created,
          ...state.sessions.filter((s) => s.id !== created.id),
        ],
        activeSessionId: created.id,
        messagesBySession: {
          ...state.messagesBySession,
          [created.id]: state.messagesBySession[created.id] ?? [],
        },
      }));
      return created;
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
      return null;
    }
  },

  selectSession: async (id) => {
    set({ activeSessionId: id, turnError: null });
    try {
      const res = await chatGetMessages(id);
      const messages = Array.isArray(res) ? res : [];
      set((state) => ({
        messagesBySession: {
          ...state.messagesBySession,
          [id]: messages,
        },
      }));
      return messages;
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
      return [];
    }
  },

  setRelationMode: async (mode) => {
    set({ turnError: null });
    try {
      const updated = await companionSetMode(mode);
      if (isCompanionStateDto(updated)) {
        set({ companionState: updated });
        return updated;
      }
      return null;
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
      return null;
    }
  },

  resolveOpenLoop: async (loopId, status) => {
    set({ turnError: null });
    try {
      await companionResolveLoop(loopId, status);
      set((state) => ({
        openLoops: state.openLoops.filter((loop) => loop.id !== loopId),
      }));
      return true;
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
      return false;
    }
  },

  sendMessage: async (text, mode, contextDocPath) => {
    const trimmed = text.trim();
    if (!trimmed) return null;

    // 1. Mid-dispatch interruption rule: immediately cancel timers, commit shown bubbles,
    //    and capture remaining unread bubbles for the next turn.
    const currentQueue = get().dispatchingQueue;
    let capturedUnread: string[] = [...get().interruptedUnreadBubbles];

    if (currentQueue) {
      clearActiveBubbleTimer();
      capturedUnread = [...capturedUnread, ...currentQueue.remainingBubbles];

      const nextMessagesMap = { ...get().messagesBySession };
      const nextInterruptedMap = { ...get().interruptedMessageIds };

      if (currentQueue.shownBubbles.length > 0) {
        const partialMsgId = `msg_interrupted_${currentQueue.turnId}`;
        const partialMsg: ChatMessageDto = {
          id: partialMsgId,
          sessionId: currentQueue.sessionId,
          role: "assistant",
          bubbles: [...currentQueue.shownBubbles],
          innerThought: currentQueue.innerThought ?? null,
          citations: currentQueue.citations,
          origin: "dialogue",
          createdAt: new Date().toISOString(),
        };
        const existing = nextMessagesMap[currentQueue.sessionId] ?? [];
        nextMessagesMap[currentQueue.sessionId] = [...existing, partialMsg];
        nextInterruptedMap[partialMsgId] = true;
      }

      set({
        dispatchingQueue: null,
        isTypingBubble: false,
        interruptedUnreadBubbles: capturedUnread,
        messagesBySession: nextMessagesMap,
        interruptedMessageIds: nextInterruptedMap,
      });
    }

    // 2. If a turn is currently streaming in Rust, cancel it cleanly before sending.
    const inflightTurnId = get().activeTurnId;
    if (inflightTurnId) {
      try {
        await chatCancelTurn(inflightTurnId);
      } catch {
        // Proceed cleanly even if backend turn already finished
      }
      set({
        activeTurnId: null,
        turnPhase: null,
        streamingDeltas: [],
      });
    }

    // 3. Ensure active session exists
    let sessionId = get().activeSessionId;
    if (!sessionId) {
      const sessionMode: ChatSessionMode =
        mode === "roundtable" ? "roundtable" : "companion";
      const created = await get().createSession(
        undefined,
        sessionMode === "roundtable" ? "roundtable" : "companion",
      );
      if (!created) {
        return null;
      }
      sessionId = created.id;
    }

    const userMsg: ChatMessageDto = {
      id: createMessageId("user"),
      sessionId,
      role: "user",
      bubbles: [trimmed],
      innerThought: null,
      citations: contextDocPath ? [contextDocPath] : [],
      origin: mode === "roundtable" ? "roundtable" : "dialogue",
      createdAt: new Date().toISOString(),
    };

    set((state) => ({
      messagesBySession: {
        ...state.messagesBySession,
        [sessionId]: [...(state.messagesBySession[sessionId] ?? []), userMsg],
      },
      sending: true,
      turnError: null,
    }));

    try {
      const unreadToSend =
        capturedUnread.length > 0 ? capturedUnread : undefined;
      const receipt = await chatSendMessage({
        sessionId,
        text: trimmed,
        mode,
        ...(contextDocPath ? { contextDocPath } : {}),
        ...(unreadToSend ? { interruptedUnreadBubbles: unreadToSend } : {}),
      });

      set({
        activeTurnId: receipt.turnId,
        turnPhase: mode === "roundtable" ? "roundtable" : "thinking",
        streamingDeltas: [],
        activeToolTraces: [],
        interruptedUnreadBubbles: [],
        sending: false,
      });
      return receipt.turnId;
    } catch (err) {
      set({
        turnError: formatAmbraError(err).message,
        sending: false,
      });
      return null;
    }
  },

  interjectRoundtable: async (text) => {
    const turnId = get().activeTurnId;
    const trimmed = text.trim();
    if (!turnId || !trimmed) return false;
    set({ turnError: null });
    try {
      await chatInterjectRoundtable(turnId, trimmed);
      set((state) => ({
        streamingDeltas: [
          ...state.streamingDeltas,
          { text: `【你的插话】${trimmed}` },
        ],
      }));
      return true;
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
      return false;
    }
  },

  steerActiveTurn: async (text) => {
    const turnId = get().activeTurnId;
    const trimmed = text.trim();
    if (!turnId || !trimmed) return false;
    set({ turnError: null });
    try {
      await chatSteerTurn(turnId, trimmed);
      return true;
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
      return false;
    }
  },

  followupActiveTurn: async (text) => {
    const turnId = get().activeTurnId;
    const trimmed = text.trim();
    if (!turnId || !trimmed) return false;
    set({ turnError: null });
    try {
      await chatFollowupTurn(turnId, trimmed);
      return true;
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
      return false;
    }
  },

  cancelActiveTurn: async () => {
    clearActiveBubbleTimer();
    const { activeTurnId, dispatchingQueue } = get();

    if (dispatchingQueue) {
      const partialMsgId = `msg_interrupted_${dispatchingQueue.turnId}`;
      const hasShown = dispatchingQueue.shownBubbles.length > 0;
      set((state) => {
        const nextMessages = { ...state.messagesBySession };
        const nextInterrupted = { ...state.interruptedMessageIds };
        if (hasShown) {
          const existing = nextMessages[dispatchingQueue.sessionId] ?? [];
          nextMessages[dispatchingQueue.sessionId] = [
            ...existing,
            {
              id: partialMsgId,
              sessionId: dispatchingQueue.sessionId,
              role: "assistant",
              bubbles: [...dispatchingQueue.shownBubbles],
              innerThought: dispatchingQueue.innerThought ?? null,
              citations: dispatchingQueue.citations,
              origin: "dialogue",
              createdAt: new Date().toISOString(),
            },
          ];
          nextInterrupted[partialMsgId] = true;
        }
        return {
          dispatchingQueue: null,
          isTypingBubble: false,
          messagesBySession: nextMessages,
          interruptedMessageIds: nextInterrupted,
        };
      });
    }

    if (!activeTurnId) return;
    try {
      await chatCancelTurn(activeTurnId);
    } catch (err) {
      set({ turnError: formatAmbraError(err).message });
    } finally {
      set({
        activeTurnId: null,
        turnPhase: null,
        streamingDeltas: [],
        activeToolTraces: [],
        sending: false,
      });
    }
  },

  subscribeCompanionEvents: async () => {
    activeSubRefCount += 1;
    let released = false;
    const release = () => {
      if (released) return;
      released = true;
      activeSubRefCount = Math.max(0, activeSubRefCount - 1);
      if (activeSubRefCount === 0) {
        for (const unlisten of sharedSubUnlisteners) {
          unlisten();
        }
        sharedSubUnlisteners = [];
        sharedSubInitPromise = null;
      }
    };

    if (sharedSubInitPromise) {
      await sharedSubInitPromise;
      return release;
    }

    const unlisteners: UnlistenFn[] = [];
    const register = async (promise: Promise<UnlistenFn>) => {
      try {
        const fn = await promise;
        if (typeof fn === "function") {
          unlisteners.push(fn);
        }
      } catch {
        // Ignore unavailable event bus in non-Tauri environments
      }
    };

    await Promise.all([
      register(
        listenAmbraEvent("chat:turn-delta", (payload) => {
          set((state) => {
            const items = [...state.streamingDeltas];
            const last = items[items.length - 1];
            if (
              last &&
              last.role === payload.role &&
              last.round === payload.round
            ) {
              items[items.length - 1] = {
                ...last,
                text: `${last.text}${payload.delta}`,
              };
            } else {
              items.push({
                role: payload.role,
                round: payload.round,
                text: payload.delta,
              });
            }
            return {
              activeTurnId: state.activeTurnId ?? payload.turnId,
              turnPhase: payload.phase,
              streamingDeltas: items,
            };
          });
        }),
      ),
      register(
        listenAmbraEvent("chat:turn-complete", (payload) => {
          handleTurnCompletePayload(payload, get, set);
        }),
      ),
      register(
        listenAmbraEvent("chat:turn-error", (payload) => {
          clearActiveBubbleTimer();
          set({
            activeTurnId: null,
            turnPhase: null,
            streamingDeltas: [],
            dispatchingQueue: null,
            isTypingBubble: false,
            sending: false,
            turnError: payload.error?.message ?? "对话生成失败",
          });
        }),
      ),
      register(
        listenAmbraEvent("chat:turn-cancelled", () => {
          clearActiveBubbleTimer();
          set({
            activeTurnId: null,
            turnPhase: null,
            streamingDeltas: [],
            isTypingBubble: false,
            sending: false,
          });
        }),
      ),
      register(
        listenAmbraEvent("companion:state-updated", (payload) => {
          if (isCompanionStateDto(payload)) {
            set({ companionState: payload });
            if (payload.petAffinity !== undefined) {
              usePetStore
                .getState()
                .syncAffinityFromBackend(payload.petAffinity);
            }
          }
        }),
      ),
      register(
        listenAmbraEvent("companion:proactive-message", (payload) => {
          if (!payload?.message || !payload.sessionId) return;
          set((state) => {
            const existing = state.messagesBySession[payload.sessionId] ?? [];
            if (existing.some((m) => m.id === payload.message.id)) {
              return {};
            }
            return {
              messagesBySession: {
                ...state.messagesBySession,
                [payload.sessionId]: [...existing, payload.message],
              },
            };
          });
        }),
      ),
      register(
        listenAmbraEvent("pi:agent-event", (payload) => {
          if (!payload || typeof payload !== "object") return;
          if (payload.type === "tool_execution_start") {
            set((state) => {
              const exists = state.activeToolTraces.some(
                (t) => t.toolCallId === payload.toolCallId,
              );
              if (exists) return {};
              return {
                activeTurnId: state.activeTurnId ?? payload.turnId,
                activeToolTraces: [
                  ...state.activeToolTraces,
                  {
                    toolCallId: payload.toolCallId,
                    toolName: payload.toolName,
                    toolLabel: payload.toolLabel || payload.toolName,
                    status: "running",
                  },
                ],
              };
            });
          } else if (payload.type === "tool_execution_end") {
            set((state) => ({
              activeToolTraces: state.activeToolTraces.map((t) =>
                t.toolCallId === payload.toolCallId
                  ? {
                      ...t,
                      toolLabel: payload.toolLabel || t.toolLabel,
                      status: payload.isError ? "error" : "done",
                      preview: payload.preview,
                    }
                  : t,
              ),
            }));
          }
        }),
      ),
    ]);

    sharedSubUnlisteners = unlisteners;
    sharedSubInitPromise = Promise.resolve();
    if (activeSubRefCount === 0) {
      for (const unlisten of sharedSubUnlisteners) {
        unlisten();
      }
      sharedSubUnlisteners = [];
      sharedSubInitPromise = null;
    }

    return release;
  },
}));
