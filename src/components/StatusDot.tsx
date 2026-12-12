import React from "react";
import type { ScreenSenseState } from "../lib/types";
import "./components.css";

export interface StatusDotProps {
  state: ScreenSenseState;
  label?: string;
  size?: "sm" | "md";
  className?: string;
}

const STATE_TITLE_MAP: Record<ScreenSenseState, string> = {
  off: "已关闭",
  active: "运行中",
  paused: "已暂停",
  afk: "离开键鼠",
  privacy_blocked: "隐私保护已拦截",
};

export const StatusDot: React.FC<StatusDotProps> = ({
  state,
  label,
  size = "sm",
  className = "",
}) => {
  const dotClasses = [
    "ambra-status-dot",
    `is-${state}`,
    size === "md" ? "ambra-status-dot--md" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <span
      className={`ambra-status-badge ${className}`.trim()}
      data-status={state}
      title={label ?? STATE_TITLE_MAP[state]}
    >
      <span className={dotClasses} aria-hidden="true" />
      {label !== undefined && <span>{label}</span>}
    </span>
  );
};
