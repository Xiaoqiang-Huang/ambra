import React from "react";
import "./components.css";

export type GlassCardPadding = "sm" | "md" | "lg";

export interface GlassCardProps extends React.HTMLAttributes<HTMLElement> {
  elevated?: boolean;
  padding?: GlassCardPadding;
  interactive?: boolean;
  as?: "div" | "section" | "article";
}

export const GlassCard: React.FC<GlassCardProps> = ({
  elevated = false,
  padding = "md",
  interactive = false,
  as: Tag = "div",
  className = "",
  children,
  ...rest
}) => {
  const classes = [
    "ambra-glass-card",
    elevated ? "ambra-glass-card--elevated" : "",
    `ambra-glass-card--pad-${padding}`,
    interactive ? "ambra-glass-card--interactive" : "",
    className,
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <Tag className={classes} {...rest}>
      {children}
    </Tag>
  );
};
