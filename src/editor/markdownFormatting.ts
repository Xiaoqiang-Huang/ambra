import type { EditorView } from "@codemirror/view";

export type MarkdownFormatAction =
  | "h1"
  | "h2"
  | "h3"
  | "bold"
  | "italic"
  | "strikethrough"
  | "highlight"
  | "inline-code"
  | "link"
  | "math"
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

  // Toggle unwrap if the surrounding text already has the exact prefix/suffix
  const beforeStart = Math.max(0, from - prefix.length);
  const afterEnd = Math.min(view.state.doc.length, to + suffix.length);
  const surroundingBefore = view.state.sliceDoc(beforeStart, from);
  const surroundingAfter = view.state.sliceDoc(to, afterEnd);

  if (
    selected.length > 0 &&
    surroundingBefore === prefix &&
    surroundingAfter === suffix
  ) {
    view.dispatch({
      changes: { from: beforeStart, to: afterEnd, insert: selected },
      selection: {
        anchor: beforeStart,
        head: beforeStart + selected.length,
      },
    });
    view.focus();
    return;
  }

  // Toggle unwrap if the selection itself starts/ends with prefix/suffix
  if (
    selected.length >= prefix.length + suffix.length &&
    selected.startsWith(prefix) &&
    selected.endsWith(suffix)
  ) {
    const inner = selected.slice(prefix.length, selected.length - suffix.length);
    view.dispatch({
      changes: { from, to, insert: inner },
      selection: {
        anchor: from,
        head: from + inner.length,
      },
    });
    view.focus();
    return;
  }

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
    case "strikethrough":
      wrapSelection(view, "~~", "~~", "删除线");
      break;
    case "highlight":
      wrapSelection(view, "==", "==", "高亮重点");
      break;
    case "inline-code":
      wrapSelection(view, "`", "`", "code");
      break;
    case "link": {
      const { from, to } = view.state.selection.main;
      const selected = view.state.sliceDoc(from, to) || "链接文字";
      const insert = `[${selected}](https://)`;
      view.dispatch({
        changes: { from, to, insert },
        selection: {
          anchor: from + selected.length + 3,
          head: from + insert.length - 1,
        },
      });
      view.focus();
      break;
    }
    case "math":
      wrapSelection(view, "$", "$", "E = mc^2");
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
