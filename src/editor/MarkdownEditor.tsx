import { Annotation, Compartment, EditorState, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import React, {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
} from "react";
import {
  resolveWikilinkInPaths,
  type EditorViewMode,
} from "../stores/editorStore";
import {
  createAmbraTheme,
  createEditorExtensions,
  createModeExtensions,
} from "./createEditorExtensions";
import "./editor.css";
import { findFrontmatterSpan } from "./frontmatterFoldExtension";
import type { SaveAttachmentFn } from "./imagePasteHandler";
import {
  applyMarkdownFormat,
  type MarkdownFormatAction,
} from "./markdownFormatting";

function defaultBodyCursorAnchor(rawContent: string): number {
  const doc = Text.of(rawContent.split(/\r?\n/));
  const fm = findFrontmatterSpan(doc);
  if (!fm) return 0;
  return Math.min(fm.to + 1, doc.length);
}

const ExternalSyncAnnotation = Annotation.define<boolean>();

export interface EditorJumpRequest {
  line: number;
  nonce: number;
}

export type EditorMeasureMode = "standard" | "wide" | "full";

export interface MarkdownEditorHandle {
  applyFormat: (action: MarkdownFormatAction) => void;
  focus: () => void;
}

export interface MarkdownEditorProps {
  docPath: string;
  content: string;
  viewMode?: EditorViewMode;
  theme?: "light" | "dark" | "anime";
  measure?: EditorMeasureMode;
  allNotePaths?: string[];
  jumpToLine?: EditorJumpRequest | null;
  onChange?: (content: string) => void;
  onSave?: (content: string) => void | Promise<unknown>;
  onOpenWikilink?: (target: string) => void;
  onSaveAttachment?: SaveAttachmentFn;
  autoSaveDelayMs?: number;
  readOnly?: boolean;
  className?: string;
}

function renderInlineMarkdown(
  text: string,
  allNotePaths: string[],
  onOpenWikilink?: (target: string) => void,
): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  const tokenRegex =
    /(`[^`\n]+`|\[\[[^\]\n]+\]\]|==[^=\n]+==|\*\*[^*\n]+\*\*|\*[^*\n]+\*|\[[^\]\n]+\]\([^)\n]+\))/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let keyIdx = 0;

  while ((match = tokenRegex.exec(text)) !== null) {
    if (match.index > lastIndex) {
      nodes.push(text.slice(lastIndex, match.index));
    }
    const token = match[0];
    keyIdx += 1;
    const key = `tok_${keyIdx}`;

    if (token.startsWith("`") && token.endsWith("`")) {
      nodes.push(
        <code key={key} className="cm-ambra-inline-code">
          {token.slice(1, -1)}
        </code>,
      );
    } else if (token.startsWith("[[") && token.endsWith("]]")) {
      const inner = token.slice(2, -2);
      const pipeIdx = inner.indexOf("|");
      const target = (pipeIdx >= 0 ? inner.slice(0, pipeIdx) : inner).trim();
      const label = (pipeIdx >= 0 ? inner.slice(pipeIdx + 1) : target).trim();
      const resolved = resolveWikilinkInPaths(target, allNotePaths);
      nodes.push(
        <button
          key={key}
          type="button"
          className={`ambra-reading-wikilink${resolved ? "" : " is-ghost"}`}
          data-wikilink-target={target}
          onClick={() => onOpenWikilink?.(target)}
        >
          {label}
        </button>,
      );
    } else if (token.startsWith("==") && token.endsWith("==")) {
      nodes.push(
        <mark key={key} className="cm-ambra-highlight">
          {token.slice(2, -2)}
        </mark>,
      );
    } else if (token.startsWith("**") && token.endsWith("**")) {
      nodes.push(<strong key={key}>{token.slice(2, -2)}</strong>);
    } else if (token.startsWith("*") && token.endsWith("*")) {
      nodes.push(<em key={key}>{token.slice(1, -1)}</em>);
    } else if (token.startsWith("[")) {
      const linkMatch = token.match(/^\[([^\]\n]+)\]\(([^)\n]+)\)$/);
      if (linkMatch) {
        const href = linkMatch[2].trim();
        const safeHref = /^(https?:|mailto:|#)/i.test(href) ? href : "#";
        nodes.push(
          <a
            key={key}
            href={safeHref}
            target="_blank"
            rel="noopener noreferrer"
            className="cm-ambra-link"
          >
            {linkMatch[1]}
          </a>,
        );
      } else {
        nodes.push(token);
      }
    }

    lastIndex = match.index + token.length;
  }

  if (lastIndex < text.length) {
    nodes.push(text.slice(lastIndex));
  }

  return nodes;
}

interface ReadingModeViewProps {
  content: string;
  allNotePaths: string[];
  jumpToLine?: EditorJumpRequest | null;
  onOpenWikilink?: (target: string) => void;
  onChange?: (content: string) => void;
}

const ReadingModeView: React.FC<ReadingModeViewProps> = ({
  content,
  allNotePaths,
  jumpToLine,
  onOpenWikilink,
  onChange,
}) => {
  const containerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!jumpToLine || !containerRef.current) return;
    const el = containerRef.current.querySelector<HTMLElement>(
      `[data-source-line="${jumpToLine.line}"]`,
    );
    if (el && typeof el.scrollIntoView === "function") {
      el.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }, [jumpToLine]);

  const renderedBlocks = useMemo(() => {
    const lines = content.split(/\r?\n/);
    const elements: React.ReactNode[] = [];
    let i = 0;

    if (lines[0]?.trim() === "---") {
      let endIdx = -1;
      for (let j = 1; j < lines.length; j += 1) {
        const t = lines[j].trim();
        if (t === "---" || t === "...") {
          endIdx = j;
          break;
        }
      }
      if (endIdx !== -1) {
        const propCount = lines
          .slice(1, endIdx)
          .filter((l) => /^[a-zA-Z0-9_-]+\s*:/.test(l.trim())).length;
        elements.push(
          <div key="fm" className="cm-ambra-frontmatter-pill">
            Frontmatter · {propCount} {propCount === 1 ? "property" : "properties"}
          </div>,
        );
        i = endIdx + 1;
      }
    }

    const toggleLineCheckbox = (lineIndex: number, currentlyChecked: boolean) => {
      if (!onChange) return;
      const nextLines = [...lines];
      nextLines[lineIndex] = nextLines[lineIndex].replace(
        /^(\s*(?:[-*+]|\d+[.)])\s+\[)([ xX])(\])/,
        `$1${currentlyChecked ? " " : "x"}$3`,
      );
      onChange(nextLines.join("\n"));
    };

    while (i < lines.length) {
      const line = lines[i];

      if (line.trim() === "") {
        i += 1;
        continue;
      }

      if (line.trimStart().startsWith("```")) {
        const startLine = i;
        const codeLines: string[] = [];
        i += 1;
        while (i < lines.length && !lines[i].trimStart().startsWith("```")) {
          codeLines.push(lines[i]);
          i += 1;
        }
        if (i < lines.length) i += 1;
        elements.push(
          <pre key={`code_${startLine}`}>
            <code>{codeLines.join("\n")}</code>
          </pre>,
        );
        continue;
      }

      const headingMatch = line.match(/^\s{0,3}(#{1,6})\s+(.+?)\s*#*\s*$/);
      if (headingMatch) {
        const level = headingMatch[1].length;
        const inner = renderInlineMarkdown(
          headingMatch[2],
          allNotePaths,
          onOpenWikilink,
        );
        const key = `h_${i}`;
        const lineNo = i + 1;
        if (level === 1) elements.push(<h1 key={key} data-source-line={lineNo}>{inner}</h1>);
        else if (level === 2) elements.push(<h2 key={key} data-source-line={lineNo}>{inner}</h2>);
        else if (level === 3) elements.push(<h3 key={key} data-source-line={lineNo}>{inner}</h3>);
        else if (level === 4) elements.push(<h4 key={key} data-source-line={lineNo}>{inner}</h4>);
        else if (level === 5) elements.push(<h5 key={key} data-source-line={lineNo}>{inner}</h5>);
        else elements.push(<h6 key={key} data-source-line={lineNo}>{inner}</h6>);
        i += 1;
        continue;
      }

      const taskMatch = line.match(
        /^(\s*(?:[-*+]|\d+[.)])\s+\[)([ xX])(\]\s*)(.*)$/,
      );
      if (taskMatch) {
        const lineIdx = i;
        const checked = taskMatch[2] === "x" || taskMatch[2] === "X";
        elements.push(
          <div key={`task_${lineIdx}`} className="ambra-reading-task-item">
            <input
              type="checkbox"
              className="cm-ambra-task-checkbox"
              checked={checked}
              aria-label="切换任务完成状态"
              onChange={() => toggleLineCheckbox(lineIdx, checked)}
            />
            <span>
              {renderInlineMarkdown(taskMatch[4], allNotePaths, onOpenWikilink)}
            </span>
          </div>,
        );
        i += 1;
        continue;
      }

      if (line.trimStart().startsWith(">")) {
        const quoteLines: string[] = [];
        const startLine = i;
        while (i < lines.length && lines[i].trimStart().startsWith(">")) {
          quoteLines.push(lines[i].replace(/^\s*>\s?/, ""));
          i += 1;
        }
        elements.push(
          <blockquote key={`bq_${startLine}`}>
            {renderInlineMarkdown(
              quoteLines.join(" "),
              allNotePaths,
              onOpenWikilink,
            )}
          </blockquote>,
        );
        continue;
      }

      elements.push(
        <p key={`p_${i}`}>
          {renderInlineMarkdown(line, allNotePaths, onOpenWikilink)}
        </p>,
      );
      i += 1;
    }

    return elements;
  }, [allNotePaths, content, onChange, onOpenWikilink]);

  return (
    <div
      ref={containerRef}
      className="ambra-reading-view"
      data-testid="ambra-reading-view"
      aria-label="阅读模式预览"
    >
      {renderedBlocks}
    </div>
  );
};

export const MarkdownEditor = forwardRef<
  MarkdownEditorHandle,
  MarkdownEditorProps
>(
  (
    {
      docPath,
      content,
      viewMode = "live-preview",
      theme = "light",
      measure = "wide",
      allNotePaths = [],
      jumpToLine = null,
      onChange,
      onSave,
      onOpenWikilink,
      onSaveAttachment,
      autoSaveDelayMs = 800,
      readOnly = false,
      className = "",
    },
    ref,
  ) => {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const autoSaveTimerRef = useRef<number | null>(null);

  useImperativeHandle(
    ref,
    () => ({
      applyFormat: (action: MarkdownFormatAction) => {
        if (viewRef.current && viewMode !== "reading") {
          applyMarkdownFormat(viewRef.current, action);
        }
      },
      focus: () => {
        viewRef.current?.focus();
      },
    }),
    [viewMode],
  );

  const modeCompartmentRef = useRef(new Compartment());
  const themeCompartmentRef = useRef(new Compartment());
  const readOnlyCompartmentRef = useRef(new Compartment());

  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);
  const onOpenWikilinkRef = useRef(onOpenWikilink);
  const onSaveAttachmentRef = useRef(onSaveAttachment);
  const allNotePathsRef = useRef(allNotePaths);
  const autoSaveDelayRef = useRef(autoSaveDelayMs);

  onChangeRef.current = onChange;
  onSaveRef.current = onSave;
  onOpenWikilinkRef.current = onOpenWikilink;
  onSaveAttachmentRef.current = onSaveAttachment;
  allNotePathsRef.current = allNotePaths;
  autoSaveDelayRef.current = autoSaveDelayMs;

  const clearAutoSaveTimer = () => {
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
  };

  useEffect(() => {
    if (viewMode === "reading") {
      clearAutoSaveTimer();
      if (viewRef.current) {
        viewRef.current.destroy();
        viewRef.current = null;
      }
      return;
    }

    const host = hostRef.current;
    if (!host) return;

    const modeComp = modeCompartmentRef.current;
    const themeComp = themeCompartmentRef.current;
    const readOnlyComp = readOnlyCompartmentRef.current;

    const baseExtensions = createEditorExtensions({
      viewMode,
      theme,
      getAllNotePaths: () => allNotePathsRef.current,
      onOpenWikilink: (target) => onOpenWikilinkRef.current?.(target),
      getSaveAttachment: () => onSaveAttachmentRef.current,
      onSaveShortcut: () => {
        clearAutoSaveTimer();
        const current = viewRef.current?.state.doc.toString();
        if (current !== undefined) {
          void onSaveRef.current?.(current);
        }
      },
      readOnly,
      compartments: {
        mode: modeComp,
        theme: themeComp,
        readOnly: readOnlyComp,
      },
    });

    const state = EditorState.create({
      doc: content,
      selection: { anchor: defaultBodyCursorAnchor(content) },
      extensions: [
        ...baseExtensions,
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return;
          const isExternal = update.transactions.some((tr) =>
            tr.annotation(ExternalSyncAnnotation),
          );
          if (isExternal) return;

          const nextDoc = update.state.doc.toString();
          onChangeRef.current?.(nextDoc);

          clearAutoSaveTimer();
          if (onSaveRef.current && autoSaveDelayRef.current > 0) {
            autoSaveTimerRef.current = window.setTimeout(() => {
              void onSaveRef.current?.(nextDoc);
            }, autoSaveDelayRef.current);
          }
        }),
      ],
    });

    const view = new EditorView({
      state,
      parent: host,
    });
    viewRef.current = view;

    return () => {
      clearAutoSaveTimer();
      view.destroy();
      viewRef.current = null;
    };
    // Re-mount only when switching between reading mode and CM6 mode
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [viewMode === "reading"]);

  const prevDocPathRef = useRef(docPath);

  // Sync external document content changes (e.g. tab switch or rename propagation)
  useEffect(() => {
    const view = viewRef.current;
    const isDocSwitch = prevDocPathRef.current !== docPath;
    prevDocPathRef.current = docPath;
    if (!view || viewMode === "reading") return;

    const currentDoc = view.state.doc.toString();
    if (content !== currentDoc) {
      clearAutoSaveTimer();
      view.dispatch({
        changes: { from: 0, to: currentDoc.length, insert: content },
        ...(isDocSwitch
          ? { selection: { anchor: defaultBodyCursorAnchor(content) } }
          : {}),
        annotations: ExternalSyncAnnotation.of(true),
      });
    }
  }, [docPath, content, viewMode]);

  // Reconfigure CM6 mode without destroying EditorView
  useEffect(() => {
    const view = viewRef.current;
    if (!view || viewMode === "reading") return;

    view.dispatch({
      effects: [
        modeCompartmentRef.current.reconfigure(
          createModeExtensions({
            viewMode,
            getAllNotePaths: () => allNotePathsRef.current,
            onOpenWikilink: (target) => onOpenWikilinkRef.current?.(target),
          }),
        ),
        themeCompartmentRef.current.reconfigure(createAmbraTheme(theme)),
        readOnlyCompartmentRef.current.reconfigure(
          EditorView.editable.of(!readOnly),
        ),
      ],
    });
  }, [viewMode, theme, readOnly, allNotePaths]);

  // Execute Outline heading jump requests inside CodeMirror 6
  useEffect(() => {
    const view = viewRef.current;
    if (!jumpToLine || !view || viewMode === "reading") return;
    const clampedLine = Math.max(
      1,
      Math.min(jumpToLine.line, view.state.doc.lines),
    );
    const lineObj = view.state.doc.line(clampedLine);
    const supportsRangeRects =
      typeof document !== "undefined" &&
      typeof document.createRange === "function" &&
      typeof document.createRange().getClientRects === "function";
    view.dispatch({
      selection: { anchor: lineObj.from },
      ...(supportsRangeRects
        ? { effects: EditorView.scrollIntoView(lineObj.from, { y: "center" }) }
        : {}),
    });
    view.focus();
  }, [jumpToLine, viewMode]);

  return (
    <div
      className={`ambra-editor-shell ${className}`.trim()}
      data-testid="ambra-markdown-editor"
      data-doc-path={docPath}
      data-view-mode={viewMode}
      data-measure={measure}
    >
      {viewMode === "reading" ? (
        <ReadingModeView
          content={content}
          allNotePaths={allNotePaths}
          jumpToLine={jumpToLine}
          onOpenWikilink={onOpenWikilink}
          onChange={onChange}
        />
      ) : (
        <div
          ref={hostRef}
          className="ambra-editor-cm-host"
          data-testid="ambra-cm-host"
        />
      )}
    </div>
  );
  },
);

MarkdownEditor.displayName = "MarkdownEditor";
