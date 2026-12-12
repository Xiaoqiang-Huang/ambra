import type {
  Completion,
  CompletionContext,
  CompletionResult,
} from "@codemirror/autocomplete";
import type { Extension, Range } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import {
  pathStem,
  resolveWikilinkInPaths,
  stripMdExtension,
} from "../stores/editorStore";
import { selectionTouchesLine } from "./livePreviewPlugin";

export interface WikilinkMatch {
  from: number;
  to: number;
  raw: string;
  target: string;
  heading: string | null;
  alias: string | null;
  targetAndHeading: string;
  pipeOffset: number | null;
}

function findCodeRanges(text: string): Array<{ from: number; to: number }> {
  const ranges: Array<{ from: number; to: number }> = [];
  const lines = text.split("\n");
  let offset = 0;
  let fence: { marker: string; len: number; start: number } | null = null;

  for (const rawLine of lines) {
    const lineStart = offset;
    const lineEnd = offset + rawLine.length + 1;
    offset = lineEnd;

    const trimmed = rawLine.replace(/\r$/, "").trimStart();
    const fenceMatch = trimmed.match(/^(`{3,}|~{3,})(.*)$/);
    if (fenceMatch) {
      const marker = fenceMatch[1][0];
      const len = fenceMatch[1].length;
      if (!fence) {
        if (marker === "~" || !fenceMatch[2].includes("`")) {
          fence = { marker, len, start: lineStart };
        }
      } else if (
        fence.marker === marker &&
        len >= fence.len &&
        fenceMatch[2].trim() === ""
      ) {
        ranges.push({ from: fence.start, to: Math.min(text.length, lineEnd) });
        fence = null;
      }
    }
  }

  if (fence) {
    ranges.push({ from: fence.start, to: text.length });
  }

  const inlineRegex = /`+[^`\n]+`+/g;
  let m: RegExpExecArray | null;
  while ((m = inlineRegex.exec(text)) !== null) {
    const mFrom = m.index;
    const mTo = mFrom + m[0].length;
    if (!ranges.some((r) => mFrom >= r.from && mTo <= r.to)) {
      ranges.push({ from: mFrom, to: mTo });
    }
  }

  return ranges;
}

export function parseWikilinks(text: string): WikilinkMatch[] {
  const codeRanges = findCodeRanges(text);
  const matches: WikilinkMatch[] = [];
  const regex = /\[\[([^\]\n]+)\]\]/g;

  let m: RegExpExecArray | null;
  while ((m = regex.exec(text)) !== null) {
    const from = m.index;
    const to = from + m[0].length;

    // Skip image/note embeds ![[...]] and escaped \[[...]]
    if (from > 0 && (text[from - 1] === "!" || text[from - 1] === "\\")) {
      continue;
    }

    if (codeRanges.some((r) => from < r.to && to > r.from)) {
      continue;
    }

    const inner = m[1];
    if (!inner.trim()) continue;

    const pipeIdx = inner.indexOf("|");
    const targetAndHeading = (
      pipeIdx >= 0 ? inner.slice(0, pipeIdx) : inner
    ).trim();
    const aliasRaw = pipeIdx >= 0 ? inner.slice(pipeIdx + 1).trim() : "";
    const alias = aliasRaw.length > 0 ? aliasRaw : null;

    if (!targetAndHeading) continue;

    const hashIdx = targetAndHeading.indexOf("#");
    const target = (
      hashIdx >= 0 ? targetAndHeading.slice(0, hashIdx) : targetAndHeading
    ).trim();
    const heading =
      hashIdx >= 0 ? targetAndHeading.slice(hashIdx + 1).trim() || null : null;

    matches.push({
      from,
      to,
      raw: m[0],
      target,
      heading,
      alias,
      targetAndHeading,
      pipeOffset: pipeIdx >= 0 ? from + 2 + pipeIdx : null,
    });
  }

  return matches;
}

export function createWikilinkCompletionSource(
  getAllNotePaths: () => string[],
): (context: CompletionContext) => CompletionResult | null {
  return (context: CompletionContext) => {
    const before = context.matchBefore(/\[\[[^\]|\n]*$/);
    if (!before) return null;

    const notePaths = getAllNotePaths();
    if (notePaths.length === 0) return null;

    const stemCounts = new Map<string, number>();
    for (const path of notePaths) {
      const stem = pathStem(path).toLowerCase();
      stemCounts.set(stem, (stemCounts.get(stem) ?? 0) + 1);
    }

    const alreadyClosed =
      context.state.sliceDoc(context.pos, context.pos + 2) === "]]";

    const options: Completion[] = notePaths.map((notePath) => {
      const stem = pathStem(notePath);
      const isUniqueStem = (stemCounts.get(stem.toLowerCase()) ?? 0) === 1;
      const insertBase = isUniqueStem ? stem : stripMdExtension(notePath);

      return {
        label: stem,
        detail: notePath,
        type: "text",
        apply: (view, _completion, from, to) => {
          const replaceTo = alreadyClosed ? to + 2 : to;
          const insertText = `${insertBase}]]`;
          view.dispatch({
            changes: { from, to: replaceTo, insert: insertText },
            selection: { anchor: from + insertText.length },
          });
        },
      };
    });

    return {
      from: before.from + 2,
      options,
      validFor: /^[^\]|\n]*$/,
    };
  };
}

export interface WikilinkExtensionOptions {
  getAllNotePaths: () => string[];
  onOpenWikilink?: (target: string) => void;
  livePreview?: boolean;
}

function buildWikilinkDecorations(
  view: EditorView,
  getAllNotePaths: () => string[],
  livePreview: boolean,
): DecorationSet {
  const { state } = view;
  const docText = state.doc.toString();
  const matches = parseWikilinks(docText);
  if (matches.length === 0) return Decoration.none;

  const allPaths = getAllNotePaths();
  const decorations: Range<Decoration>[] = [];

  for (const match of matches) {
    const isVisible = view.visibleRanges.some(
      (r) => match.from <= r.to && match.to >= r.from,
    );
    if (!isVisible) continue;

    const resolved = resolveWikilinkInPaths(match.targetAndHeading, allPaths);
    const className = resolved
      ? "cm-ambra-wikilink"
      : "cm-ambra-wikilink cm-ambra-wikilink-ghost";

    decorations.push(
      Decoration.mark({
        class: className,
        attributes: {
          "data-wikilink-target": match.targetAndHeading,
          role: "link",
          title: resolved
            ? `打开 ${resolved}`
            : `点击创建笔记 ${match.target}`,
        },
      }).range(match.from, match.to),
    );

    if (livePreview && !selectionTouchesLine(state, match.from, match.to)) {
      if (match.pipeOffset !== null) {
        decorations.push(
          Decoration.replace({}).range(match.from, match.pipeOffset + 1),
        );
      } else {
        decorations.push(
          Decoration.replace({}).range(match.from, match.from + 2),
        );
      }
      decorations.push(
        Decoration.replace({}).range(match.to - 2, match.to),
      );
    }
  }

  return Decoration.set(decorations, true);
}

export function createWikilinkExtension(
  options: WikilinkExtensionOptions,
): Extension {
  const { getAllNotePaths, onOpenWikilink, livePreview = true } = options;

  const plugin = ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;

      constructor(view: EditorView) {
        this.decorations = buildWikilinkDecorations(
          view,
          getAllNotePaths,
          livePreview,
        );
      }

      update(update: ViewUpdate) {
        if (
          update.docChanged ||
          update.viewportChanged ||
          update.selectionSet
        ) {
          this.decorations = buildWikilinkDecorations(
            update.view,
            getAllNotePaths,
            livePreview,
          );
        }
      }
    },
    {
      decorations: (p) => p.decorations,
    },
  );

  const clickHandler = EditorView.domEventHandlers({
    click(event) {
      if (!onOpenWikilink) return false;
      const targetEl = (event.target as HTMLElement | null)?.closest(
        "[data-wikilink-target]",
      );
      if (!targetEl) return false;

      const target = targetEl.getAttribute("data-wikilink-target");
      if (!target) return false;

      event.preventDefault();
      onOpenWikilink(target);
      return true;
    },
  });

  return [plugin, clickHandler];
}
