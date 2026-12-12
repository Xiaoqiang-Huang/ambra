import type { EditorView } from "@codemirror/view";

export type MarkdownFormatAction =
  | "h1"
  | "h2"
  | "h3"
  | "bold"
  | "italic"
  | "highlight"
  | "inline-code"
  | "code-block"
  | "todo"
  | "quote"
  | "callout"
  | "wikilink"
  | "table"
  | "divider";

function wrapSelection(
  view: EditorView,
  prefix: string,
  suffix: string,
  placeholder: string,
): void {
  const { from, to } = view.state.selection.main;
  const selected = view.state.sliceDoc(from, to);
  const body = selected || placeholder;
  const insert = `${prefix}${body}${suffix}`;
  view.dispatch({
    changes: { from, to, insert },
    selection: {
      anchor: from + prefix.length,
      head: from + prefix.length + body.length,
    },
  });
  view.focus();
}

function toggleLinePrefix(view: EditorView, prefix: string): void {
  const { from } = view.state.selection.main;
  const line = view.state.doc.lineAt(from);
  const strippedHeading = line.text.replace(/^\s{0,3}(?:#{1,6}\s+|-\s+\[[ xX]\]\s+|>\s+)/, "");
  const alreadyHas = line.text.startsWith(prefix);
  const nextLine = alreadyHas ? strippedHeading : `${prefix}${strippedHeading}`;
  view.dispatch({
    changes: { from: line.from, to: line.to, insert: nextLine },
    selection: { anchor: line.from + nextLine.length },
  });
  view.focus();
}

function insertBlockAtLine(
  view: EditorView,
  block: string,
  cursorBackOffset = 0,
): void {
  const { from, to } = view.state.selection.main;
  const line = view.state.doc.lineAt(from);
  const needsLeadingNewline = line.text.trim().length > 0;
  const prefix = needsLeadingNewline ? "\n" : "";
  const insert = `${prefix}${block}`;
  const insertPos = needsLeadingNewline ? line.to : from;
  const replaceTo = needsLeadingNewline ? line.to : to;
  view.dispatch({
    changes: { from: insertPos, to: replaceTo, insert },
    selection: { anchor: insertPos + insert.length - cursorBackOffset },
  });
  view.focus();
}

/**
 * Applies a rich Markdown formatting action directly to a CodeMirror 6 EditorView.
 */
export function applyMarkdownFormat(
  view: EditorView,
  action: MarkdownFormatAction,
): void {
  switch (action) {
    case "h1":
      toggleLinePrefix(view, "# ");
      break;
    case "h2":
      toggleLinePrefix(view, "## ");
      break;
    case "h3":
      toggleLinePrefix(view, "### ");
      break;
    case "bold":
      wrapSelection(view, "**", "**", "加粗文本");
      break;
    case "italic":
      wrapSelection(view, "*", "*", "斜体文本");
      break;
    case "highlight":
      wrapSelection(view, "==", "==", "高亮重点");
      break;
    case "inline-code":
      wrapSelection(view, "`", "`", "code");
      break;
    case "wikilink":
      wrapSelection(view, "[[", "]]", "笔记标题");
      break;
    case "todo":
      toggleLinePrefix(view, "- [ ] ");
      break;
    case "quote":
      toggleLinePrefix(view, "> ");
      break;
    case "callout":
      insertBlockAtLine(view, "> [!NOTE] 要点记录\n> ");
      break;
    case "code-block":
      insertBlockAtLine(view, "```\n\n```", 4);
      break;
    case "table":
      insertBlockAtLine(
        view,
        "| 列 1 | 列 2 | 列 3 |\n| :--- | :--- | :--- |\n| 内容 | 内容 | 内容 |",
      );
      break;
    case "divider":
      insertBlockAtLine(view, "---\n");
      break;
  }
}
