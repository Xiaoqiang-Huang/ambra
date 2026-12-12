import React from "react";
import { AlertCircle, BookMarked, Sparkles } from "lucide-react";
import type { ChatMessageDto } from "../../lib/types";
import type {
  DispatchingQueueState,
  StreamingDeltaItem,
  TurnPhase,
} from "../../stores/companionStore";
import { useEditorStore } from "../../stores/editorStore";
import { InnerThoughtFold } from "./InnerThoughtFold";

export interface BubbleStreamProps {
  messages: ChatMessageDto[];
  interruptedMessageIds?: Record<string, boolean>;
  dispatchingQueue?: DispatchingQueueState | null;
  isTypingBubble?: boolean;
  showInnerThought?: boolean;
  activeTurnId?: string | null;
  turnPhase?: TurnPhase | null;
  streamingDeltas?: StreamingDeltaItem[];
  onOpenCitation?: (docPath: string) => void;
}

export const BubbleStream: React.FC<BubbleStreamProps> = ({
  messages,
  interruptedMessageIds = {},
  dispatchingQueue = null,
  isTypingBubble = false,
  showInnerThought = false,
  activeTurnId = null,
  turnPhase = null,
  streamingDeltas = [],
  onOpenCitation,
}) => {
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

  const hasContent =
    messages.length > 0 ||
    Boolean(dispatchingQueue) ||
    isTypingBubble ||
    Boolean(activeTurnId);

  return (
    <div
      className="ambra-bubble-stream"
      data-testid="bubble-stream"
      role="log"
      aria-live="polite"
      aria-label="陪伴对话消息流"
    >
      {!hasContent && (
        <div className="ambra-bubble-empty" data-testid="bubble-stream-empty">
          <Sparkles size={16} />
          <p>
            你好，我是 Ambra。可以随时和我聊聊此刻的想法、纠结，或切换到内在议会圆桌。
          </p>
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
          {replyPreview ? (
            <div className="ambra-bubble is-assistant is-streaming">
              {replyPreview}
            </div>
          ) : (
            <div className="ambra-typing-shimmer">
              <span className="ambra-typing-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span>
                {turnPhase === "reply" ? "正在组织回复..." : "正在思考与检索记忆..."}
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
    </div>
  );
};
