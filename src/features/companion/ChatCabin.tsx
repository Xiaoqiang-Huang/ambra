import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  Compass,
  FileText,
  Plus,
  Send,
  Sparkles,
  Square,
  Users,
  X,
} from "lucide-react";
import type { ChatSendMode } from "../../lib/types";
import { useCompanionStore } from "../../stores/companionStore";
import { pathStem, useEditorStore } from "../../stores/editorStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useVaultStore } from "../../stores/vaultStore";
import { BubbleStream } from "./BubbleStream";
import { ModeSwitcher } from "./ModeSwitcher";
import { OpenLoopsBar } from "./OpenLoopsBar";
import { RoundtablePanel } from "./RoundtablePanel";

export interface ChatCabinProps {
  autoInit?: boolean;
  onNavigateToEditor?: (docPath: string) => void;
}

export const ChatCabin: React.FC<ChatCabinProps> = ({
  autoInit = true,
  onNavigateToEditor,
}) => {
  const sessions = useCompanionStore((s) => s.sessions);
  const activeSessionId = useCompanionStore((s) => s.activeSessionId);
  const messagesBySession = useCompanionStore((s) => s.messagesBySession);
  const interruptedMessageIds = useCompanionStore(
    (s) => s.interruptedMessageIds,
  );
  const activeTurnId = useCompanionStore((s) => s.activeTurnId);
  const turnPhase = useCompanionStore((s) => s.turnPhase);
  const streamingDeltas = useCompanionStore((s) => s.streamingDeltas);
  const activeToolTraces = useCompanionStore((s) => s.activeToolTraces);
  const toolTracesByMessageId = useCompanionStore(
    (s) => s.toolTracesByMessageId,
  );
  const turnError = useCompanionStore((s) => s.turnError);
  const dispatchingQueue = useCompanionStore((s) => s.dispatchingQueue);
  const isTypingBubble = useCompanionStore((s) => s.isTypingBubble);
  const showInnerThought = useCompanionStore((s) => s.showInnerThought);
  const sending = useCompanionStore((s) => s.sending);

  const loadInitial = useCompanionStore((s) => s.loadInitial);
  const subscribeCompanionEvents = useCompanionStore(
    (s) => s.subscribeCompanionEvents,
  );
  const createSession = useCompanionStore((s) => s.createSession);
  const selectSession = useCompanionStore((s) => s.selectSession);
  const sendMessage = useCompanionStore((s) => s.sendMessage);
  const steerActiveTurn = useCompanionStore((s) => s.steerActiveTurn);
  const cancelActiveTurn = useCompanionStore((s) => s.cancelActiveTurn);
  const toggleShowInnerThought = useCompanionStore(
    (s) => s.toggleShowInnerThought,
  );
  const clearError = useCompanionStore((s) => s.clearError);

  const activeDocPath = useEditorStore((s) => s.activeTabPath);
  const vaultId = useVaultStore((s) => s.vaultInfo?.vaultId ?? null);
  const inputDebounceMs = useSettingsStore(
    (s) => s.config?.companion.inputDebounceMs ?? 0,
  );

  const [sendMode, setSendMode] = useState<ChatSendMode>("auto");
  const [includeActiveDoc, setIncludeActiveDoc] = useState(true);
  const [draft, setDraft] = useState("");
  const [bufferedInputs, setBufferedInputs] = useState<string[]>([]);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const bufferRef = useRef<string[]>([]);
  const debounceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingSendMetaRef = useRef<{
    mode: ChatSendMode;
    contextDoc?: string;
  }>({ mode: "auto" });

  const flushBufferedInputs = useCallback(async () => {
    if (debounceTimerRef.current !== null) {
      clearTimeout(debounceTimerRef.current);
      debounceTimerRef.current = null;
    }
    const items = bufferRef.current;
    if (items.length === 0) return;
    bufferRef.current = [];
    setBufferedInputs([]);
    const merged = items.join("\n");
    const { mode, contextDoc } = pendingSendMetaRef.current;
    await sendMessage(merged, mode, contextDoc);
  }, [sendMessage]);

  useEffect(() => {
    return () => {
      if (debounceTimerRef.current !== null) {
        clearTimeout(debounceTimerRef.current);
        debounceTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!autoInit) return;
    let active = true;
    let unlisten: (() => void) | undefined;

    void loadInitial().then((ready) => {
      if (!active || !ready) return;
      void subscribeCompanionEvents().then((stop) => {
        if (active) {
          unlisten = stop;
        } else {
          stop();
        }
      });
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [autoInit, vaultId, loadInitial, subscribeCompanionEvents]);

  const activeMessages = activeSessionId
    ? (messagesBySession[activeSessionId] ?? [])
    : [];
  const activeDispatchQueue =
    dispatchingQueue &&
    (!activeSessionId || dispatchingQueue.sessionId === activeSessionId)
      ? dispatchingQueue
      : null;

  const showRoundtable =
    turnPhase === "roundtable" ||
    streamingDeltas.some((d) => Boolean(d.role)) ||
    sendMode === "roundtable";

  const isBusy = Boolean(activeTurnId || dispatchingQueue || sending);

  const handleSend = async () => {
    const trimmed = draft.trim();
    if (!trimmed || sending) return;
    setDraft("");
    if (textareaRef.current) {
      textareaRef.current.style.height = "";
    }
    const contextDoc =
      includeActiveDoc && activeDocPath ? activeDocPath : undefined;

    // Interrupting an active bubble dispatch or disabled debounce sends immediately.
    if (inputDebounceMs <= 0 || Boolean(dispatchingQueue)) {
      if (debounceTimerRef.current !== null) {
        clearTimeout(debounceTimerRef.current);
        debounceTimerRef.current = null;
      }
      const combined = [...bufferRef.current, trimmed].join("\n");
      bufferRef.current = [];
      setBufferedInputs([]);
      await sendMessage(combined, sendMode, contextDoc);
      return;
    }

    bufferRef.current = [...bufferRef.current, trimmed];
    pendingSendMetaRef.current = { mode: sendMode, contextDoc };
    setBufferedInputs([...bufferRef.current]);
    if (debounceTimerRef.current !== null) {
      clearTimeout(debounceTimerRef.current);
    }
    debounceTimerRef.current = setTimeout(() => {
      void flushBufferedInputs();
    }, inputDebounceMs);
  };

  const handleCreateSession = async () => {
    await createSession(
      undefined,
      sendMode === "roundtable" ? "roundtable" : "companion",
    );
  };

  return (
    <div className="ambra-chat-cabin" data-testid="chat-cabin">
      {/* Session Switcher */}
      <div className="ambra-cabin-session-bar">
        <select
          className="ambra-input ambra-session-select"
          aria-label="切换对话会话"
          value={activeSessionId ?? ""}
          onChange={(e) => {
            if (e.target.value) {
              void selectSession(e.target.value);
            }
          }}
        >
          {sessions.length === 0 ? (
            <option value="">新对话</option>
          ) : (
            sessions.map((sess) => (
              <option key={sess.id} value={sess.id}>
                {sess.title}
              </option>
            ))
          )}
        </select>

        <button
          type="button"
          className="ambra-icon-btn"
          aria-label="新建对话会话"
          title="新建对话"
          onClick={() => void handleCreateSession()}
        >
          <Plus size={15} />
        </button>

        <button
          type="button"
          className={`ambra-icon-btn${showInnerThought ? " is-active" : ""}`}
          aria-label="默认展开内心独白"
          title="默认展开 TA 的内心独白"
          aria-pressed={showInnerThought}
          onClick={toggleShowInnerThought}
        >
          <Sparkles size={14} />
        </button>
      </div>

      {/* Mode Switcher + Mood Aura */}
      <ModeSwitcher />

      {/* Open Loops Bar */}
      <OpenLoopsBar />

      {/* Error Alert */}
      {turnError && (
        <div className="ambra-cabin-error" role="alert">
          <span>{turnError}</span>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="关闭对话错误"
            onClick={clearError}
          >
            <X size={13} />
          </button>
        </div>
      )}

      {/* Multi-Bubble Stream */}
      <BubbleStream
        messages={activeMessages}
        interruptedMessageIds={interruptedMessageIds}
        dispatchingQueue={activeDispatchQueue}
        isTypingBubble={isTypingBubble}
        showInnerThought={showInnerThought}
        activeTurnId={activeTurnId}
        turnPhase={turnPhase}
        streamingDeltas={streamingDeltas}
        activeToolTraces={activeToolTraces}
        toolTracesByMessageId={toolTracesByMessageId}
        onOpenCitation={(docPath) => {
          void useEditorStore.getState().openDoc(docPath);
          onNavigateToEditor?.(docPath);
        }}
        onSelectStarter={(prompt, mode) => {
          if (mode) {
            setSendMode(mode);
          }
          setDraft(prompt);
          textareaRef.current?.focus();
        }}
      />

      {/* Live 4-Role Roundtable Blackboard */}
      {showRoundtable && <RoundtablePanel />}

      {/* Composer */}
      <div className="ambra-chat-composer" data-testid="chat-composer">
        {bufferedInputs.length > 0 && (
          <div
            className="ambra-composer-debounce-bar"
            data-testid="input-debounce-bar"
          >
            <span>
              已暂存 {bufferedInputs.length} 条短句，将在{" "}
              {(inputDebounceMs / 1000).toFixed(1)}s 后合并发送
            </span>
            <button
              type="button"
              className="ambra-composer-chip"
              onClick={() => void flushBufferedInputs()}
            >
              立即发送
            </button>
          </div>
        )}
        <div className="ambra-composer-controls">
          <div
            className="ambra-composer-mode-toggle"
            role="group"
            aria-label="回复推理模式"
          >
            <button
              type="button"
              className={`ambra-composer-chip${sendMode === "auto" ? " is-active" : ""}`}
              aria-pressed={sendMode === "auto"}
              onClick={() => setSendMode("auto")}
            >
              <Sparkles size={11} />
              <span>Pi 智能</span>
            </button>
            <button
              type="button"
              className={`ambra-composer-chip${sendMode === "roundtable" ? " is-active" : ""}`}
              aria-pressed={sendMode === "roundtable"}
              onClick={() => setSendMode("roundtable")}
            >
              <Users size={11} />
              <span>议会圆桌</span>
            </button>
          </div>

          {activeDocPath && (
            <button
              type="button"
              className={`ambra-composer-chip${includeActiveDoc ? " is-active" : ""}`}
              aria-pressed={includeActiveDoc}
              title={`引用当前笔记：${activeDocPath}`}
              onClick={() => setIncludeActiveDoc((v) => !v)}
            >
              <FileText size={11} />
              <span>引用：{pathStem(activeDocPath)}</span>
            </button>
          )}
        </div>

        <div className="ambra-composer-input-wrap">
          <textarea
            ref={textareaRef}
            className="ambra-composer-textarea"
            rows={2}
            aria-label="向 Ambra 发送消息"
            placeholder="输入你想聊的，或抛出一个纠结... (Enter 发送 · Shift+Enter 换行)"
            value={draft}
            onChange={(e) => {
              setDraft(e.target.value);
              const el = e.currentTarget;
              el.style.height = "auto";
              if (el.scrollHeight > 0) {
                el.style.height = `${Math.min(132, Math.max(46, el.scrollHeight))}px`;
              }
            }}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) {
                return;
              }
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void handleSend();
              }
            }}
          />

          <div className="ambra-composer-actions">
            {activeTurnId && draft.trim() && (
              <button
                type="button"
                className="ambra-composer-chip is-active"
                aria-label="Pi 实时纠偏插话"
                title="不打断工具进度，向正在运行的 Pi Agent 注入实时纠偏指令 (Steer)"
                onClick={() => {
                  const text = draft.trim();
                  if (!text) return;
                  setDraft("");
                  void steerActiveTurn(text);
                }}
              >
                <Compass size={11} />
                <span>插话纠偏</span>
              </button>
            )}

            {isBusy && (
              <button
                type="button"
                className="ambra-cancel-turn-btn"
                aria-label="停止当前回复"
                onClick={() => void cancelActiveTurn()}
              >
                <Square size={11} />
                <span>停止</span>
              </button>
            )}

            <button
              type="button"
              className="ambra-primary-btn ambra-send-btn"
              aria-label="发送消息"
              disabled={!draft.trim() || sending}
              onClick={() => void handleSend()}
            >
              <Send size={13} />
              <span>发送</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
