import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { type Extension, Prec } from "@codemirror/state";
import { type EditorView, keymap } from "@codemirror/view";
import { applyMarkdownFormat } from "./markdownFormatting";

/**
 * Obsidian-style Enter continuation for task lists, unordered lists, ordered lists, and blockquotes.
 * Pressing Enter on an empty list/quote marker cleanly exits the list instead of repeating forever.
 */
function handleSmartEnter(view: EditorView): boolean {
  const { main } = view.state.selection;
  if (!main.empty) return false;

  const line = view.state.doc.lineAt(main.from);
  // Only activate when cursor is at or after the marker prefix
  const beforeCursor = line.text.slice(0, main.from - line.from);
  const afterCursor = line.text.slice(main.from - line.from);

  // 1. Task list: `  - [ ] text` or `  - [x] text`
  const taskMatch = line.text.match(/^(\s*)([-*+])\s+\[([ xX])\]\s(.*)$/);
  if (taskMatch) {
    const [, indent, bullet, , content] = taskMatch;
    if (content.trim().length === 0 && afterCursor.trim().length === 0) {
      view.dispatch({
        changes: { from: line.from, to: line.to, insert: "" },
        selection: { anchor: line.from },
      });
      return true;
    }
    const prefix = `${indent}${bullet} [ ] `;
    if (beforeCursor.length >= prefix.length) {
      view.dispatch({
        changes: { from: main.from, to: main.to, insert: `\n${prefix}` },
        selection: { anchor: main.from + 1 + prefix.length },
      });
      return true;
    }
  }

  // 2. Ordered list: `  1. text`
  const orderedMatch = line.text.match(/^(\s*)(\d+)([.)])\s(.*)$/);
  if (orderedMatch) {
    const [, indent, numStr, delim, content] = orderedMatch;
    if (content.trim().length === 0 && afterCursor.trim().length === 0) {
      view.dispatch({
        changes: { from: line.from, to: line.to, insert: "" },
        selection: { anchor: line.from },
      });
      return true;
    }
    const nextNum = Number(numStr) + 1;
    const prefix = `${indent}${nextNum}${delim} `;
    if (beforeCursor.length >= indent.length + numStr.length + 2) {
      view.dispatch({
        changes: { from: main.from, to: main.to, insert: `\n${prefix}` },
        selection: { anchor: main.from + 1 + prefix.length },
      });
      return true;
    }
  }

  // 3. Unordered list: `  - text`, `* text`, `+ text`
  const bulletMatch = line.text.match(/^(\s*)([-*+])\s(.*)$/);
  if (bulletMatch) {
    const [, indent, bullet, content] = bulletMatch;
    if (content.trim().length === 0 && afterCursor.trim().length === 0) {
      view.dispatch({
        changes: { from: line.from, to: line.to, insert: "" },
        selection: { anchor: line.from },
      });
      return true;
    }
    const prefix = `${indent}${bullet} `;
    if (beforeCursor.length >= prefix.length) {
      view.dispatch({
        changes: { from: main.from, to: main.to, insert: `\n${prefix}` },
        selection: { anchor: main.from + 1 + prefix.length },
      });
      return true;
    }
  }

  // 4. Blockquote: `> text`
  const quoteMatch = line.text.match(/^(\s*>+\s?)(.*)$/);
  if (quoteMatch) {
    const [, marker, content] = quoteMatch;
    if (content.trim().length === 0 && afterCursor.trim().length === 0) {
      view.dispatch({
        changes: { from: line.from, to: line.to, insert: "" },
        selection: { anchor: line.from },
      });
      return true;
    }
    if (beforeCursor.length >= marker.length) {
      const nextMarker = marker.endsWith(" ") ? marker : `${marker} `;
      view.dispatch({
        changes: { from: main.from, to: main.to, insert: `\n${nextMarker}` },
        selection: { anchor: main.from + 1 + nextMarker.length },
      });
      return true;
    }
  }

  return false;
}

/**
 * Smart Tab / Shift-Tab indentation for Markdown lists (2-space indent/outdent).
 */
function handleListIndent(view: EditorView, outdent: boolean): boolean {
  const { main } = view.state.selection;
  const line = view.state.doc.lineAt(main.from);
  const isListLine = /^\s*(?:[-*+]|\d+[.)])\s/.test(line.text);
  if (!isListLine) return false;

  if (outdent) {
    const leadingSpaces = line.text.match(/^ {1,2}/)?.[0] ?? (line.text.startsWith("\t") ? "\t" : "");
    if (!leadingSpaces) return true;
    view.dispatch({
      changes: { from: line.from, to: line.from + leadingSpaces.length, insert: "" },
      selection: {
        anchor: Math.max(line.from, main.anchor - leadingSpaces.length),
        head: Math.max(line.from, main.head - leadingSpaces.length),
      },
    });
    return true;
  }

  view.dispatch({
    changes: { from: line.from, to: line.from, insert: "  " },
    selection: {
      anchor: main.anchor + 2,
      head: main.head + 2,
    },
  });
  return true;
}

/**
 * Bundles Obsidian-like editing ergonomics:
 * - Auto-closing brackets/quotes/backticks
 * - Smart Enter list/task/quote continuation & exit
 * - Smart Tab/Shift-Tab list indent/outdent
 * - Native Markdown formatting shortcuts (Ctrl/Cmd+B/I/E/K/L, Shift+X, Shift+H)
 */
export function createSmartEditingExtensions(): Extension[] {
  return [
    closeBrackets(),
    Prec.high(
      keymap.of([
        {
          key: "Enter",
          run: handleSmartEnter,
        },
        {
          key: "Tab",
          run: (view) => handleListIndent(view, false),
        },
        {
          key: "Shift-Tab",
          run: (view) => handleListIndent(view, true),
        },
        {
          key: "Mod-b",
          preventDefault: true,
          run: (view) => {
            applyMarkdownFormat(view, "bold");
            return true;
          },
        },
        {
          key: "Mod-i",
          preventDefault: true,
          run: (view) => {
            applyMarkdownFormat(view, "italic");
            return true;
          },
        },
        {
          key: "Mod-e",
          preventDefault: true,
          run: (view) => {
            applyMarkdownFormat(view, "inline-code");
            return true;
          },
        },
        {
          key: "Mod-Shift-x",
          preventDefault: true,
          run: (view) => {
            applyMarkdownFormat(view, "strikethrough");
            return true;
          },
        },
        {
          key: "Mod-Shift-h",
          preventDefault: true,
          run: (view) => {
            applyMarkdownFormat(view, "highlight");
            return true;
          },
        },
        {
          key: "Mod-k",
          preventDefault: true,
          run: (view) => {
            applyMarkdownFormat(view, "link");
            return true;
          },
        },
        {
          key: "Mod-l",
          preventDefault: true,
          run: (view) => {
            applyMarkdownFormat(view, "todo");
            return true;
          },
        },
        ...closeBracketsKeymap,
      ]),
    ),
  ];
}
