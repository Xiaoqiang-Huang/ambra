import React from "react";
import { Clock, GitBranch } from "lucide-react";
import { Button, Modal } from "../../components";
import { useMemoryStore } from "../../stores/memoryStore";
import {
  DIMENSION_LABEL_MAP,
  ROLE_LABEL_MAP,
  STATUS_LABEL_MAP,
  formatIsoTimestamp,
} from "./constants";

export interface EvolutionTimelineProps {
  open: boolean;
  onClose: () => void;
  focusTitle?: string;
  loading?: boolean;
}

export const EvolutionTimeline: React.FC<EvolutionTimelineProps> = ({
  open,
  onClose,
  focusTitle,
  loading = false,
}) => {
  const evolutionChain = useMemoryStore((s) => s.evolutionChain);

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={focusTitle ? `演化链 · ${focusTitle}` : "记忆双时态演化链"}
      className="ambra-evolution-modal"
      footer={
        <Button variant="ghost" onClick={onClose}>
          关闭
        </Button>
      }
    >
      <div
        className="ambra-evolution-timeline"
        data-testid="evolution-timeline"
      >
        {loading ? (
          <p className="ambra-muted-copy">正在加载双时态演化链...</p>
        ) : evolutionChain.length === 0 ? (
          <p className="ambra-muted-copy">暂无关联的历史演化版本记录。</p>
        ) : (
          <ol className="ambra-evolution-list">
            {evolutionChain.map((node, index) => (
              <li
                key={node.id}
                className={`ambra-evolution-item is-${node.status}`}
                data-testid={`evolution-node-${node.id}`}
              >
                <div className="ambra-evolution-spine" aria-hidden="true">
                  <span className="ambra-evolution-dot">v{index + 1}</span>
                </div>
                <div className="ambra-evolution-card">
                  <div className="ambra-evolution-head">
                    <div className="ambra-memory-badges">
                      <span className="ambra-chip">
                        {DIMENSION_LABEL_MAP[node.dimension]}
                      </span>
                      <span
                        className={`ambra-role-badge is-${node.memoryRole}`}
                      >
                        {ROLE_LABEL_MAP[node.memoryRole]}
                      </span>
                      <span className={`ambra-memory-status is-${node.status}`}>
                        {STATUS_LABEL_MAP[node.status]}
                      </span>
                    </div>
                  </div>

                  <h4 className="ambra-evolution-title">{node.title}</h4>
                  <p className="ambra-evolution-content">{node.content}</p>

                  {node.evolutionReason && (
                    <div className="ambra-evolution-reason">
                      <GitBranch size={13} />
                      <span>演化原因：{node.evolutionReason}</span>
                    </div>
                  )}

                  <div className="ambra-evolution-meta">
                    <span>
                      <Clock size={12} /> 生效 validAt:{" "}
                      {formatIsoTimestamp(node.validAt)}
                    </span>
                    <span>
                      失效 invalidAt: {formatIsoTimestamp(node.invalidAt)}
                    </span>
                    <span>
                      过期 expiredAt: {formatIsoTimestamp(node.expiredAt)}
                    </span>
                  </div>
                </div>
              </li>
            ))}
          </ol>
        )}
      </div>
    </Modal>
  );
};
