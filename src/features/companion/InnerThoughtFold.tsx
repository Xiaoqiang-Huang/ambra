import React, { useState } from "react";
import { ChevronDown, ChevronRight, Sparkles } from "lucide-react";

export interface InnerThoughtFoldProps {
  innerThought: string;
  defaultOpen?: boolean;
}

export const InnerThoughtFold: React.FC<InnerThoughtFoldProps> = ({
  innerThought,
  defaultOpen = false,
}) => {
  const [open, setOpen] = useState(defaultOpen);

  if (!innerThought.trim()) {
    return null;
  }

  return (
    <div
      className={`ambra-inner-thought${open ? " is-open" : ""}`}
      data-testid="inner-thought-fold"
    >
      <button
        type="button"
        className="ambra-inner-thought-toggle"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span className="ambra-inner-thought-label">
          <Sparkles size={12} />
          <span>TA 在想什么 · 内心独白</span>
        </span>
        {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
      </button>

      {open && (
        <div
          className="ambra-inner-thought-body"
          data-testid="inner-thought-content"
        >
          {innerThought}
        </div>
      )}
    </div>
  );
};
