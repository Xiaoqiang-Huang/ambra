import type { Extension, Range } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { selectionTouchesLine } from "./livePreviewPlugin";

export interface TaskCheckboxMatch {
  lineNumber: number;
  lineFrom: number;
  lineTo: number;
  bracketFrom: number;
  bracketTo: number;
  charPos: number;
  checked: boolean;
}

const TASK_LINE_REGEX = /^(\s*(?:[-*+]|\d+[.)])\s+\[)([ xX])(\])(?=\s|$)/;

export function findTaskCheckboxesInLine(
  lineFrom: number,
  lineTo: number,
  lineNumber: number,
  lineText: string,
): TaskCheckboxMatch | null {
  const match = lineText.match(TASK_LINE_REGEX);
  if (!match) return null;

  const bracketFrom = lineFrom + match[1].length - 1;
  const charPos = bracketFrom + 1;
  const bracketTo = bracketFrom + 3;
  const checked = match[2] === "x" || match[2] === "X";

  return {
    lineNumber,
    lineFrom,
    lineTo,
    bracketFrom,
    bracketTo,
    charPos,
    checked,
  };
}

class TaskCheckboxWidget extends WidgetType {
  constructor(
    readonly checked: boolean,
    readonly charPos: number,
  ) {
    super();
  }

  eq(other: TaskCheckboxWidget): boolean {
    return this.checked === other.checked && this.charPos === other.charPos;
  }

  toDOM(view: EditorView): HTMLElement {
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = this.checked;
    input.className = "cm-ambra-task-checkbox";
    input.setAttribute("aria-label", "切换任务完成状态");
    input.setAttribute("data-task-pos", String(this.charPos));

    input.addEventListener("mousedown", (event) => {
      event.preventDefault();
    });

    input.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      const nextChar = this.checked ? " " : "x";
      view.dispatch({
        changes: {
          from: this.charPos,
          to: this.charPos + 1,
          insert: nextChar,
        },
      });
    });

    return input;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

function buildTaskDecorations(view: EditorView): DecorationSet {
  const { state } = view;
  const decorations: Range<Decoration>[] = [];
  const seenLines = new Set<number>();

  for (const { from, to } of view.visibleRanges) {
    const startLine = state.doc.lineAt(from).number;
    const endLine = state.doc.lineAt(to).number;
    for (let ln = startLine; ln <= endLine; ln += 1) {
      if (seenLines.has(ln)) continue;
      seenLines.add(ln);

      const line = state.doc.line(ln);
      if (selectionTouchesLine(state, line.from, line.to)) {
        continue;
      }

      const task = findTaskCheckboxesInLine(
        line.from,
        line.to,
        ln,
        line.text,
      );
      if (!task) continue;

      decorations.push(
        Decoration.replace({
          widget: new TaskCheckboxWidget(task.checked, task.charPos),
        }).range(task.bracketFrom, task.bracketTo),
      );
    }
  }

  return Decoration.set(decorations, true);
}

export const taskCheckboxExtension: Extension = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = buildTaskDecorations(view);
    }

    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        update.selectionSet
      ) {
        this.decorations = buildTaskDecorations(update.view);
      }
    }
  },
  {
    decorations: (plugin) => plugin.decorations,
  },
);
