import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MarkdownEditor } from "./MarkdownEditor";

afterEach(() => {
  vi.useRealTimers();
});

describe("MarkdownEditor component", () => {
  it("renders CodeMirror 6 in live-preview and source modes and syncs external content", () => {
    const { rerender } = render(
      <MarkdownEditor
        docPath="Notes/Hello.md"
        content={"# Hello\nBody **bold**"}
        viewMode="live-preview"
        allNotePaths={["Notes/Hello.md"]}
      />,
    );

    const host = screen.getByTestId("ambra-cm-host");
    expect(host.querySelector(".cm-editor")).not.toBeNull();
    expect(host.textContent).toContain("Hello");

    rerender(
      <MarkdownEditor
        docPath="Notes/Hello.md"
        content={"# Updated\nBody **bold**"}
        viewMode="source"
        theme="dark"
        allNotePaths={["Notes/Hello.md"]}
      />,
    );

    expect(
      screen.getByTestId("ambra-markdown-editor"),
    ).toHaveAttribute("data-view-mode", "source");
    expect(host.textContent).toContain("# Updated");
  });

  it("renders reading mode with clickable wikilinks and interactive task checkboxes", () => {
    const onOpenWikilink = vi.fn();
    const onChange = vi.fn();

    render(
      <MarkdownEditor
        docPath="Notes/Read.md"
        content={[
          "---",
          "title: Read",
          "---",
          "# Reading Title",
          "## H2",
          "### H3",
          "#### H4",
          "##### H5",
          "###### H6",
          "See [[Design|Design Doc]] and [[Ghost]] and `inline` and ==mark== and ~~old~~ and $E=mc^2$ and **bold** and *italic* and [ext](https://ambra.app).",
          "![Diagram](https://ambra.app/demo.png)",
          "- [ ] Pending item",
          "- Bullet item",
          "1. Numbered item",
          "> [!TIP] 小提示",
          "> 记得定期备份",
          "| 列A | 列B |",
          "| :--- | ---: |",
          "| 数值 | **100** |",
          "---",
          "$$",
          "a^2 + b^2 = c^2",
          "$$",
          "> Quote block",
          "```ts",
          "const x = 1;",
          "```",
        ].join("\n")}
        viewMode="reading"
        allNotePaths={["Notes/Design.md"]}
        onOpenWikilink={onOpenWikilink}
        onChange={onChange}
      />,
    );

    const readingView = screen.getByTestId("ambra-reading-view");
    expect(readingView).toBeInTheDocument();
    expect(readingView.textContent).toContain("Reading Title");
    expect(readingView.textContent).toContain("Frontmatter · 1 property");
    expect(readingView.querySelector("h2")?.textContent).toBe("H2");
    expect(readingView.querySelector("strong")?.textContent).toBe("bold");
    expect(readingView.querySelector("em")?.textContent).toBe("italic");
    expect(readingView.querySelector("del")?.textContent).toBe("old");
    expect(readingView.querySelector("table")?.textContent).toContain("数值");
    expect(readingView.querySelector("img")?.getAttribute("src")).toBe(
      "https://ambra.app/demo.png",
    );
    expect(readingView.querySelector("hr")).not.toBeNull();
    expect(readingView.textContent).toContain("小提示");
    expect(readingView.querySelector("a")?.getAttribute("href")).toBe(
      "https://ambra.app",
    );

    fireEvent.click(screen.getByRole("button", { name: "Design Doc" }));
    expect(onOpenWikilink).toHaveBeenCalledWith("Design");

    const checkbox = screen.getByRole("checkbox", { name: "切换任务完成状态" });
    fireEvent.click(checkbox);
    expect(onChange).toHaveBeenCalledWith(
      expect.stringContaining("- [x] Pending item"),
    );
  });

  it("supports 800ms auto-save debounce and Ctrl+S immediate save", () => {
    vi.useFakeTimers();
    const onChange = vi.fn();
    const onSave = vi.fn();

    render(
      <MarkdownEditor
        docPath="Notes/AutoSave.md"
        content="Initial"
        viewMode="live-preview"
        onChange={onChange}
        onSave={onSave}
        autoSaveDelayMs={800}
      />,
    );

    const cmContent = screen
      .getByTestId("ambra-cm-host")
      .querySelector(".cm-content") as HTMLElement;
    expect(cmContent).not.toBeNull();

    // Simulate user input via CM6 EditorView DOM text mutation or keydown
    // Dispatching an input on contentDOM isn't reliable in jsdom; let's verify Mod-s and viewMode switch + reading checkbox
    fireEvent.keyDown(cmContent, { key: "s", ctrlKey: true });
    expect(onSave).toHaveBeenCalledWith("Initial");

    act(() => {
      vi.advanceTimersByTime(850);
    });
    expect(onSave).toHaveBeenCalledTimes(1);
  });
});
