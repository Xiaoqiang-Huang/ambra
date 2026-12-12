import React, { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Plus, Send, Sparkles, Tag, X } from "lucide-react";
import {
  formatAmbraError,
  listenAmbraEvent,
  quickCaptureSave,
} from "../../lib/ipc";

export type QuickCaptureTheme = "light" | "dark" | "anime";

export interface QuickCaptureCapsuleProps {
  theme: QuickCaptureTheme;
  hideOnSave?: boolean;
  onQuickCaptureOpen?: () => void;
}

export const PRESET_CAPTURE_TAGS = ["随想", "待办", "灵感"] as const;

async function hideQuickCaptureWindow(): Promise<void> {
  try {
    const win = getCurrentWebviewWindow();
    await win.hide();
  } catch {
    // Safe no-op outside Tauri runtime (Vitest / browser preview)
  }
}

export const QuickCaptureCapsule: React.FC<QuickCaptureCapsuleProps> = ({
  theme,
  hideOnSave = false,
  onQuickCaptureOpen,
}) => {
  const [text, setText] = useState("");
  const [selectedTags, setSelectedTags] = useState<string[]>([]);
  const [customTags, setCustomTags] = useState<string[]>([]);
  const [tagInput, setTagInput] = useState("");
  const [autoHide, setAutoHide] = useState(hideOnSave);
  const [saving, setSaving] = useState(false);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [isError, setIsError] = useState(false);

  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const onOpenCallbackRef = useRef(onQuickCaptureOpen);
  onOpenCallbackRef.current = onQuickCaptureOpen;

  useEffect(() => {
    setAutoHide(hideOnSave);
  }, [hideOnSave]);

  const focusTextarea = useCallback(() => {
    textareaRef.current?.focus();
  }, []);

  useEffect(() => {
    focusTextarea();
  }, [focusTextarea]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    const subscribe = async () => {
      try {
        const stop = await listenAmbraEvent("quick-capture:open", () => {
          if (!active) return;
          setIsError((prevErr) => {
            if (prevErr) {
              setFeedback(null);
            }
            return false;
          });
          focusTextarea();
          onOpenCallbackRef.current?.();
        });
        if (typeof stop === "function") {
          if (active) {
            unlisten = stop;
          } else {
            stop();
          }
        }
      } catch {
        // Safe no-op outside Tauri event bus
      }
    };

    void subscribe();

    return () => {
      active = false;
      unlisten?.();
    };
  }, [focusTextarea]);

  const handleDismiss = useCallback(() => {
    setFeedback(null);
    setIsError(false);
    void hideQuickCaptureWindow();
  }, []);

  useEffect(() => {
    const handleWindowKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        handleDismiss();
      }
    };

    window.addEventListener("keydown", handleWindowKeyDown);
    return () => window.removeEventListener("keydown", handleWindowKeyDown);
  }, [handleDismiss]);

  const toggleTag = (tag: string) => {
    setSelectedTags((prev) =>
      prev.includes(tag) ? prev.filter((item) => item !== tag) : [...prev, tag],
    );
  };

  const handleAddCustomTag = () => {
    const normalized = tagInput.trim().replace(/^#+/, "").trim();
    if (!normalized) {
      setTagInput("");
      return;
    }

    const lower = normalized.toLowerCase();
    const existingPreset = PRESET_CAPTURE_TAGS.find(
      (tag) => tag.toLowerCase() === lower,
    );
    const existingCustom = customTags.find(
      (tag) => tag.toLowerCase() === lower,
    );
    const canonical = existingPreset ?? existingCustom ?? normalized;

    if (!existingPreset && !existingCustom) {
      setCustomTags((prev) => [...prev, canonical]);
    }

    setSelectedTags((prev) =>
      prev.includes(canonical) ? prev : [...prev, canonical],
    );
    setTagInput("");
  };

  const handleRemoveCustomTag = (tag: string) => {
    setCustomTags((prev) => prev.filter((item) => item !== tag));
    setSelectedTags((prev) => prev.filter((item) => item !== tag));
  };

  const handleSave = async () => {
    const trimmed = text.trim();
    if (!trimmed || saving) return;

    setSaving(true);
    setFeedback(null);
    setIsError(false);

    try {
      const tagsToSend = selectedTags.length > 0 ? selectedTags : undefined;
      const receipt = await quickCaptureSave(trimmed, tagsToSend);
      setText("");
      setSelectedTags([]);
      setCustomTags([]);
      setTagInput("");
      setFeedback(`已存入 ${receipt.path}`);
      setIsError(false);
      if (autoHide) {
        await hideQuickCaptureWindow();
      }
    } catch (err) {
      setIsError(true);
      setFeedback(formatAmbraError(err).message);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div
      className="ambra-quick-capture-shell"
      data-theme={theme}
      data-testid="quick-capture-view"
    >
      <div className="ambra-quick-capture-card">
        <div className="ambra-quick-capture-head">
          <div className="ambra-quick-capture-head-left">
            <Sparkles size={13} className="ambra-quick-capture-spark" />
            <span>Ambra 闪念胶囊</span>
          </div>
          <div className="ambra-quick-capture-head-right">
            <span className="ambra-quick-capture-shortcut-hint">
              Ctrl+Enter 保存 · Esc 收起
            </span>
            <button
              type="button"
              className="ambra-quick-capture-close"
              aria-label="关闭闪念胶囊"
              data-testid="quick-capture-close"
              onClick={handleDismiss}
            >
              <X size={14} />
            </button>
          </div>
        </div>

        <textarea
          ref={textareaRef}
          className="ambra-quick-capture-input"
          placeholder="记录此刻想法，直写本地 Vault 收件箱..."
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
              e.preventDefault();
              void handleSave();
            }
          }}
        />

        <div
          className="ambra-quick-capture-tags"
          aria-label="闪念标签"
        >
          <span className="ambra-quick-capture-tag-icon" aria-hidden="true">
            <Tag size={12} />
          </span>

          {PRESET_CAPTURE_TAGS.map((tag) => {
            const active = selectedTags.includes(tag);
            return (
              <button
                key={tag}
                type="button"
                className={`ambra-quick-capture-tag${active ? " is-selected" : ""}`}
                aria-pressed={active}
                onClick={() => toggleTag(tag)}
              >
                #{tag}
              </button>
            );
          })}

          {customTags.map((tag) => {
            const active = selectedTags.includes(tag);
            return (
              <span
                key={tag}
                className={`ambra-quick-capture-tag is-custom${active ? " is-selected" : ""}`}
              >
                <button
                  type="button"
                  className="ambra-quick-capture-tag-label"
                  aria-pressed={active}
                  onClick={() => toggleTag(tag)}
                >
                  #{tag}
                </button>
                <button
                  type="button"
                  className="ambra-quick-capture-tag-remove"
                  aria-label={`移除标签 ${tag}`}
                  onClick={() => handleRemoveCustomTag(tag)}
                >
                  <X size={11} />
                </button>
              </span>
            );
          })}

          <div className="ambra-quick-capture-tag-form">
            <input
              type="text"
              className="ambra-quick-capture-tag-input"
              aria-label="自定义标签"
              placeholder="自定义标签..."
              value={tagInput}
              onChange={(e) => setTagInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) {
                  return;
                }
                if (e.key === "Enter" && !e.ctrlKey && !e.metaKey) {
                  e.preventDefault();
                  handleAddCustomTag();
                }
              }}
            />
            <button
              type="button"
              className="ambra-quick-capture-tag-add"
              aria-label="添加标签"
              onClick={handleAddCustomTag}
              disabled={tagInput.trim().length === 0}
            >
              <Plus size={12} />
            </button>
          </div>
        </div>

        <div className="ambra-quick-capture-actions">
          <div className="ambra-quick-capture-footer-meta">
            <span
              className={`ambra-muted-copy ambra-quick-capture-feedback${isError ? " is-error" : ""}`}
              data-testid="quick-capture-feedback"
            >
              {feedback ?? "本地优先 · 零上传"}
            </span>
          </div>

          <div className="ambra-quick-capture-action-btns">
            <button
              type="button"
              className={`ambra-quick-capture-autohide${autoHide ? " is-active" : ""}`}
              aria-pressed={autoHide}
              onClick={() => setAutoHide((v) => !v)}
            >
              保存后收起
            </button>
            <button
              type="button"
              className="ambra-primary-btn"
              disabled={saving || text.trim().length === 0}
              onClick={() => void handleSave()}
            >
              <Send size={14} />
              <span>{saving ? "保存中..." : "保存闪念"}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
