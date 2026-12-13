import { Annotation, Compartment, EditorState, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import React, {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  Bold,
  Code,
  Highlighter,
  Italic,
  Link,
  Link2,
  Strikethrough,
} from "lucide-react";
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
  extractLineImages,
  resolveVaultImageSrc,
} from "./imagePreviewExtension";
import {
  applyMarkdownFormat,
  type MarkdownFormatAction,
} from "./markdownFormatting";
import { parseMarkdownTable } from "./tablePreviewExtension";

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

export interface EditorCursorPosition {
  line: number;
  col: number;
  selectedChars: number;
}

export interface MarkdownEditorProps {
  docPath: string;
  content: string;
  vaultRootPath?: string | null;
  viewMode?: EditorViewMode;
  theme?: "light" | "dark";
  measure?: EditorMeasureMode;
  allNotePaths?: string[];
  jumpToLine?: EditorJumpRequest | null;
  onChange?: (content: string) => void;
  onSave?: (content: string) => void | Promise<unknown>;
  onOpenWikilink?: (target: string) => void;
  onSaveAttachment?: SaveAttachmentFn;
  onCursorChange?: (cursor: EditorCursorPosition) => void;
  autoSaveDelayMs?: number;
  readOnly?: boolean;
  className?: string;
}

function renderInlineMarkdown(
  text: string,
  allNotePaths: string[],
  onOpenWikilink?: (target: string) => void,
  vaultRootPath?: string | null,
  docPath?: string,
): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  const tokenRegex =
    /(!\[[^\]\n]*\]\([^)\n]+\)|!\[\[[^\]\n]+\]\]|`[^`\n]+`|\[\[[^\]\n]+\]\]|\$\$[^$\n]+\$\$|\$[^$\n]+\$|==[^=\n]+==|~~[^~\n]+~~|\*\*[^*\n]+\*\*|\*[^*\n]+\*|\[[^\]\n]+\]\([^)\n]+\))/g;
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

    if (token.startsWith("![")) {
      const parsedImgs = extractLineImages(token, 0);
      const img = parsedImgs[0];
      if (img) {
        const src = resolveVaultImageSrc(img.rawTarget, vaultRootPath, docPath);
        nodes.push(
          <span key={key} className="cm-ambra-image-widget is-reading">
            <img
              src={src}
              alt={img.alt || "文档图片"}
              loading="lazy"
              style={img.widthPx ? { maxWidth: `${img.widthPx}px` } : undefined}
            />
            {img.alt && <span className="cm-ambra-image-caption">{img.alt}</span>}
          </span>,
        );
      } else {
        nodes.push(token);
      }
    } else if (token.startsWith("`") && token.endsWith("`")) {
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
    } else if (token.startsWith("$$") && token.endsWith("$$")) {
      nodes.push(
        <span key={key} className="cm-ambra-math-block">
          {token.slice(2, -2)}
        </span>,
      );
    } else if (token.startsWith("$") && token.endsWith("$")) {
      nodes.push(
        <span key={key} className="cm-ambra-math-inline">
          {token.slice(1, -1)}
        </span>,
      );
    } else if (token.startsWith("==") && token.endsWith("==")) {
      nodes.push(
        <mark key={key} className="cm-ambra-highlight">
          {token.slice(2, -2)}
        </mark>,
      );
    } else if (token.startsWith("~~") && token.endsWith("~~")) {
      nodes.push(
        <del key={key} className="cm-ambra-strike">
          {token.slice(2, -2)}
        </del>,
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
  docPath: string;
  vaultRootPath?: string | null;
  content: string;
  allNotePaths: string[];
  jumpToLine?: EditorJumpRequest | null;
  onOpenWikilink?: (target: string) => void;
  onChange?: (content: string) => void;
}

const ReadingModeView: React.FC<ReadingModeViewProps> = ({
  docPath,
  vaultRootPath,
  content,
  allNotePaths,
  jumpToLine,
  onOpenWikilink,
  onChange,
}) => {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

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
        const lang = line.trim().slice(3).trim();
        const codeLines: string[] = [];
        i += 1;
        while (i < lines.length && !lines[i].trimStart().startsWith("```")) {
          codeLines.push(lines[i]);
          i += 1;
        }
        if (i < lines.length) i += 1;
        const body = codeLines.join("\n");
        const blockKey = `code_${startLine}`;
        elements.push(
          <div key={blockKey} className="ambra-reading-codeblock">
            <div className="ambra-reading-codeblock-head">
              <span className="cm-ambra-code-lang">{lang || "code"}</span>
              <button
                type="button"
                className="cm-ambra-code-copy"
                onClick={() => {
                  void navigator.clipboard?.writeText(body);
                  setCopiedKey(blockKey);
                  window.setTimeout(() => setCopiedKey(null), 1400);
                }}
              >
                {copiedKey === blockKey ? "已复制" : "复制"}
              </button>
            </div>
            <pre>
              <code>{body}</code>
            </pre>
          </div>,
        );
        continue;
      }

      if (line.trim() === "$$") {
        const startLine = i;
        const mathLines: string[] = [];
        i += 1;
        while (i < lines.length && lines[i].trim() !== "$$") {
          mathLines.push(lines[i]);
          i += 1;
        }
        if (i < lines.length) i += 1;
        elements.push(
          <div key={`math_${startLine}`} className="ambra-reading-math-block">
            {mathLines.join("\n")}
          </div>,
        );
        continue;
      }

      if (/^\s{0,3}(?:[-*_]\s*){3,}$/.test(line)) {
        elements.push(<hr key={`hr_${i}`} className="ambra-reading-hr" />);
        i += 1;
        continue;
      }

      const table = parseMarkdownTable(lines, i);
      if (table) {
        elements.push(
          <div key={`tbl_${i}`} className="cm-ambra-table-widget is-reading">
            <table className="ambra-md-table">
              <thead>
                <tr>
                  {table.headers.map((h, hIdx) => (
                    <th
                      key={hIdx}
                      style={{ textAlign: table.alignments[hIdx] ?? "left" }}
                    >
                      {renderInlineMarkdown(
                        h,
                        allNotePaths,
                        onOpenWikilink,
                        vaultRootPath,
                        docPath,
                      )}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {table.rows.map((row, rIdx) => (
                  <tr key={rIdx}>
                    {row.map((cell, cIdx) => (
                      <td
                        key={cIdx}
                        style={{ textAlign: table.alignments[cIdx] ?? "left" }}
                      >
                        {renderInlineMarkdown(
                          cell,
                          allNotePaths,
                          onOpenWikilink,
                          vaultRootPath,
                          docPath,
                        )}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>,
        );
        i = table.endLine + 1;
        continue;
      }

      const headingMatch = line.match(/^\s{0,3}(#{1,6})\s+(.+?)\s*#*\s*$/);
      if (headingMatch) {
        const level = headingMatch[1].length;
        const inner = renderInlineMarkdown(
          headingMatch[2],
          allNotePaths,
          onOpenWikilink,
          vaultRootPath,
          docPath,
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
            <span className={checked ? "is-checked" : undefined}>
              {renderInlineMarkdown(
                taskMatch[4],
                allNotePaths,
                onOpenWikilink,
                vaultRootPath,
                docPath,
              )}
            </span>
          </div>,
        );
        i += 1;
        continue;
      }

      if (/^\s*[-*+]\s+/.test(line)) {
        const startLine = i;
        const listItems: string[] = [];
        while (
          i < lines.length &&
          /^\s*[-*+]\s+/.test(lines[i]) &&
          !/^\s*[-*+]\s+\[[ xX]\]/.test(lines[i])
        ) {
          listItems.push(lines[i].replace(/^\s*[-*+]\s+/, ""));
          i += 1;
        }
        elements.push(
          <ul key={`ul_${startLine}`} className="ambra-reading-list">
            {listItems.map((item, idx) => (
              <li key={idx}>
                {renderInlineMarkdown(
                  item,
                  allNotePaths,
                  onOpenWikilink,
                  vaultRootPath,
                  docPath,
                )}
              </li>
            ))}
          </ul>,
        );
        continue;
      }

      if (/^\s*\d+[.)]\s+/.test(line)) {
        const startLine = i;
        const listItems: string[] = [];
        while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
          listItems.push(lines[i].replace(/^\s*\d+[.)]\s+/, ""));
          i += 1;
        }
        elements.push(
          <ol key={`ol_${startLine}`} className="ambra-reading-list">
            {listItems.map((item, idx) => (
              <li key={idx}>
                {renderInlineMarkdown(
                  item,
                  allNotePaths,
                  onOpenWikilink,
                  vaultRootPath,
                  docPath,
                )}
              </li>
            ))}
          </ol>,
        );
        continue;
      }

      if (line.trimStart().startsWith(">")) {
        const quoteLines: string[] = [];
        const startLine = i;
        while (i < lines.length && lines[i].trimStart().startsWith(">")) {
          quoteLines.push(lines[i].replace(/^\s*>\s?/, ""));
          i += 1;
        }
        const calloutMatch = quoteLines[0]?.match(/^\[!([a-zA-Z0-9_-]+)\]\s*(.*)$/);
        if (calloutMatch) {
          const calloutKind = calloutMatch[1].toLowerCase();
          const calloutTitle = calloutMatch[2].trim() || calloutKind.toUpperCase();
          const bodyLines = quoteLines.slice(1);
          elements.push(
            <div
              key={`callout_${startLine}`}
              className={`ambra-reading-callout cm-ambra-callout-${calloutKind}`}
            >
              <div className="ambra-reading-callout-title">
                {calloutTitle}
              </div>
              {bodyLines.length > 0 && (
                <p>
                  {renderInlineMarkdown(
                    bodyLines.join(" "),
                    allNotePaths,
                    onOpenWikilink,
                    vaultRootPath,
                    docPath,
                  )}
                </p>
              )}
            </div>,
          );
        } else {
          elements.push(
            <blockquote key={`bq_${startLine}`}>
              {renderInlineMarkdown(
                quoteLines.join(" "),
                allNotePaths,
                onOpenWikilink,
                vaultRootPath,
                docPath,
              )}
            </blockquote>,
          );
        }
        continue;
      }

      elements.push(
        <p key={`p_${i}`}>
          {renderInlineMarkdown(
            line,
            allNotePaths,
            onOpenWikilink,
            vaultRootPath,
            docPath,
          )}
        </p>,
      );
      i += 1;
    }

    return elements;
  }, [allNotePaths, content, copiedKey, docPath, onChange, onOpenWikilink, vaultRootPath]);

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
      vaultRootPath = null,
      viewMode = "live-preview",
      theme = "light",
      measure = "wide",
      allNotePaths = [],
      jumpToLine = null,
      onChange,
      onSave,
      onOpenWikilink,
      onSaveAttachment,
      onCursorChange,
      autoSaveDelayMs = 800,
      readOnly = false,
      className = "",
    },
    ref,
  ) => {
  const shellRef = useRef<HTMLDivElement | null>(null);
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const autoSaveTimerRef = useRef<number | null>(null);
  const [selectionBar, setSelectionBar] = useState<{
    top: number;
    left: number;
  } | null>(null);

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
  const onCursorChangeRef = useRef(onCursorChange);
  const allNotePathsRef = useRef(allNotePaths);
  const vaultRootPathRef = useRef(vaultRootPath);
  const docPathRef = useRef(docPath);
  const autoSaveDelayRef = useRef(autoSaveDelayMs);

  onChangeRef.current = onChange;
  onSaveRef.current = onSave;
  onOpenWikilinkRef.current = onOpenWikilink;
  onSaveAttachmentRef.current = onSaveAttachment;
  onCursorChangeRef.current = onCursorChange;
  allNotePathsRef.current = allNotePaths;
  vaultRootPathRef.current = vaultRootPath;
  docPathRef.current = docPath;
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
      getVaultRootPath: () => vaultRootPathRef.current,
      getDocPath: () => docPathRef.current,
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
          if (update.docChanged) {
            const isExternal = update.transactions.some((tr) =>
              tr.annotation(ExternalSyncAnnotation),
            );
            if (!isExternal) {
              const nextDoc = update.state.doc.toString();
              onChangeRef.current?.(nextDoc);

              clearAutoSaveTimer();
              if (onSaveRef.current && autoSaveDelayRef.current > 0) {
                autoSaveTimerRef.current = window.setTimeout(() => {
                  void onSaveRef.current?.(nextDoc);
                }, autoSaveDelayRef.current);
              }
            }
          }

          if (update.selectionSet || update.docChanged) {
            const sel = update.state.selection.main;
            const lineObj = update.state.doc.lineAt(sel.head);
            const selectedChars = Math.abs(sel.to - sel.from);
            onCursorChangeRef.current?.({
              line: lineObj.number,
              col: sel.head - lineObj.from + 1,
              selectedChars,
            });

            if (selectedChars > 0 && !readOnly) {
              try {
                const shellRect = shellRef.current?.getBoundingClientRect();
                const coords = update.view.coordsAtPos(sel.from);
                if (
                  shellRect &&
                  coords &&
                  (coords.top !== 0 || coords.left !== 0)
                ) {
                  setSelectionBar({
                    top: Math.max(8, coords.top - shellRect.top - 42),
                    left: Math.min(
                      Math.max(16, coords.left - shellRect.left),
                      Math.max(16, shellRect.width - 260),
                    ),
                  });
                } else {
                  setSelectionBar({ top: 10, left: 20 });
                }
              } catch {
                setSelectionBar({ top: 10, left: 20 });
              }
            } else {
              setSelectionBar(null);
            }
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
            getVaultRootPath: () => vaultRootPathRef.current,
            getDocPath: () => docPathRef.current,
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

  const handleFloatingFormat = (action: MarkdownFormatAction) => {
    if (viewRef.current) {
      applyMarkdownFormat(viewRef.current, action);
    }
  };

  return (
    <div
      ref={shellRef}
      className={`ambra-editor-shell ${className}`.trim()}
      data-testid="ambra-markdown-editor"
      data-doc-path={docPath}
      data-view-mode={viewMode}
      data-measure={measure}
    >
      {viewMode === "reading" ? (
        <ReadingModeView
          docPath={docPath}
          vaultRootPath={vaultRootPath}
          content={content}
          allNotePaths={allNotePaths}
          jumpToLine={jumpToLine}
          onOpenWikilink={onOpenWikilink}
          onChange={onChange}
        />
      ) : (
        <>
          {selectionBar && !readOnly && (
            <div
              className="ambra-selection-toolbar"
              data-testid="editor-selection-toolbar"
              role="toolbar"
              aria-label="选中文本浮动排版栏"
              style={{ top: selectionBar.top, left: selectionBar.left }}
              onMouseDown={(e) => e.preventDefault()}
            >
              <button
                type="button"
                className="ambra-sel-btn"
                title="加粗 (Ctrl+B)"
                aria-label="浮动加粗"
                onClick={() => handleFloatingFormat("bold")}
              >
                <Bold size={13} />
              </button>
              <button
                type="button"
                className="ambra-sel-btn"
                title="斜体 (Ctrl+I)"
                aria-label="浮动斜体"
                onClick={() => handleFloatingFormat("italic")}
              >
                <Italic size={13} />
              </button>
              <button
                type="button"
                className="ambra-sel-btn"
                title="删除线 (Ctrl+Shift+X)"
                aria-label="浮动删除线"
                onClick={() => handleFloatingFormat("strikethrough")}
              >
                <Strikethrough size={13} />
              </button>
              <button
                type="button"
                className="ambra-sel-btn"
                title="高亮 (Ctrl+Shift+H)"
                aria-label="浮动高亮"
                onClick={() => handleFloatingFormat("highlight")}
              >
                <Highlighter size={13} />
              </button>
              <button
                type="button"
                className="ambra-sel-btn"
                title="行内代码 (Ctrl+E)"
                aria-label="浮动行内代码"
                onClick={() => handleFloatingFormat("inline-code")}
              >
                <Code size={13} />
              </button>
              <button
                type="button"
                className="ambra-sel-btn"
                title="超链接 (Ctrl+K)"
                aria-label="浮动超链接"
                onClick={() => handleFloatingFormat("link")}
              >
                <Link size={13} />
              </button>
              <button
                type="button"
                className="ambra-sel-btn"
                title="双向链接 [[]]"
                aria-label="浮动双链"
                onClick={() => handleFloatingFormat("wikilink")}
              >
                <Link2 size={13} />
              </button>
            </div>
          )}
          <div
            ref={hostRef}
            className="ambra-editor-cm-host"
            data-testid="ambra-cm-host"
          />
        </>
      )}
    </div>
  );
  },
);

MarkdownEditor.displayName = "MarkdownEditor";
