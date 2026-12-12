import { syntaxTree } from "@codemirror/language";
import type { EditorState, Range } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import { findFrontmatterSpan } from "./frontmatterFoldExtension";

export function selectionTouchesLine(
  state: EditorState,
  from: number,
  to: number,
): boolean {
  const safeFrom = Math.max(0, Math.min(from, state.doc.length));
  const safeTo = Math.max(safeFrom, Math.min(to, state.doc.length));
  const startLine = state.doc.lineAt(safeFrom).number;
  const endLine = state.doc.lineAt(safeTo).number;

  for (const range of state.selection.ranges) {
    const rFrom = Math.max(0, Math.min(range.from, state.doc.length));
    const rTo = Math.max(rFrom, Math.min(range.to, state.doc.length));
    const rStart = state.doc.lineAt(rFrom).number;
    const rEnd = state.doc.lineAt(rTo).number;
    if (rStart <= endLine && rEnd >= startLine) {
      return true;
    }
  }
  return false;
}

const HEADING_CLASS_MAP: Record<string, string> = {
  ATXHeading1: "cm-ambra-h1",
  ATXHeading2: "cm-ambra-h2",
  ATXHeading3: "cm-ambra-h3",
  ATXHeading4: "cm-ambra-h4",
  ATXHeading5: "cm-ambra-h5",
  ATXHeading6: "cm-ambra-h6",
  SetextHeading1: "cm-ambra-h1",
  SetextHeading2: "cm-ambra-h2",
};

function addRangeOnce(
  decorations: Range<Decoration>[],
  replacedKeys: Set<string>,
  from: number,
  to: number,
  deco: Decoration,
  isReplace = false,
) {
  if (from > to) return;
  if (isReplace) {
    if (from === to) return;
    const key = `${from}:${to}`;
    if (replacedKeys.has(key)) return;
    replacedKeys.add(key);
  }
  decorations.push(deco.range(from, to));
}

export function buildLivePreviewDecorations(view: EditorView): DecorationSet {
  const { state } = view;
  const decorations: Range<Decoration>[] = [];
  const replacedKeys = new Set<string>();
  const codeRanges: Array<{ from: number; to: number }> = [];
  const tree = syntaxTree(state);
  const fmSpan = findFrontmatterSpan(state.doc);

  if (fmSpan && selectionTouchesLine(state, fmSpan.from, fmSpan.to)) {
    for (let ln = 1; ln <= fmSpan.endLine; ln += 1) {
      const lineObj = state.doc.line(ln);
      addRangeOnce(
        decorations,
        replacedKeys,
        lineObj.from,
        lineObj.from,
        Decoration.line({ attributes: { class: "cm-ambra-frontmatter-line" } }),
      );
    }
  }

  for (const { from, to } of view.visibleRanges) {
    tree.iterate({
      from,
      to,
      enter(node) {
        const name = node.name;
        if (name !== "Document" && fmSpan && node.to <= fmSpan.to) {
          return false;
        }

        if (name === "FencedCode" || name === "InlineCode") {
          codeRanges.push({ from: node.from, to: node.to });
        }

        const headingClass = HEADING_CLASS_MAP[name];
        if (headingClass) {
          const line = state.doc.lineAt(node.from);
          addRangeOnce(
            decorations,
            replacedKeys,
            line.from,
            line.from,
            Decoration.line({ attributes: { class: headingClass } }),
          );
          return;
        }

        if (name === "Blockquote") {
          const firstLine = state.doc.lineAt(node.from);
          const match = firstLine.text.match(/^\s*>\s*\[!([a-zA-Z0-9_-]+)\]/);
          if (match) {
            const calloutType = match[1].toLowerCase();
            const endLine = state.doc.lineAt(node.to).number;
            for (let ln = firstLine.number; ln <= endLine; ln += 1) {
              const lineObj = state.doc.line(ln);
              addRangeOnce(
                decorations,
                replacedKeys,
                lineObj.from,
                lineObj.from,
                Decoration.line({
                  attributes: {
                    class: `cm-ambra-callout cm-ambra-callout-${calloutType}`,
                  },
                }),
              );
            }
          }
          return;
        }

        if (name === "StrongEmphasis") {
          addRangeOnce(
            decorations,
            replacedKeys,
            node.from,
            node.to,
            Decoration.mark({ class: "cm-ambra-strong" }),
          );
          return;
        }

        if (name === "Emphasis") {
          addRangeOnce(
            decorations,
            replacedKeys,
            node.from,
            node.to,
            Decoration.mark({ class: "cm-ambra-emphasis" }),
          );
          return;
        }

        if (name === "InlineCode") {
          addRangeOnce(
            decorations,
            replacedKeys,
            node.from,
            node.to,
            Decoration.mark({ class: "cm-ambra-inline-code" }),
          );
          return;
        }

        if (name === "Link") {
          const hasUrl = node.node.getChild("URL") !== null;
          if (hasUrl) {
            addRangeOnce(
              decorations,
              replacedKeys,
              node.from,
              node.to,
              Decoration.mark({ class: "cm-ambra-link" }),
            );
          }
          return;
        }

        if (selectionTouchesLine(state, node.from, node.to)) {
          return;
        }

        if (name === "HeaderMark") {
          const line = state.doc.lineAt(node.from);
          let hideTo = node.to;
          if (
            hideTo < line.to &&
            state.doc.sliceString(hideTo, hideTo + 1) === " "
          ) {
            hideTo += 1;
          }
          addRangeOnce(
            decorations,
            replacedKeys,
            node.from,
            hideTo,
            Decoration.replace({}),
            true,
          );
          return;
        }

        if (name === "EmphasisMark") {
          addRangeOnce(
            decorations,
            replacedKeys,
            node.from,
            node.to,
            Decoration.replace({}),
            true,
          );
          return;
        }

        if (name === "CodeMark" && node.node.parent?.name === "InlineCode") {
          addRangeOnce(
            decorations,
            replacedKeys,
            node.from,
            node.to,
            Decoration.replace({}),
            true,
          );
          return;
        }

        if (name === "LinkMark" || name === "URL") {
          const parent = node.node.parent;
          if (parent?.name === "Link" && parent.getChild("URL") !== null) {
            addRangeOnce(
              decorations,
              replacedKeys,
              node.from,
              node.to,
              Decoration.replace({}),
              true,
            );
          }
        }
      },
    });
  }

  // Highlight ==text== syntax across visible lines outside code spans
  const processedLines = new Set<number>();
  for (const { from, to } of view.visibleRanges) {
    const startLn = state.doc.lineAt(from).number;
    const endLn = state.doc.lineAt(to).number;
    for (let ln = startLn; ln <= endLn; ln += 1) {
      if (processedLines.has(ln)) continue;
      processedLines.add(ln);

      const line = state.doc.line(ln);
      const regex = /==([^=\n]+)==/g;
      let match: RegExpExecArray | null;
      while ((match = regex.exec(line.text)) !== null) {
        const mFrom = line.from + match.index;
        const mTo = mFrom + match[0].length;
        const inCode = codeRanges.some(
          (r) => mFrom < r.to && mTo > r.from,
        );
        if (inCode) continue;

        const innerFrom = mFrom + 2;
        const innerTo = mTo - 2;
        addRangeOnce(
          decorations,
          replacedKeys,
          innerFrom,
          innerTo,
          Decoration.mark({ class: "cm-ambra-highlight" }),
        );

        if (!selectionTouchesLine(state, mFrom, mTo)) {
          addRangeOnce(
            decorations,
            replacedKeys,
            mFrom,
            mFrom + 2,
            Decoration.replace({}),
            true,
          );
          addRangeOnce(
            decorations,
            replacedKeys,
            mTo - 2,
            mTo,
            Decoration.replace({}),
            true,
          );
        }
      }
    }
  }

  return Decoration.set(decorations, true);
}

export const livePreviewPlugin = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = buildLivePreviewDecorations(view);
    }

    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        update.selectionSet
      ) {
        this.decorations = buildLivePreviewDecorations(update.view);
      }
    }
  },
  {
    decorations: (plugin) => plugin.decorations,
  },
);
