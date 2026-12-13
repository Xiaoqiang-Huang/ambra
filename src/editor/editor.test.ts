import { CompletionContext } from "@codemirror/autocomplete";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { fireEvent } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { createEditorExtensions } from "./createEditorExtensions";
import { frontmatterFoldExtension } from "./frontmatterFoldExtension";
import { livePreviewPlugin } from "./livePreviewPlugin";
import { taskCheckboxExtension } from "./taskCheckboxExtension";
import {
  createWikilinkCompletionSource,
  createWikilinkExtension,
  parseWikilinks,
} from "./wikilinkExtension";

const mountedViews: EditorView[] = [];

beforeAll(() => {
  if (typeof Range !== "undefined" && !Range.prototype.getClientRects) {
    Range.prototype.getClientRects = () =>
      ({
        length: 0,
        item: () => null,
        [Symbol.iterator]: function* () {},
      }) as unknown as DOMRectList;
  }
  if (typeof Range !== "undefined" && !Range.prototype.getBoundingClientRect) {
    Range.prototype.getBoundingClientRect = () =>
      ({
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
        toJSON: () => ({}),
      }) as DOMRect;
  }
});

function mountEditor(
  doc: string,
  extensions: Extension[] = [
    markdown({ base: markdownLanguage }),
    livePreviewPlugin,
  ],
  selectionAnchor = 0,
): EditorView {
  const parent = document.createElement("div");
  document.body.appendChild(parent);
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor: selectionAnchor },
      extensions,
    }),
    parent,
  });
  mountedViews.push(view);
  return view;
}

afterEach(() => {
  while (mountedViews.length > 0) {
    const view = mountedViews.pop();
    if (view) {
      const parent = view.dom.parentElement;
      view.destroy();
      parent?.remove();
    }
  }
});

describe("livePreviewPlugin", () => {
  it("hides Markdown markers off-cursor, reveals them on cursor line, and never mutates state.doc", () => {
    const originalDoc = [
      "# Title One",
      "Some **bold** and *italic* and `code` and ==highlight== and [site](https://ambra.app).",
      "> [!note] Callout line",
      "Cursor rests on this trailing line.",
    ].join("\n");

    const lastLinePos = originalDoc.lastIndexOf("Cursor rests");
    const view = mountEditor(
      originalDoc,
      [markdown({ base: markdownLanguage }), livePreviewPlugin],
      lastLinePos,
    );

    // Underlying doc MUST be 100% untouched
    expect(view.state.doc.toString()).toBe(originalDoc);

    // Off-cursor lines should have live-preview classes and hidden markers
    const headingLine = view.dom.querySelector(".cm-ambra-h1");
    expect(headingLine).not.toBeNull();
    expect(headingLine?.textContent).toBe("Title One");

    expect(view.dom.querySelector(".cm-ambra-strong")?.textContent).toBe("bold");
    expect(view.dom.querySelector(".cm-ambra-emphasis")?.textContent).toBe(
      "italic",
    );
    expect(view.dom.querySelector(".cm-ambra-inline-code")?.textContent).toBe(
      "code",
    );
    expect(view.dom.querySelector(".cm-ambra-highlight")?.textContent).toBe(
      "highlight",
    );
    expect(view.dom.querySelector(".cm-ambra-link")?.textContent).toBe("site");
    expect(view.dom.querySelector(".cm-ambra-callout")).not.toBeNull();

    // Move cursor onto line 1 -> raw "# Title One" becomes visible
    view.dispatch({ selection: { anchor: 2 } });
    const headingLineOnCursor = view.dom.querySelector(".cm-ambra-h1");
    expect(headingLineOnCursor?.textContent).toBe("# Title One");

    // Move cursor onto line 2 -> raw "**bold**" markers appear
    const line2Pos = originalDoc.indexOf("**bold**");
    view.dispatch({ selection: { anchor: line2Pos + 2 } });
    expect(view.dom.querySelector(".cm-ambra-strong")?.textContent).toBe(
      "**bold**",
    );
    expect(view.state.doc.toString()).toBe(originalDoc);
  });
});

describe("wikilinkExtension", () => {
  it("parses wikilinks while skipping embeds and code blocks", () => {
    const text = [
      "Link [[Design]], [[Projects/Ambra|Ambra App]], [[2026-12-12#Evening|Tonight]].",
      "Skip ![[Attachments/img.png]] and `[[CodeLink]]` and \\[[Escaped]].",
      "```md",
      "[[InsideFence]]",
      "```",
    ].join("\n");

    const parsed = parseWikilinks(text);
    expect(parsed).toHaveLength(3);
    expect(parsed[0]).toMatchObject({
      target: "Design",
      heading: null,
      alias: null,
    });
    expect(parsed[1]).toMatchObject({
      target: "Projects/Ambra",
      alias: "Ambra App",
    });
    expect(parsed[2]).toMatchObject({
      target: "2026-12-12",
      heading: "Evening",
      alias: "Tonight",
    });
  });

  it("provides autocomplete suggestions on [[", () => {
    const source = createWikilinkCompletionSource(() => [
      "Notes/Architecture.md",
      "Daily/2026-12-12.md",
    ]);
    const state = EditorState.create({
      doc: "See [[Arch",
      selection: { anchor: 10 },
    });
    const ctx = new CompletionContext(state, 10, true);
    const result = source(ctx);
    expect(result).not.toBeNull();
    expect(result?.from).toBe(6);
    expect(result?.options.map((o) => o.label)).toEqual([
      "Architecture",
      "2026-12-12",
    ]);
  });

  it("decorates resolved vs ghost links and triggers onOpenWikilink on click", () => {
    const onOpen = vi.fn();
    const doc = "First [[Architecture|Arch]] and [[MissingNote]]\nCursor line";
    const view = mountEditor(
      doc,
      [
        markdown({ base: markdownLanguage }),
        createWikilinkExtension({
          getAllNotePaths: () => ["Notes/Architecture.md"],
          onOpenWikilink: onOpen,
          livePreview: true,
        }),
      ],
      doc.length,
    );

    const links = view.dom.querySelectorAll("[data-wikilink-target]");
    expect(links).toHaveLength(2);
    expect(links[0].classList.contains("cm-ambra-wikilink")).toBe(true);
    expect(links[0].classList.contains("cm-ambra-wikilink-ghost")).toBe(false);
    expect(links[0].textContent).toBe("Arch");

    expect(links[1].classList.contains("cm-ambra-wikilink-ghost")).toBe(true);
    expect(links[1].textContent).toBe("MissingNote");

    fireEvent.click(links[1]);
    expect(onOpen).toHaveBeenCalledWith("MissingNote");
  });
});

describe("taskCheckboxExtension", () => {
  it("renders interactive checkbox off-cursor and toggles exact space/x character in CM6 doc", () => {
    const doc = "- [ ] Buy milk\n- [x] Done task\nCursor line";
    const view = mountEditor(
      doc,
      [markdown({ base: markdownLanguage }), taskCheckboxExtension],
      doc.length,
    );

    const checkboxes = view.dom.querySelectorAll<HTMLInputElement>(
      "input.cm-ambra-task-checkbox",
    );
    expect(checkboxes).toHaveLength(2);
    expect(checkboxes[0].checked).toBe(false);
    expect(checkboxes[1].checked).toBe(true);

    fireEvent.click(checkboxes[0]);
    expect(view.state.doc.toString()).toBe(
      "- [x] Buy milk\n- [x] Done task\nCursor line",
    );

    const updatedCheckboxes = view.dom.querySelectorAll<HTMLInputElement>(
      "input.cm-ambra-task-checkbox",
    );
    fireEvent.click(updatedCheckboxes[1]);
    expect(view.state.doc.toString()).toBe(
      "- [x] Buy milk\n- [ ] Done task\nCursor line",
    );
  });
});

describe("frontmatterFoldExtension", () => {
  it("folds YAML frontmatter off-cursor and expands when cursor enters frontmatter", () => {
    const doc = "---\ntitle: Spec\ntags: [m1, cm6]\n---\n# Body";
    const bodyPos = doc.indexOf("# Body");
    const view = mountEditor(doc, [frontmatterFoldExtension], bodyPos);

    const pill = view.dom.querySelector('[data-testid="frontmatter-pill"]');
    expect(pill).not.toBeNull();
    expect(pill?.textContent).toContain("2 properties");

    // Clicking pill moves cursor into line 1 and expands raw YAML
    fireEvent.click(pill!);
    expect(view.dom.querySelector('[data-testid="frontmatter-pill"]')).toBeNull();
    expect(view.dom.textContent).toContain("title: Spec");
  });
});

describe("imagePasteHandler", () => {
  it("converts pasted image to base64, invokes onSaveAttachment, and inserts markdown link", async () => {
    const onSaveAttachment = vi.fn().mockResolvedValue({
      relPath: "Attachments/pic.png",
      markdownLink: "![[Attachments/pic.png]]",
    });

    const view = mountEditor(
      "Note:\n",
      createEditorExtensions({
        viewMode: "live-preview",
        theme: "light",
        getAllNotePaths: () => [],
        getSaveAttachment: () => onSaveAttachment,
      }),
      6,
    );

    const pngBytes = new Uint8Array([137, 80, 78, 71]);
    const file = new File([pngBytes], "pic.png", { type: "image/png" });
    const pasteEvent = new Event("paste", {
      bubbles: true,
      cancelable: true,
    }) as ClipboardEvent;
    Object.defineProperty(pasteEvent, "clipboardData", {
      value: { files: [file], items: [] },
    });

    view.contentDOM.dispatchEvent(pasteEvent);

    await vi.waitFor(() => {
      expect(onSaveAttachment).toHaveBeenCalledTimes(1);
    });
    expect(onSaveAttachment.mock.calls[0][0]).toBe("pic.png");
    expect(typeof onSaveAttachment.mock.calls[0][1]).toBe("string");

    await vi.waitFor(() => {
      expect(view.state.doc.toString()).toBe("Note:\n![[Attachments/pic.png]]");
    });
  });

  it("supports clipboardData.items fallback and ignores non-image pastes", async () => {
    const onSaveAttachment = vi.fn().mockResolvedValue({
      relPath: "Attachments/clip.png",
      markdownLink: "",
    });

    const view = mountEditor(
      "",
      createEditorExtensions({
        viewMode: "live-preview",
        theme: "dark",
        getAllNotePaths: () => [],
        getSaveAttachment: () => onSaveAttachment,
      }),
      0,
    );

    // Non-image paste should be ignored
    const textPaste = new Event("paste", {
      bubbles: true,
      cancelable: true,
    }) as ClipboardEvent;
    Object.defineProperty(textPaste, "clipboardData", {
      value: {
        files: [],
        items: [{ kind: "string", type: "text/plain" }],
        getData: () => "plain",
      },
    });
    view.contentDOM.dispatchEvent(textPaste);
    expect(onSaveAttachment).not.toHaveBeenCalled();

    // Image via clipboardData.items with empty filename
    const blobFile = new File([new Uint8Array([1, 2, 3])], "", {
      type: "image/png",
    });
    const itemPaste = new Event("paste", {
      bubbles: true,
      cancelable: true,
    }) as ClipboardEvent;
    Object.defineProperty(itemPaste, "clipboardData", {
      value: {
        files: [],
        items: [
          {
            kind: "file",
            type: "image/png",
            getAsFile: () => blobFile,
          },
        ],
      },
    });

    view.contentDOM.dispatchEvent(itemPaste);

    await vi.waitFor(() => {
      expect(onSaveAttachment).toHaveBeenCalledTimes(1);
    });
    const generatedName = onSaveAttachment.mock.calls[0][0] as string;
    expect(generatedName).toMatch(/^pasted-\d+\.png$/);
    await vi.waitFor(() => {
      expect(view.state.doc.toString()).toBe(`plain![[${generatedName}]]`);
    });
  });
});

describe("markdownFormatting & slashCommandExtension", () => {
  it("applies all inline, line-prefix, and block Markdown formatting actions", async () => {
    const { applyMarkdownFormat } = await import("./markdownFormatting");
    const view = mountEditor("Hello", [], 5);

    applyMarkdownFormat(view, "h1");
    expect(view.state.doc.toString()).toBe("# Hello");
    applyMarkdownFormat(view, "h2");
    expect(view.state.doc.toString()).toBe("## Hello");
    applyMarkdownFormat(view, "h3");
    expect(view.state.doc.toString()).toBe("### Hello");
    applyMarkdownFormat(view, "todo");
    expect(view.state.doc.toString()).toBe("- [ ] Hello");
    applyMarkdownFormat(view, "quote");
    expect(view.state.doc.toString()).toBe("> Hello");

    applyMarkdownFormat(view, "bold");
    applyMarkdownFormat(view, "italic");
    applyMarkdownFormat(view, "highlight");
    applyMarkdownFormat(view, "inline-code");
    applyMarkdownFormat(view, "wikilink");
    applyMarkdownFormat(view, "callout");
    applyMarkdownFormat(view, "code-block");
    applyMarkdownFormat(view, "table");
    applyMarkdownFormat(view, "divider");

    const finalDoc = view.state.doc.toString();
    expect(finalDoc).toContain("[!NOTE]");
    expect(finalDoc).toContain("| 列 1 |");
    expect(finalDoc).toContain("---");
  });

  it("completes / slash commands at line start and inserts dynamic templates", async () => {
    const { CompletionContext } = await import("@codemirror/autocomplete");
    const { createSlashCommandCompletionSource } = await import(
      "./slashCommandExtension"
    );
    const source = createSlashCommandCompletionSource();

    const view = mountEditor("/to", [], 3);
    const ctx = new CompletionContext(view.state, 3, false);
    const res = await Promise.resolve(source(ctx));
    expect(res).not.toBeNull();
    if (!res) return;
    const labels = res.options.map((o) => o.label);
    expect(labels).toContain("/todo");
    expect(labels).toContain("/today");

    const todayOpt = res.options.find((o) => o.label === "/today")!;
    expect(typeof todayOpt.apply).toBe("function");
    if (typeof todayOpt.apply === "function") {
      todayOpt.apply(view, todayOpt, res.from, 3);
    }
    expect(view.state.doc.toString()).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  });

  it("toggles inline formatting off when re-applied and supports strikethrough/link/math", async () => {
    const { applyMarkdownFormat } = await import("./markdownFormatting");
    const view = mountEditor("Amber", [], 0);
    view.dispatch({ selection: { anchor: 0, head: 5 } });

    applyMarkdownFormat(view, "bold");
    expect(view.state.doc.toString()).toBe("**Amber**");
    // Re-applying bold unwraps instead of double-wrapping
    applyMarkdownFormat(view, "bold");
    expect(view.state.doc.toString()).toBe("Amber");

    applyMarkdownFormat(view, "strikethrough");
    expect(view.state.doc.toString()).toBe("~~Amber~~");
    applyMarkdownFormat(view, "strikethrough");
    expect(view.state.doc.toString()).toBe("Amber");

    applyMarkdownFormat(view, "math");
    expect(view.state.doc.toString()).toBe("$Amber$");
    applyMarkdownFormat(view, "math");
    applyMarkdownFormat(view, "link");
    expect(view.state.doc.toString()).toBe("[Amber](https://)");
  });

  it("renders inline image preview widgets and pipe tables off-cursor in Live Preview", async () => {
    const { createImagePreviewExtension, resolveVaultImageSrc } = await import(
      "./imagePreviewExtension"
    );
    const { tablePreviewExtension } = await import("./tablePreviewExtension");

    expect(resolveVaultImageSrc("https://cdn.example.com/a.png")).toBe(
      "https://cdn.example.com/a.png",
    );
    expect(resolveVaultImageSrc("shot.png", null, "Notes/A.md")).toBe(
      "Attachments/shot.png",
    );

    const doc = [
      "![Chart](https://cdn.example.com/chart.png)",
      "![[demo.png|320]]",
      "| 模块 | 状态 |",
      "| :--- | ---: |",
      "| 编辑器 | **完成** |",
      "Cursor bottom line",
    ].join("\n");

    const view = mountEditor(
      doc,
      [
        markdown({ base: markdownLanguage }),
        tablePreviewExtension,
        createImagePreviewExtension({
          getVaultRootPath: () => null,
          getDocPath: () => "Notes/A.md",
        }),
      ],
      doc.length,
    );

    const imgs = view.dom.querySelectorAll('[data-testid="cm-image-preview"] img');
    expect(imgs.length).toBe(2);
    expect(imgs[0].getAttribute("src")).toBe("https://cdn.example.com/chart.png");
    expect(imgs[1].getAttribute("src")).toBe("Attachments/demo.png");

    const tableWidget = view.dom.querySelector('[data-testid="cm-table-preview"] table');
    expect(tableWidget).not.toBeNull();
    expect(tableWidget?.textContent).toContain("编辑器");
    expect(tableWidget?.textContent).toContain("完成");
  });

  it("handles smart Enter list continuation, list exit, and Tab/Shift-Tab indentation", async () => {
    const { createSmartEditingExtensions } = await import(
      "./smartEditingExtension"
    );
    const doc = "- [ ] First task";
    const view = mountEditor(doc, createSmartEditingExtensions(), doc.length);

    fireEvent.keyDown(view.contentDOM, { key: "Enter" });
    expect(view.state.doc.toString()).toBe("- [ ] First task\n- [ ] ");

    // Pressing Enter again on empty task marker exits list cleanly
    fireEvent.keyDown(view.contentDOM, { key: "Enter" });
    expect(view.state.doc.toString()).toBe("- [ ] First task\n");

    // Ordered list auto-increment + Tab indent / Shift-Tab outdent
    const ordView = mountEditor("1. Step one", createSmartEditingExtensions(), 11);
    fireEvent.keyDown(ordView.contentDOM, { key: "Enter" });
    expect(ordView.state.doc.toString()).toBe("1. Step one\n2. ");
    fireEvent.keyDown(ordView.contentDOM, { key: "Tab" });
    expect(ordView.state.doc.toString()).toBe("1. Step one\n  2. ");
    fireEvent.keyDown(ordView.contentDOM, { key: "Tab", shiftKey: true });
    expect(ordView.state.doc.toString()).toBe("1. Step one\n2. ");
  });
});
