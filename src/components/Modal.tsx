import React, { useEffect, useId } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import "./components.css";

export interface ModalProps {
  open: boolean;
  onClose: () => void;
  title?: React.ReactNode;
  children: React.ReactNode;
  footer?: React.ReactNode;
  closeOnBackdrop?: boolean;
  closeOnEscape?: boolean;
  className?: string;
}

export const Modal: React.FC<ModalProps> = ({
  open,
  onClose,
  title,
  children,
  footer,
  closeOnBackdrop = true,
  closeOnEscape = true,
  className = "",
}) => {
  const titleId = useId();

  useEffect(() => {
    if (!open || !closeOnEscape) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [open, closeOnEscape, onClose]);

  if (!open) {
    return null;
  }

  const dialogNode = (
    <div
      className="ambra-modal-backdrop"
      data-testid="ambra-modal-backdrop"
      onClick={(event) => {
        if (closeOnBackdrop && event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={title ? titleId : undefined}
        className={`ambra-modal-dialog ${className}`.trim()}
      >
        <div className="ambra-modal-header">
          {title ? (
            <h2 id={titleId} className="ambra-modal-title">
              {title}
            </h2>
          ) : (
            <span />
          )}
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="关闭弹窗"
            onClick={onClose}
          >
            <X size={16} />
          </button>
        </div>
        <div className="ambra-modal-body">{children}</div>
        {footer && <div className="ambra-modal-footer">{footer}</div>}
      </div>
    </div>
  );

  if (typeof document !== "undefined") {
    const portalRoot =
      document.querySelector(".ambra-workbench") ?? document.body;
    return createPortal(dialogNode, portalRoot);
  }

  return dialogNode;
};
