import {
  type EditorState,
  type Range,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  WidgetType,
} from "@codemirror/view";
import { findFrontmatterSpan } from "./frontmatterFoldExtension";
import { selectionTouchesLine } from "./livePreviewPlugin";

export type TableAlign = "left" | "center" | "right";

export interface ParsedMarkdownTable {
  startLine: number; // 0-based index into lines[]
  endLine: number;   // 0-based inclusive
  headers: string[];
  alignments: TableAlign[];
  rows: string[][];
}

function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|")) trimmed = trimmed.slice(0, -1);
  return trimmed.split(/(?<!\\)\|/).map((c) => c.replace(/\\\|/g, "|").trim());
}

function parseSeparatorRow(line: string): TableAlign[] | null {
  if (!line.includes("|")) return null;
  const cells = splitTableRow(line);
  if (cells.length === 0) return null;
  const alignments: TableAlign[] = [];
  for (const raw of cells) {
    const cell = raw.trim();
    if (!/^:?-{3,}:?$/.test(cell)) {
      return null;
    }
    if (cell.startsWith(":") && cell.endsWith(":")) {
      alignments.push("center");
    } else if (cell.endsWith(":")) {
      alignments.push("right");
    } else {
      alignments.push("left");
    }
  }
  return alignments;
}

/**
 * Parses a GFM pipe table starting at 0-based `startIdx` inside `lines`.
 */
export function parseMarkdownTable(
  lines: string[],
  startIdx: number,
): ParsedMarkdownTable | null {
  if (startIdx + 1 >= lines.length) return null;
  const headerLine = lines[startIdx];
  const sepLine = lines[startIdx + 1];
  if (!headerLine.includes("|") || !sepLine.includes("|")) return null;

  const alignments = parseSeparatorRow(sepLine);
  if (!alignments) return null;

  const headers = splitTableRow(headerLine);
  if (headers.length === 0 || headers.length !== alignments.length) {
    return null;
  }

  const rows: string[][] = [];
  let endLine = startIdx + 1;
  for (let i = startIdx + 2; i < lines.length; i += 1) {
    const candidate = lines[i];
    if (!candidate.trim() || !candidate.includes("|")) break;
    if (candidate.trimStart().startsWith("```")) break;
    const cells = splitTableRow(candidate);
    const normalized = Array.from({ length: headers.length }, (_, idx) => cells[idx] ?? "");
    rows.push(normalized);
    endLine = i;
  }

  return {
    startLine: startIdx,
    endLine,
    headers,
    alignments,
    rows,
  };
}

function appendFormattedCellText(container: HTMLElement, text: string) {
  const tokenRegex =
    /(`[^`\n]+`|==[^=\n]+==|~~[^~\n]+~~|\*\*[^*\n]+\*\*|\*[^*\n]+\*)/g;
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = tokenRegex.exec(text)) !== null) {
    if (match.index > last) {
      container.appendChild(document.createTextNode(text.slice(last, match.index)));
    }
    const tok = match[0];
    if (tok.startsWith("`")) {
      const el = document.createElement("code");
      el.className = "cm-ambra-inline-code";
      el.textContent = tok.slice(1, -1);
      container.appendChild(el);
    } else if (tok.startsWith("==")) {
      const el = document.createElement("mark");
      el.className = "cm-ambra-highlight";
      el.textContent = tok.slice(2, -2);
      container.appendChild(el);
    } else if (tok.startsWith("~~")) {
      const el = document.createElement("del");
      el.className = "cm-ambra-strike";
      el.textContent = tok.slice(2, -2);
      container.appendChild(el);
    } else if (tok.startsWith("**")) {
      const el = document.createElement("strong");
      el.textContent = tok.slice(2, -2);
      container.appendChild(el);
    } else if (tok.startsWith("*")) {
      const el = document.createElement("em");
      el.textContent = tok.slice(1, -1);
      container.appendChild(el);
    }
    last = match.index + tok.length;
  }
  if (last < text.length) {
    container.appendChild(document.createTextNode(text.slice(last)));
  }
}

class MarkdownTableWidget extends WidgetType {
  constructor(
    private readonly table: ParsedMarkdownTable,
    private readonly rowLineStarts: number[],
    private readonly fingerprint: string,
  ) {
    super();
  }

  eq(other: MarkdownTableWidget): boolean {
    return (
      other.fingerprint === this.fingerprint &&
      other.rowLineStarts[0] === this.rowLineStarts[0]
    );
  }

  toDOM(view: EditorView): HTMLElement {
    const wrapper = document.createElement("div");
    wrapper.className = "cm-ambra-table-widget";
    wrapper.setAttribute("data-testid", "cm-table-preview");

    const tableEl = document.createElement("table");
    tableEl.className = "ambra-md-table";

    const thead = document.createElement("thead");
    const headTr = document.createElement("tr");
    this.table.headers.forEach((cell, idx) => {
      const th = document.createElement("th");
      th.style.textAlign = this.table.alignments[idx] ?? "left";
      appendFormattedCellText(th, cell);
      th.addEventListener("mousedown", (e) => {
        e.preventDefault();
        view.dispatch({ selection: { anchor: this.rowLineStarts[0] ?? 0 } });
        view.focus();
      });
      headTr.appendChild(th);
    });
    thead.appendChild(headTr);
    tableEl.appendChild(thead);

    const tbody = document.createElement("tbody");
    this.table.rows.forEach((row, rIdx) => {
      const tr = document.createElement("tr");
      const targetPos =
        this.rowLineStarts[rIdx + 2] ?? this.rowLineStarts[0] ?? 0;
      row.forEach((cell, cIdx) => {
        const td = document.createElement("td");
        td.style.textAlign = this.table.alignments[cIdx] ?? "left";
        appendFormattedCellText(td, cell);
        td.addEventListener("mousedown", (e) => {
          e.preventDefault();
          view.dispatch({ selection: { anchor: targetPos } });
          view.focus();
        });
        tr.appendChild(td);
      });
      tbody.appendChild(tr);
    });
    tableEl.appendChild(tbody);
    wrapper.appendChild(tableEl);
    return wrapper;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

function buildTableDecorations(state: EditorState): DecorationSet {
  const lineCount = state.doc.lines;
  const lines: string[] = [];
  for (let i = 1; i <= lineCount; i += 1) {
    lines.push(state.doc.line(i).text);
  }

  const fm = findFrontmatterSpan(state.doc);
  const fmEndIdx = fm ? fm.endLine : 0; // 1-based endLine -> 0-based next line index

  const decorations: Range<Decoration>[] = [];
  let inCodeFence = false;
  let i = fmEndIdx;

  while (i < lines.length) {
    const line = lines[i];
    if (line.trimStart().startsWith("```") || line.trimStart().startsWith("~~~")) {
      inCodeFence = !inCodeFence;
      i += 1;
      continue;
    }
    if (inCodeFence) {
      i += 1;
      continue;
    }

    const parsed = parseMarkdownTable(lines, i);
    if (!parsed) {
      i += 1;
      continue;
    }

    const firstLine = state.doc.line(parsed.startLine + 1);
    const lastLine = state.doc.line(parsed.endLine + 1);
    if (!selectionTouchesLine(state, firstLine.from, lastLine.to)) {
      const rowStarts: number[] = [];
      for (let ln = parsed.startLine + 1; ln <= parsed.endLine + 1; ln += 1) {
        rowStarts.push(state.doc.line(ln).from);
      }
      const fp = state.doc.sliceString(firstLine.from, lastLine.to);
      decorations.push(
        Decoration.replace({
          widget: new MarkdownTableWidget(parsed, rowStarts, fp),
          block: true,
        }).range(firstLine.from, lastLine.to),
      );
    }
    i = parsed.endLine + 1;
  }

  return Decoration.set(decorations, true);
}

/**
 * StateField-based multi-line GFM table Live Preview widget for CodeMirror 6.
 */
export const tablePreviewExtension = StateField.define<DecorationSet>({
  create(state) {
    return buildTableDecorations(state);
  },
  update(prev, tr) {
    if (tr.docChanged || tr.selection) {
      return buildTableDecorations(tr.state);
    }
    return prev;
  },
  provide: (field) => EditorView.decorations.from(field),
});
