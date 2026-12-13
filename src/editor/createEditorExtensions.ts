import { autocompletion } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { searchKeymap } from "@codemirror/search";
import { type Compartment, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import type { EditorViewMode } from "../stores/editorStore";
import { frontmatterFoldExtension } from "./frontmatterFoldExtension";
import {
  createImagePasteHandler,
  type SaveAttachmentFn,
} from "./imagePasteHandler";
import { createImagePreviewExtension } from "./imagePreviewExtension";
import { livePreviewPlugin } from "./livePreviewPlugin";
import {
  createWikilinkCompletionSource,
  createWikilinkExtension,
} from "./wikilinkExtension";
import { createSlashCommandCompletionSource } from "./slashCommandExtension";
import { createSmartEditingExtensions } from "./smartEditingExtension";
import { tablePreviewExtension } from "./tablePreviewExtension";
import { taskCheckboxExtension } from "./taskCheckboxExtension";

const ambraHighlightStyle = HighlightStyle.define([
  { tag: tags.heading, fontWeight: "700" },
  { tag: tags.strong, fontWeight: "680" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: tags.monospace, fontFamily: "var(--lg-font-mono, ui-monospace, SFMono-Regular, Menlo, monospace)" },
  { tag: tags.link, color: "var(--lg-accent, #b86a1e)" },
  { tag: tags.meta, color: "var(--lg-muted, #6e675f)" },
  { tag: [tags.keyword, tags.controlKeyword, tags.operatorKeyword, tags.definitionKeyword], color: "var(--cm-syn-keyword, #8b5cf6)", fontWeight: "550" },
  { tag: [tags.string, tags.special(tags.string)], color: "var(--cm-syn-string, #15803d)" },
  { tag: [tags.number, tags.integer, tags.float, tags.bool, tags.atom], color: "var(--cm-syn-number, #b45309)" },
  { tag: [tags.comment, tags.lineComment, tags.blockComment], color: "var(--cm-syn-comment, #78716c)", fontStyle: "italic" },
  { tag: [tags.function(tags.variableName), tags.function(tags.propertyName)], color: "var(--cm-syn-fn, #2563eb)" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "var(--cm-syn-type, #0d9488)" },
  { tag: [tags.propertyName, tags.attributeName], color: "var(--cm-syn-prop, #0369a1)" },
  { tag: [tags.tagName], color: "var(--cm-syn-tag, #be123c)" },
  { tag: [tags.operator, tags.punctuation], color: "var(--cm-syn-op, #57534e)" },
]);

export function createAmbraTheme(theme: "light" | "dark"): Extension {
  return EditorView.theme(
    {
      "&": {
        backgroundColor: "transparent",
        color: "var(--lg-ink, #181614)",
      },
      ".cm-content": {
        caretColor: "var(--lg-accent, #b86a1e)",
      },
      "&.cm-focused .cm-cursor": {
        borderLeftColor: "var(--lg-accent, #b86a1e)",
      },
      "&.cm-focused .cm-selectionBackground, ::selection": {
        backgroundColor:
          theme === "dark"
            ? "rgba(223, 150, 66, 0.24)"
            : "rgba(184, 106, 30, 0.16)",
      },
      ".cm-gutters": {
        backgroundColor: "transparent",
        color: "var(--lg-muted, #6e675f)",
        border: "none",
      },
    },
    { dark: theme === "dark" },
  );
}

export interface EditorCompartments {
  mode: Compartment;
  theme: Compartment;
  readOnly: Compartment;
}

export interface CreateEditorExtensionsOptions {
  viewMode: Exclude<EditorViewMode, "reading">;
  theme: "light" | "dark";
  getAllNotePaths: () => string[];
  getVaultRootPath?: () => string | null | undefined;
  getDocPath?: () => string | undefined;
  onOpenWikilink?: (target: string) => void;
  getSaveAttachment?: () => SaveAttachmentFn | undefined;
  onSaveShortcut?: () => void;
  readOnly?: boolean;
  compartments?: EditorCompartments;
}

export function createModeExtensions(
  options: Pick<
    CreateEditorExtensionsOptions,
    "viewMode" | "getAllNotePaths" | "getVaultRootPath" | "getDocPath" | "onOpenWikilink"
  >,
): Extension {
  const isLivePreview = options.viewMode === "live-preview";
  const baseWikilink = createWikilinkExtension({
    getAllNotePaths: options.getAllNotePaths,
    onOpenWikilink: options.onOpenWikilink,
    livePreview: isLivePreview,
  });

  if (isLivePreview) {
    return [
      livePreviewPlugin,
      tablePreviewExtension,
      createImagePreviewExtension({
        getVaultRootPath: options.getVaultRootPath,
        getDocPath: options.getDocPath,
      }),
      frontmatterFoldExtension,
      taskCheckboxExtension,
      baseWikilink,
    ];
  }

  return [baseWikilink];
}

export function createEditorExtensions(
  options: CreateEditorExtensionsOptions,
): Extension[] {
  const themeExt = createAmbraTheme(options.theme);
  const modeExt = createModeExtensions(options);
  const editableExt = EditorView.editable.of(!options.readOnly);

  const extensions: Extension[] = [
    history(),
    EditorView.lineWrapping,
    markdown({
      base: markdownLanguage,
      codeLanguages: languages,
    }),
    syntaxHighlighting(ambraHighlightStyle),
    options.compartments
      ? options.compartments.theme.of(themeExt)
      : themeExt,
    autocompletion({
      override: [
        createWikilinkCompletionSource(options.getAllNotePaths),
        createSlashCommandCompletionSource(),
      ],
      activateOnTyping: true,
    }),
    keymap.of([
      {
        key: "Mod-s",
        preventDefault: true,
        run: () => {
          options.onSaveShortcut?.();
          return true;
        },
      },
      ...defaultKeymap,
      ...historyKeymap,
      ...searchKeymap,
      indentWithTab,
    ]),
    ...createSmartEditingExtensions(),
    options.compartments
      ? options.compartments.mode.of(modeExt)
      : modeExt,
    options.compartments
      ? options.compartments.readOnly.of(editableExt)
      : editableExt,
  ];

  if (options.getSaveAttachment) {
    extensions.push(createImagePasteHandler(options.getSaveAttachment));
  }

  return extensions;
}
