import React, { useState } from "react";
import { Check, ChevronDown, ChevronRight, Clock, X } from "lucide-react";
import type { OpenLoopDto } from "../../lib/types";
import { useCompanionStore } from "../../stores/companionStore";

export interface OpenLoopsBarProps {
  openLoops?: OpenLoopDto[];
  onResolve?: (
    loopId: string,
    status: "resolved" | "expired",
  ) => Promise<boolean> | void;
}

export const OpenLoopsBar: React.FC<OpenLoopsBarProps> = ({
  openLoops: propLoops,
  onResolve,
}) => {
  const storeLoops = useCompanionStore((s) => s.openLoops);
  const storeResolve = useCompanionStore((s) => s.resolveOpenLoop);

  const loops = (propLoops !== undefined ? propLoops : storeLoops).filter(
    (l) => l.status === "open" || l.status === "followed_up",
  );
  const [expanded, setExpanded] = useState(false);

  if (loops.length === 0) {
    return null;
  }

  const handleResolve = (loopId: string, status: "resolved" | "expired") => {
    if (onResolve) {
      void onResolve(loopId, status);
      return;
    }
    void storeResolve(loopId, status);
  };

  return (
    <section
      className="ambra-open-loops"
      data-testid="open-loops-bar"
      aria-label="未闭环挂念事项"
    >
      <button
        type="button"
        className="ambra-open-loops-summary"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
      >
        <span className="ambra-open-loops-title">
          <Clock size={13} />
          <span>未闭环挂念 ({loops.length})</span>
        </span>
        {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
      </button>

      {expanded && (
        <ul className="ambra-open-loops-list">
          {loops.map((loop) => (
            <li
              key={loop.id}
              className="ambra-open-loop-item"
              data-testid={`open-loop-item-${loop.id}`}
            >
              <div className="ambra-open-loop-info">
                <div className="ambra-open-loop-topic">{loop.topic}</div>
                <div className="ambra-open-loop-meta">
                  <span>情绪权重 {loop.emotionalWeight.toFixed(2)}</span>
                  <span>·</span>
                  <span>跟进 {loop.dueAfter.slice(0, 10)}</span>
                </div>
              </div>
              <div className="ambra-open-loop-actions">
                <button
                  type="button"
                  className="ambra-loop-action-btn is-resolve"
                  aria-label={`标记已解决 ${loop.topic}`}
                  onClick={() => handleResolve(loop.id, "resolved")}
                >
                  <Check size={12} />
                  <span>已解决</span>
                </button>
                <button
                  type="button"
                  className="ambra-loop-action-btn is-dismiss"
                  aria-label={`略过 ${loop.topic}`}
                  onClick={() => handleResolve(loop.id, "expired")}
                >
                  <X size={12} />
                  <span>略过</span>
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
};
