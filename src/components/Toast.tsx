import React, { useEffect } from "react";
import { X } from "lucide-react";
import { create } from "zustand";
import "./components.css";

export type ToastKind = "info" | "success" | "warning" | "error";

export interface ToastItem {
  id: string;
  kind: ToastKind;
  title?: string;
  message: string;
  durationMs?: number;
}

interface ToastStoreState {
  toasts: ToastItem[];
  pushToast: (input: Omit<ToastItem, "id"> & { id?: string }) => string;
  dismissToast: (id: string) => void;
  clearToasts: () => void;
}

let toastSeq = 0;

export const useToastStore = create<ToastStoreState>((set) => ({
  toasts: [],
  pushToast: (input) => {
    toastSeq += 1;
    const id = input.id ?? `toast_${toastSeq}_${Date.now()}`;
    const item: ToastItem = {
      durationMs: 4000,
      ...input,
      id,
    };
    set((state) => ({ toasts: [...state.toasts, item] }));
    return id;
  },
  dismissToast: (id) =>
    set((state) => ({
      toasts: state.toasts.filter((item) => item.id !== id),
    })),
  clearToasts: () => set({ toasts: [] }),
}));

export const toast = {
  info: (message: string, title?: string, durationMs?: number) =>
    useToastStore.getState().pushToast({ kind: "info", message, title, durationMs }),
  success: (message: string, title?: string, durationMs?: number) =>
    useToastStore.getState().pushToast({ kind: "success", message, title, durationMs }),
  warning: (message: string, title?: string, durationMs?: number) =>
    useToastStore.getState().pushToast({ kind: "warning", message, title, durationMs }),
  error: (message: string, title?: string, durationMs?: number) =>
    useToastStore.getState().pushToast({ kind: "error", message, title, durationMs }),
};

export interface ToastProps {
  item: ToastItem;
  onDismiss: (id: string) => void;
}

export const Toast: React.FC<ToastProps> = ({ item, onDismiss }) => {
  useEffect(() => {
    const duration = item.durationMs ?? 4000;
    if (duration <= 0) return;
    const timer = window.setTimeout(() => {
      onDismiss(item.id);
    }, duration);
    return () => window.clearTimeout(timer);
  }, [item.id, item.durationMs, onDismiss]);

  return (
    <div
      role="status"
      aria-live="polite"
      className={`ambra-toast ambra-toast--${item.kind}`}
      data-testid={`toast-${item.kind}`}
    >
      <div className="ambra-toast-content">
        {item.title && <div className="ambra-toast-title">{item.title}</div>}
        <div className="ambra-toast-message">{item.message}</div>
      </div>
      <button
        type="button"
        className="ambra-icon-btn"
        aria-label="关闭通知"
        onClick={() => onDismiss(item.id)}
      >
        <X size={14} />
      </button>
    </div>
  );
};

export const ToastContainer: React.FC = () => {
  const toasts = useToastStore((s) => s.toasts);
  const dismissToast = useToastStore((s) => s.dismissToast);

  if (toasts.length === 0) {
    return null;
  }

  return (
    <div className="ambra-toast-container" data-testid="ambra-toast-container">
      {toasts.map((item) => (
        <Toast key={item.id} item={item} onDismiss={dismissToast} />
      ))}
    </div>
  );
};
