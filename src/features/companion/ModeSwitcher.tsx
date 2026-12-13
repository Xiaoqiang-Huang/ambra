import React, { useState } from "react";
import { Heart, ShieldCheck, Sparkles } from "lucide-react";
import {
  companionGetRelationshipProfile,
  companionSaveRelationshipProfile,
} from "../../lib/ipc";
import type { CompanionRelationMode, CompanionStateDto } from "../../lib/types";
import { useCompanionStore } from "../../stores/companionStore";

const INTIMATE_ACK_KEY = "ambra.intimate.boundaryAck";

function loadIntimateAck(): boolean {
  try {
    return window.localStorage.getItem(INTIMATE_ACK_KEY) === "1";
  } catch {
    return false;
  }
}

function saveIntimateAck(): void {
  try {
    window.localStorage.setItem(INTIMATE_ACK_KEY, "1");
  } catch {
    // Ignore storage errors in restricted environments
  }
}

export interface ModeSwitcherProps {
  companionState?: CompanionStateDto | null;
  onSelectMode?: (mode: CompanionRelationMode) => void | Promise<unknown>;
}

const RELATION_OPTIONS: {
  id: CompanionRelationMode;
  label: string;
  hint: string;
}[] = [
  { id: "twin", label: "清醒分身", hint: "坦诚分析 · 反谄媚" },
  { id: "companion", label: "温暖陪伴", hint: "共情倾听 · 温和建议" },
  { id: "intimate", label: "深度亲密", hint: "共同记忆 · 长期羁绊" },
];

function getMoodTone(valence: number): "positive" | "neutral" | "low" {
  if (valence >= 0.25) return "positive";
  if (valence <= -0.2) return "low";
  return "neutral";
}

export const ModeSwitcher: React.FC<ModeSwitcherProps> = ({
  companionState: propState,
  onSelectMode,
}) => {
  const storeState = useCompanionStore((s) => s.companionState);
  const storeSetMode = useCompanionStore((s) => s.setRelationMode);

  const [intimateAck, setIntimateAck] = useState<boolean>(() =>
    typeof window !== "undefined" ? loadIntimateAck() : false,
  );
  const [pendingIntimateConfirm, setPendingIntimateConfirm] = useState(false);

  const state = propState !== undefined ? propState : storeState;
  const activeMode: CompanionRelationMode = state?.relationMode ?? "twin";
  const moodLabel = state?.moodLabel || "平静专注";
  const valence = state?.moodValence ?? 0.15;
  const arousal = state?.moodArousal ?? 0.25;
  const tone = getMoodTone(valence);
  const stage = state?.relationshipStage || "初识";
  const familiarity = Math.round(state?.familiarityScore ?? 10);
  const trust = Math.round(state?.trustScore ?? 10);

  const commitSelect = (mode: CompanionRelationMode) => {
    if (onSelectMode) {
      void onSelectMode(mode);
      return;
    }
    void storeSetMode(mode);
  };

  const handleSelect = (mode: CompanionRelationMode) => {
    if (mode === "intimate" && activeMode !== "intimate" && !intimateAck) {
      setPendingIntimateConfirm(true);
      return;
    }
    setPendingIntimateConfirm(false);
    commitSelect(mode);
  };

  const handleConfirmIntimate = async () => {
    saveIntimateAck();
    setIntimateAck(true);
    setPendingIntimateConfirm(false);
    try {
      const existing = await companionGetRelationshipProfile();
      if (existing && !existing.intimateBoundaryAck) {
        await companionSaveRelationshipProfile({
          ...existing,
          intimateBoundaryAck: true,
        });
      }
    } catch {
      // Safe fallback when running without backend profile persistence
    }
    commitSelect("intimate");
  };

  return (
    <section
      className="ambra-mode-switcher"
      data-testid="companion-mode-switcher"
      aria-label="陪伴关系模式与情绪光环"
    >
      <div
        className="ambra-mode-segmented"
        role="radiogroup"
        aria-label="关系模式切换"
      >
        {RELATION_OPTIONS.map((opt) => {
          const isActive = activeMode === opt.id;
          return (
            <button
              key={opt.id}
              type="button"
              role="radio"
              aria-checked={isActive}
              title={opt.hint}
              data-testid={`relation-mode-${opt.id}`}
              className={`ambra-mode-pill${isActive ? " is-active" : ""}`}
              onClick={() => handleSelect(opt.id)}
            >
              {opt.label}
            </button>
          );
        })}
      </div>

      <div
        className={`ambra-mood-aura is-${tone}`}
        data-testid="mood-aura-badge"
        title={state?.moodReason || "实时情绪效价与唤醒度"}
      >
        <span className="ambra-mood-aura-main">
          <Sparkles size={12} />
          <span>{moodLabel}</span>
          <span
            className="ambra-relationship-stage-chip"
            data-testid="relationship-stage-badge"
            title={`熟悉度 ${familiarity}/100 · 信赖度 ${trust}/100`}
          >
            <Heart size={10} />
            {stage}
          </span>
        </span>
        <span className="ambra-mood-va">
          V {valence >= 0 ? `+${valence.toFixed(2)}` : valence.toFixed(2)} · A{" "}
          {arousal.toFixed(2)}
        </span>
      </div>

      {(pendingIntimateConfirm || (activeMode === "intimate" && !intimateAck)) && (
        <div
          className="ambra-intimate-boundary-notice"
          data-testid="intimate-boundary-notice"
          role="note"
        >
          <ShieldCheck size={13} />
          <span>
            深度亲密模式仅面向成年用户，保持健康边界与现实连接；如遇情绪危机请优先联系亲友或心理援助热线 12356。
          </span>
          {pendingIntimateConfirm ? (
            <>
              <button
                type="button"
                className="ambra-inline-ack-btn"
                data-testid="confirm-intimate-mode-btn"
                onClick={() => void handleConfirmIntimate()}
              >
                确认并进入
              </button>
              <button
                type="button"
                className="ambra-inline-ack-btn"
                onClick={() => setPendingIntimateConfirm(false)}
              >
                取消
              </button>
            </>
          ) : (
            <button
              type="button"
              className="ambra-inline-ack-btn"
              onClick={() => {
                saveIntimateAck();
                setIntimateAck(true);
              }}
            >
              已知晓
            </button>
          )}
        </div>
      )}
    </section>
  );
};
