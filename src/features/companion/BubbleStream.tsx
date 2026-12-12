import React, { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  ArrowDown,
  BookMarked,
  CheckCircle2,
  Loader2,
  Sparkles,
  Wrench,
} from "lucide-react";
import type { ChatMessageDto, ChatSendMode } from "../../lib/types";
import type {
  DispatchingQueueState,
  PiToolTraceItem,
  StreamingDeltaItem,
  TurnPhase,
} from "../../stores/companionStore";
import { useEditorStore } from "../../stores/editorStore";
import { InnerThoughtFold } from "./InnerThoughtFold";
import { extractStreamingBubbles } from "./streamingBubbles";

export interface BubbleStreamProps {
  messages: ChatMessageDto[];
  interruptedMessageIds?: Record<string, boolean>;
  dispatchingQueue?: DispatchingQueueState | null;
  isTypingBubble?: boolean;
  showInnerThought?: boolean;
  activeTurnId?: string | null;
  turnPhase?: TurnPhase | null;
  streamingDeltas?: StreamingDeltaItem[];
  activeToolTraces?: PiToolTraceItem[];
  toolTracesByMessageId?: Record<string, PiToolTraceItem[]>;
  onOpenCitation?: (docPath: string) => void;
  onSelectStarter?: (prompt: string, mode?: ChatSendMode) => void;
}

const CONVERSATION_STARTERS: {
  label: string;
  prompt: string;
  mode: ChatSendMode;
}[] = [
  {
    label: "复盘今日重点推进",
    prompt: "结合我今天的笔记，帮我梳理一下今天真正推进的核心进展和还没收尾的事项。",
    mode: "auto",
  },
  {
    label: "开启四角色议会圆桌",
    prompt: "我最近在一个关键决策上有纠结，请开启四角色内在议会帮我从经历、心理、项目与盲区四个角度拆解。",
    mode: "roundtable",
  },
  {
    label: "检视近期状态与节律",
    prompt: "结合我的五维长期记忆和边界原则，看看我最近的工作与情绪节律有没有值得注意的盲点。",
    mode: "auto",
  },
];

export const BubbleStream: React.FC<BubbleStreamProps> = ({
  messages,
  interruptedMessageIds = {},
  dispatchingQueue = null,
  isTypingBubble = false,
  showInnerThought = false,
  activeTurnId = null,
  turnPhase = null,
  streamingDeltas = [],
  activeToolTraces = [],
  toolTracesByMessageId = {},
  onOpenCitation,
  onSelectStarter,
}) => {
  const streamRef = useRef<HTMLDivElement | null>(null);
  const stickToBottomRef = useRef(true);
  const [showJumpBottom, setShowJumpBottom] = useState(false);

  const handleCitationClick = (path: string) => {
    if (onOpenCitation) {
      onOpenCitation(path);
      return;
    }
    void useEditorStore.getState().openDoc(path);
  };

  const replyPreview = streamingDeltas
    .filter((d) => !d.role)
    .map((d) => d.text)
    .join("");
  const streamedReply = extractStreamingBubbles(replyPreview);

  const hasContent =
    messages.length > 0 ||
    Boolean(dispatchingQueue) ||
    isTypingBubble ||
    Boolean(activeTurnId);

  const scrollToLatest = () => {
    const el = streamRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
    stickToBottomRef.current = true;
    setShowJumpBottom(false);
  };

  useEffect(() => {
    if (!stickToBottomRef.current) return;
    const el = streamRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [
    messages.length,
    dispatchingQueue?.shownBubbles.length,
    streamingDeltas.length,
    isTypingBubble,
  ]);

  return (
    <div
      ref={streamRef}
      className="ambra-bubble-stream"
      data-testid="bubble-stream"
      role="log"
      aria-live="polite"
      aria-label="陪伴对话消息流"
      onScroll={(e) => {
        const el = e.currentTarget;
        const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
        stickToBottomRef.current = nearBottom;
        setShowJumpBottom(!nearBottom && hasContent);
      }}
    >
      {!hasContent && (
        <div className="ambra-bubble-empty" data-testid="bubble-stream-empty">
          <Sparkles size={16} />
          <p>
            你好，我是 Ambra。可以随时和我聊聊此刻的想法、纠结，或切换到内在议会圆桌。
          </p>
          {onSelectStarter && (
            <div className="ambra-starter-chips" aria-label="快捷开场话题">
              {CONVERSATION_STARTERS.map((item) => (
                <button
                  key={item.label}
                  type="button"
                  className="ambra-starter-chip"
                  onClick={() => onSelectStarter(item.prompt, item.mode)}
                >
                  {item.label}
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {messages.map((msg) => {
        const isUser = msg.role === "user";
        const isInterrupted = Boolean(interruptedMessageIds[msg.id]);

        return (
          <div
            key={msg.id}
            className={`ambra-turn-group ${isUser ? "is-user" : "is-assistant"}`}
            data-testid={`message-group-${msg.id}`}
          >
            {!isUser && msg.origin === "proactive" && (
              <span className="ambra-turn-tag is-proactive">主动关怀脉冲</span>
            )}

            {!isUser && msg.innerThought && (
              <InnerThoughtFold
                innerThought={msg.innerThought}
                defaultOpen={showInnerThought}
              />
            )}

            {!isUser && (toolTracesByMessageId[msg.id]?.length ?? 0) > 0 && (
              <div
                className="ambra-pi-trace-row"
                aria-label="Pi Agent 工具调用轨迹"
                data-testid={`pi-trace-row-${msg.id}`}
              >
                {toolTracesByMessageId[msg.id].map((trace) => (
                  <span
                    key={trace.toolCallId}
                    className={`ambra-pi-trace-pill is-${trace.status}`}
                    title={trace.preview ?? trace.toolName}
                  >
                    <Wrench size={10} />
                    <span>Pi · {trace.toolLabel}</span>
                    {trace.status === "done" && <CheckCircle2 size={10} />}
                  </span>
                ))}
              </div>
            )}

            <div className="ambra-turn-bubbles">
              {msg.bubbles.map((bubble, idx) => (
                <div
                  key={`${msg.id}_b_${idx}`}
                  className={`ambra-bubble ${isUser ? "is-user" : "is-assistant"}`}
                >
                  {bubble}
                </div>
              ))}
            </div>

            {isInterrupted && (
              <div
                className="ambra-interrupted-badge"
                data-testid={`interrupted-badge-${msg.id}`}
              >
                <AlertCircle size={11} />
                <span>已打断 · 未读气泡已转入下轮上下文</span>
              </div>
            )}

            {msg.citations.length > 0 && (
              <div className="ambra-citation-row" aria-label="引用来源">
                {msg.citations.map((cite) => (
                  <button
                    key={`${msg.id}_${cite}`}
                    type="button"
                    className="ambra-citation-pill"
                    title={`打开引用笔记：${cite}`}
                    onClick={() => handleCitationClick(cite)}
                  >
                    <BookMarked size={11} />
                    <span>{cite}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        );
      })}

      {/* Live sequential BubbleDispatcher output */}
      {dispatchingQueue && (
        <div
          className="ambra-turn-group is-assistant is-dispatching"
          data-testid="dispatching-turn-group"
        >
          {dispatchingQueue.innerThought && (
            <InnerThoughtFold
              innerThought={dispatchingQueue.innerThought}
              defaultOpen={showInnerThought}
            />
          )}

          {dispatchingQueue.shownBubbles.length > 0 && (
            <div className="ambra-turn-bubbles">
              {dispatchingQueue.shownBubbles.map((bubble, idx) => (
                <div
                  key={`live_${dispatchingQueue.turnId}_${idx}`}
                  className="ambra-bubble is-assistant is-entering"
                >
                  {bubble}
                </div>
              ))}
            </div>
          )}

          {dispatchingQueue.citations.length > 0 && (
            <div className="ambra-citation-row" aria-label="引用来源">
              {dispatchingQueue.citations.map((cite) => (
                <button
                  key={`live_${cite}`}
                  type="button"
                  className="ambra-citation-pill"
                  onClick={() => handleCitationClick(cite)}
                >
                  <BookMarked size={11} />
                  <span>{cite}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Streaming phase indicator before turn-complete */}
      {activeTurnId && !dispatchingQueue && turnPhase !== "roundtable" && (
        <div
          className="ambra-turn-group is-assistant"
          data-testid="streaming-thinking-indicator"
        >
          {activeToolTraces.length > 0 && (
            <div
              className="ambra-pi-trace-row"
              data-testid="active-pi-tool-traces"
              aria-label="Pi Agent 正在执行的工具"
            >
              {activeToolTraces.map((trace) => (
                <span
                  key={trace.toolCallId}
                  className={`ambra-pi-trace-pill is-${trace.status}`}
                  title={trace.preview ?? trace.toolName}
                >
                  {trace.status === "running" ? (
                    <Loader2 size={10} className="ambra-spin" />
                  ) : (
                    <Wrench size={10} />
                  )}
                  <span>Pi · {trace.toolLabel}</span>
                  {trace.status === "done" && <CheckCircle2 size={10} />}
                </span>
              ))}
            </div>
          )}
          {streamedReply.bubbles.length > 0 ? (
            <div className="ambra-turn-bubbles" data-testid="streaming-live-bubbles">
              {streamedReply.bubbles.map((text, idx) => (
                <div
                  key={`stream_b_${idx}`}
                  className="ambra-bubble is-assistant is-streaming"
                >
                  {text}
                </div>
              ))}
            </div>
          ) : (
            <div className="ambra-typing-shimmer">
              <span className="ambra-typing-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span>
                {turnPhase === "reply"
                  ? streamedReply.isJsonPayload
                    ? "正在整理思绪与回复..."
                    : "正在组织回复..."
                  : "已读 · 正在检索记忆与思考..."}
              </span>
            </div>
          )}
        </div>
      )}

      {/* Live typing shimmer between BubbleDispatcher ticks */}
      {isTypingBubble && (
        <div
          className="ambra-typing-shimmer"
          data-testid="typing-bubble-shimmer"
        >
          <span className="ambra-typing-dots" aria-hidden="true">
            <i />
            <i />
            <i />
          </span>
          <span>正在输入...</span>
        </div>
      )}

      {showJumpBottom && (
        <button
          type="button"
          className="ambra-scroll-bottom-btn"
          aria-label="滚动至最新消息"
          onClick={scrollToLatest}
        >
          <ArrowDown size={12} />
          <span>最新消息</span>
        </button>
      )}
    </div>
  );
};
