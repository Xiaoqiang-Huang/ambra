import React from "react";
import { Sparkles } from "lucide-react";
import type { CompanionRelationMode, CompanionStateDto } from "../../lib/types";
import { useCompanionStore } from "../../stores/companionStore";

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

  const state = propState !== undefined ? propState : storeState;
  const activeMode: CompanionRelationMode = state?.relationMode ?? "twin";
  const moodLabel = state?.moodLabel || "平静专注";
  const valence = state?.moodValence ?? 0.15;
  const arousal = state?.moodArousal ?? 0.25;
  const tone = getMoodTone(valence);

  const handleSelect = (mode: CompanionRelationMode) => {
    if (onSelectMode) {
      void onSelectMode(mode);
      return;
    }
    void storeSetMode(mode);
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
        </span>
        <span className="ambra-mood-va">
          V {valence >= 0 ? `+${valence.toFixed(2)}` : valence.toFixed(2)} · A{" "}
          {arousal.toFixed(2)}
        </span>
      </div>
    </section>
  );
};
