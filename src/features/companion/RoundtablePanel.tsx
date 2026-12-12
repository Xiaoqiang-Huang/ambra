import React, { useState } from "react";
import { Compass, Eye, Heart, History, Send, Users } from "lucide-react";
import type { InnerMindRoleId } from "../../lib/types";
import type { StreamingDeltaItem } from "../../stores/companionStore";
import { useCompanionStore } from "../../stores/companionStore";

export interface RoundtablePanelProps {
  activeTurnId?: string | null;
  streamingDeltas?: StreamingDeltaItem[];
  onInterject?: (text: string) => Promise<boolean> | void;
}

interface RoleDescriptor {
  id: InnerMindRoleId;
  label: string;
  subtitle: string;
  icon: React.ReactNode;
}

const INNER_COUNCIL_ROLES: RoleDescriptor[] = [
  {
    id: "experience-memory",
    label: "经历与记忆",
    subtitle: "追溯过往经验与事实线索",
    icon: <History size={13} />,
  },
  {
    id: "psychological-reflection",
    label: "心理映照",
    subtitle: "识别情绪张力与内在模式",
    icon: <Heart size={13} />,
  },
  {
    id: "project-knowledge",
    label: "项目与知识",
    subtitle: "关联当前笔记与长期目标",
    icon: <Compass size={13} />,
  },
  {
    id: "blind-spot-scrutiny",
    label: "盲区审视",
    subtitle: "质疑合理化与隐藏假设",
    icon: <Eye size={13} />,
  },
];

export const RoundtablePanel: React.FC<RoundtablePanelProps> = ({
  activeTurnId: propTurnId,
  streamingDeltas: propDeltas,
  onInterject,
}) => {
  const storeTurnId = useCompanionStore((s) => s.activeTurnId);
  const storeDeltas = useCompanionStore((s) => s.streamingDeltas);
  const storeInterject = useCompanionStore((s) => s.interjectRoundtable);

  const activeTurnId = propTurnId !== undefined ? propTurnId : storeTurnId;
  const streamingDeltas =
    propDeltas !== undefined ? propDeltas : storeDeltas;

  const [selectedRound, setSelectedRound] = useState<1 | 2>(1);
  const [interjectText, setInterjectText] = useState("");
  const [submitting, setSubmitting] = useState(false);

  const hasRound2 = streamingDeltas.some((d) => d.round === 2);
  const displayRound: 1 | 2 = hasRound2 ? 2 : selectedRound;

  const getRoleText = (roleId: InnerMindRoleId, round: 1 | 2): string => {
    return streamingDeltas
      .filter((d) => d.role === roleId && (d.round ?? 1) === round)
      .map((d) => d.text)
      .join("");
  };

  const interjections = streamingDeltas.filter(
    (d) => !d.role && d.text.includes("插话"),
  );

  const handleInterjectSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = interjectText.trim();
    if (!trimmed || !activeTurnId || submitting) return;
    setSubmitting(true);
    try {
      const ok = onInterject
        ? await onInterject(trimmed)
        : await storeInterject(trimmed);
      if (ok !== false) {
        setInterjectText("");
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <section
      className="ambra-roundtable-panel"
      data-testid="roundtable-panel"
      aria-label="4 角色内在议会圆桌"
    >
      <div className="ambra-roundtable-head">
        <div className="ambra-roundtable-title">
          <Users size={14} />
          <span>内在议会圆桌 · 4 角色黑板</span>
        </div>

        <div className="ambra-roundtable-rounds" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={displayRound === 1}
            className={`ambra-round-tab${displayRound === 1 ? " is-active" : ""}`}
            onClick={() => setSelectedRound(1)}
          >
            Round 1 · 视角展开
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={displayRound === 2}
            className={`ambra-round-tab${displayRound === 2 ? " is-active" : ""}`}
            onClick={() => setSelectedRound(2)}
          >
            Round 2 · 交叉质询
          </button>
        </div>
      </div>

      <div className="ambra-roundtable-grid">
        {INNER_COUNCIL_ROLES.map((role) => {
          const text = getRoleText(role.id, displayRound);
          const isSpeaking = Boolean(activeTurnId && text.length > 0);
          return (
            <article
              key={role.id}
              className={`ambra-roundtable-role-card${text ? " has-content" : ""}`}
              data-testid={`roundtable-role-${role.id}`}
            >
              <header className="ambra-roundtable-role-head">
                <span className="ambra-roundtable-role-name">
                  {role.icon}
                  <span>{role.label}</span>
                </span>
                <span className="ambra-roundtable-role-status">
                  {isSpeaking
                    ? "推演中"
                    : text
                      ? "已入板"
                      : "待发言"}
                </span>
              </header>
              <p className="ambra-roundtable-role-body">
                {text || role.subtitle}
              </p>
            </article>
          );
        })}
      </div>

      {interjections.length > 0 && (
        <div className="ambra-roundtable-interjections">
          {interjections.map((item, idx) => (
            <span key={`ij_${idx}`} className="ambra-interjection-pill">
              {item.text}
            </span>
          ))}
        </div>
      )}

      {activeTurnId && (
        <form
          className="ambra-roundtable-interject-form"
          onSubmit={(e) => void handleInterjectSubmit(e)}
        >
          <input
            type="text"
            className="ambra-input ambra-roundtable-interject-input"
            aria-label="插话或补充视角"
            placeholder="插话 / 补充视角，将注入 Round 2 议会讨论..."
            value={interjectText}
            onChange={(e) => setInterjectText(e.target.value)}
          />
          <button
            type="submit"
            className="ambra-primary-btn ambra-roundtable-interject-btn"
            disabled={!interjectText.trim() || submitting}
          >
            <Send size={12} />
            <span>插话</span>
          </button>
        </form>
      )}
    </section>
  );
};
