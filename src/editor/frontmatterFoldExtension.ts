import { StateField, type Text } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  WidgetType,
} from "@codemirror/view";
import { selectionTouchesLine } from "./livePreviewPlugin";

export interface FrontmatterSpan {
  from: number;
  to: number;
  endLine: number;
  propertyCount: number;
  summary: string;
}

export function findFrontmatterSpan(doc: Text): FrontmatterSpan | null {
  if (doc.lines < 3) return null;
  const firstLine = doc.line(1);
  if (firstLine.text.trim() !== "---") return null;

  let closingLineNum = -1;
  let propertyCount = 0;

  for (let ln = 2; ln <= doc.lines; ln += 1) {
    const lineText = doc.line(ln).text;
    const trimmed = lineText.trim();
    if (trimmed === "---" || trimmed === "...") {
      closingLineNum = ln;
      break;
    }
    if (/^[a-zA-Z0-9_-]+\s*:/.test(trimmed)) {
      propertyCount += 1;
    }
  }

  if (closingLineNum === -1) return null;
  const endLine = doc.line(closingLineNum);
  const summary =
    propertyCount === 1
      ? "Frontmatter · 1 property"
      : `Frontmatter · ${propertyCount} properties`;

  return {
    from: 0,
    to: endLine.to,
    endLine: closingLineNum,
    propertyCount,
    summary,
  };
}

class FrontmatterPillWidget extends WidgetType {
  constructor(
    readonly propertyCount: number,
    readonly summary: string,
  ) {
    super();
  }

  eq(other: FrontmatterPillWidget): boolean {
    return (
      this.propertyCount === other.propertyCount &&
      this.summary === other.summary
    );
  }

  toDOM(view: EditorView): HTMLElement {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "cm-ambra-frontmatter-pill";
    btn.setAttribute("data-testid", "frontmatter-pill");
    btn.setAttribute("aria-label", `展开 YAML 属性 (${this.summary})`);
    btn.textContent = this.summary;

    btn.addEventListener("mousedown", (event) => {
      event.preventDefault();
    });

    btn.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      view.dispatch({
        selection: { anchor: 0 },
        scrollIntoView: true,
      });
      view.focus();
    });

    return btn;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

function computeFrontmatterDecorations(state: EditorView["state"]): DecorationSet {
  const span = findFrontmatterSpan(state.doc);
  if (!span) return Decoration.none;

  if (selectionTouchesLine(state, span.from, span.to)) {
    return Decoration.none;
  }

  return Decoration.set([
    Decoration.replace({
      widget: new FrontmatterPillWidget(span.propertyCount, span.summary),
      block: true,
    }).range(span.from, span.to),
  ]);
}

export const frontmatterFoldExtension = StateField.define<DecorationSet>({
  create(state) {
    return computeFrontmatterDecorations(state);
  },
  update(value, tr) {
    if (tr.docChanged || tr.selection) {
      return computeFrontmatterDecorations(tr.state);
    }
    return value;
  },
  provide: (field) => EditorView.decorations.from(field),
});
