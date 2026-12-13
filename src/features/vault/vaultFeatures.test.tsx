import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DocumentDetail, VaultGraph, VaultNode } from "../../lib/types";

const mockInvoke = vi.fn();
const mockListen = vi.fn();
const mockDialogOpen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => mockDialogOpen(...args),
}));

import { ToastContainer } from "../../components";
import { useEditorStore } from "../../stores/editorStore";
import { useVaultStore } from "../../stores/vaultStore";
import {
  BacklinksPanel,
  FileTree,
  GlobalSearch,
  GraphView,
  OutlinePanel,
  QuickSwitcher,
  VaultWorkbench,
} from "./index";

function makeDoc(
  path: string,
  content: string,
  overrides: Partial<DocumentDetail> = {},
): DocumentDetail {
  return {
    path,
    title: path.split("/").pop()?.replace(/\.md$/i, "") ?? path,
    content,
    frontmatter: {},
    tags: [],
    aiExcluded: false,
    wordCount: content.length,
    mtimeMs: 1000,
    backlinks: [],
    outlinks: [],
    ...overrides,
  };
}

describe("Vault M1 UI features", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockDialogOpen.mockReset();
    useVaultStore.getState().reset();
    useEditorStore.getState().reset();
  });

  it("FileTree renders folders/notes, opens vault via dialog & fallback, creates, renames with backlink propagation, and deletes", async () => {
    let renamed = false;
    const indexDoc = makeDoc("Notes/Index.md", "Link to [[Alpha]]");
    const updatedIndexDoc = makeDoc("Notes/Index.md", "Link to [[AlphaRenamed]]");
    const alphaDoc = makeDoc("Notes/Alpha.md", "# Alpha\nBody");

    mockDialogOpen.mockResolvedValueOnce("D:/MyVault");
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "vault_open_or_create") {
        return {
          vaultId: "v1",
          rootPath: String(args?.path ?? "D:/MyVault"),
          name: "MyVault",
          docCount: 2,
        };
      }
      if (cmd === "vault_get_tree") {
        return [
          {
            name: "Notes",
            path: "Notes",
            isDir: true,
            children: [
              {
                name: renamed ? "AlphaRenamed.md" : "Alpha.md",
                path: renamed ? "Notes/AlphaRenamed.md" : "Notes/Alpha.md",
                isDir: false,
              },
              { name: "Index.md", path: "Notes/Index.md", isDir: false },
            ],
          },
        ];
      }
      if (cmd === "vault_read_doc") {
        if (args?.path === "Notes/Index.md") {
          return renamed ? updatedIndexDoc : indexDoc;
        }
        return alphaDoc;
      }
      if (cmd === "editor_set_active_doc") return undefined;
      if (cmd === "vault_create_doc") {
        return {
          path: String(args?.path ?? "Notes/NewIdea.md"),
          contentHash: "h1",
          wordCount: 5,
          mtimeMs: 2000,
        };
      }
      if (cmd === "vault_rename_doc") {
        renamed = true;
        return {
          oldPath: "Notes/Alpha.md",
          newPath: "Notes/AlphaRenamed.md",
          updatedFiles: ["Notes/Index.md"],
          updatedLinkCount: 1,
        };
      }
      if (cmd === "vault_delete_doc") return undefined;
      return null;
    });

    const onSelectNote = vi.fn();
    render(
      <>
        <FileTree onSelectNote={onSelectNote} />
        <ToastContainer />
      </>,
    );

    // Open Vault via @tauri-apps/plugin-dialog
    fireEvent.click(screen.getByTitle("打开 Vault 文件夹"));
    await waitFor(() => {
      expect(screen.getByText("MyVault")).toBeInTheDocument();
    });

    // Folder collapse & expand
    const folderBtn = screen.getByRole("button", { name: "Notes" });
    fireEvent.click(folderBtn);
    expect(screen.queryByRole("button", { name: "Alpha.md" })).toBeNull();
    fireEvent.click(folderBtn);
    expect(screen.getByRole("button", { name: "Alpha.md" })).toBeInTheDocument();

    // Open Index.md and Alpha.md so rename propagation can be verified
    await act(async () => {
      await useEditorStore.getState().openDoc("Notes/Index.md");
    });
    fireEvent.click(screen.getByRole("button", { name: "Alpha.md" }));
    await waitFor(() => {
      expect(useEditorStore.getState().activeTabPath).toBe("Notes/Alpha.md");
    });
    expect(onSelectNote).toHaveBeenCalledWith("Notes/Alpha.md");

    // Create inline note
    fireEvent.click(screen.getByRole("button", { name: "新建笔记" }));
    fireEvent.change(screen.getByLabelText("新笔记路径"), {
      target: { value: "Notes/NewIdea" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_create_doc", {
        path: "Notes/NewIdea.md",
        initialContent: "# NewIdea\n\n",
      });
    });

    // Rename Alpha.md -> AlphaRenamed.md with updateBacklinks = true
    fireEvent.click(screen.getByRole("button", { name: "重命名 Alpha.md" }));
    const renameInput = screen.getByLabelText("重命名新路径");
    fireEvent.change(renameInput, {
      target: { value: "Notes/AlphaRenamed.md" },
    });
    fireEvent.click(screen.getByRole("button", { name: "确认重命名" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_rename_doc", {
        oldPath: "Notes/Alpha.md",
        newPath: "Notes/AlphaRenamed.md",
        updateBacklinks: true,
      });
    });
    expect(useEditorStore.getState().draftsByPath["Notes/Index.md"]).toBe(
      "Link to [[AlphaRenamed]]",
    );

    // Delete Index.md via recycle bin modal
    fireEvent.click(screen.getByRole("button", { name: "删除 Index.md" }));
    fireEvent.click(screen.getByRole("button", { name: "移至回收站" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_delete_doc", {
        path: "Notes/Index.md",
      });
    });

    // Fallback manual vault modal when dialog rejects
    mockDialogOpen.mockRejectedValueOnce(new Error("No Tauri runtime"));
    fireEvent.click(screen.getByTitle("打开 Vault 文件夹"));
    await waitFor(() => {
      expect(screen.getByText("打开或创建 Vault")).toBeInTheDocument();
    });
    fireEvent.change(screen.getByLabelText("Vault 目录路径"), {
      target: { value: "D:/FallbackVault" },
    });
    fireEvent.click(screen.getByRole("button", { name: "确认打开" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_open_or_create", {
        path: "D:/FallbackVault",
        createIfMissing: true,
      });
    });
  });

  it("FileTree creates folders, renames folders with backlinks, and supports drag-and-drop note moves", async () => {
    const initialTree: VaultNode[] = [
      {
        name: "Notes",
        path: "Notes",
        isDir: true,
        children: [{ name: "Draft.md", path: "Notes/Draft.md", isDir: false }],
      },
      {
        name: "Archive",
        path: "Archive",
        isDir: true,
        children: [],
      },
    ];
    useVaultStore.setState({
      vaultInfo: {
        vaultId: "v_folder",
        rootPath: "D:/FolderVault",
        name: "FolderVault",
        docCount: 1,
      },
      tree: initialTree,
      allNotePaths: ["Notes/Draft.md"],
    });

    mockInvoke.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "vault_create_folder") return String(args?.path ?? "Projects");
        if (cmd === "vault_rename_folder") {
          return {
            oldPath: String(args?.oldPath),
            newPath: String(args?.newPath),
            updatedFiles: [],
            updatedLinkCount: 1,
          };
        }
        if (cmd === "vault_rename_doc") {
          return {
            oldPath: String(args?.oldPath),
            newPath: String(args?.newPath),
            updatedFiles: [],
            updatedLinkCount: 0,
          };
        }
        if (cmd === "vault_get_tree") return initialTree;
        return null;
      },
    );

    render(<FileTree />);

    // Create folder
    fireEvent.click(screen.getByRole("button", { name: "新建文件夹" }));
    fireEvent.change(screen.getByLabelText("新文件夹路径"), {
      target: { value: "Projects/2026" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建文件夹" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_create_folder", {
        path: "Projects/2026",
      });
    });

    // Rename folder
    fireEvent.click(screen.getByRole("button", { name: "重命名文件夹 Archive" }));
    fireEvent.change(screen.getByLabelText("重命名新路径"), {
      target: { value: "OldArchive" },
    });
    fireEvent.click(screen.getByRole("button", { name: "确认重命名" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_rename_folder", {
        oldPath: "Archive",
        newPath: "OldArchive",
        updateBacklinks: true,
      });
    });

    // Drag Notes/Draft.md onto Archive folder
    const draftRow = screen
      .getByTitle("Notes/Draft.md")
      .closest(".ambra-tree-row-wrap") as HTMLElement;
    const archiveFolder = screen
      .getByText("Archive")
      .closest(".ambra-tree-folder") as HTMLElement;
    const dt = {
      setData: vi.fn(),
      getData: vi.fn().mockReturnValue("Notes/Draft.md"),
      effectAllowed: "move",
    };
    fireEvent.dragStart(draftRow, { dataTransfer: dt });
    fireEvent.dragOver(archiveFolder, { dataTransfer: dt });
    fireEvent.drop(archiveFolder, { dataTransfer: dt });
    fireEvent.dragEnd(draftRow);

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_rename_doc", {
        oldPath: "Notes/Draft.md",
        newPath: "Archive/Draft.md",
        updateBacklinks: true,
      });
    });
  });

  it("QuickSwitcher supports keyboard navigation and creates missing note", async () => {
    useVaultStore.setState({
      allNotePaths: ["Daily/2026-12-12.md", "Notes/Architecture.md"],
    });

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "vault_read_doc") {
        return makeDoc(String(args?.path ?? "Notes/Architecture.md"), "# Doc");
      }
      if (cmd === "vault_create_doc") {
        return {
          path: String(args?.path ?? "Ideas/BrandNew.md"),
          contentHash: "c1",
          wordCount: 3,
          mtimeMs: 1200,
        };
      }
      if (cmd === "vault_get_tree") return [];
      if (cmd === "editor_set_active_doc") return undefined;
      return null;
    });

    const onClose = vi.fn();
    const onOpenNote = vi.fn();

    const { rerender } = render(
      <QuickSwitcher open={true} onClose={onClose} onOpenNote={onOpenNote} />,
    );

    const input = screen.getByLabelText("快速切换搜索输入");
    fireEvent.keyDown(input, { key: "ArrowDown" });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => {
      expect(onOpenNote).toHaveBeenCalledWith("Notes/Architecture.md");
    });
    expect(onClose).toHaveBeenCalled();

    // Create missing note
    rerender(
      <QuickSwitcher open={false} onClose={onClose} onOpenNote={onOpenNote} />,
    );
    rerender(
      <QuickSwitcher open={true} onClose={onClose} onOpenNote={onOpenNote} />,
    );

    const input2 = screen.getByLabelText("快速切换搜索输入");
    fireEvent.change(input2, { target: { value: "Ideas/BrandNew" } });
    fireEvent.click(screen.getByText("创建新笔记：Ideas/BrandNew.md"));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_create_doc", {
        path: "Ideas/BrandNew.md",
        initialContent: "# BrandNew\n\n",
      });
    });
    expect(onOpenNote).toHaveBeenCalledWith("Ideas/BrandNew.md");
  });

  it("GlobalSearch executes hybrid/fts/vector queries, highlights snippets, and opens clicked hit", async () => {
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "vault_search_hybrid") {
        return [
          {
            docPath: "Notes/Memory.md",
            title: "Memory Design",
            heading: "RRF Fusion",
            snippet: "Ambra uses RRF hybrid search across FTS5 and sqlite-vec.",
            score: 0.94,
            matchSource: String(args?.mode ?? "hybrid"),
          },
        ];
      }
      if (cmd === "vault_read_doc") {
        return makeDoc("Notes/Memory.md", "# Memory Design");
      }
      if (cmd === "editor_set_active_doc") return undefined;
      return null;
    });

    const onOpenNote = vi.fn();
    render(<GlobalSearch onOpenNote={onOpenNote} />);

    fireEvent.change(screen.getByLabelText("全局检索关键词"), {
      target: { value: "RRF" },
    });
    fireEvent.click(screen.getByRole("button", { name: "搜索" }));

    await waitFor(() => {
      expect(screen.getByText("Memory Design")).toBeInTheDocument();
    });
    expect(screen.getByTestId("search-match-badge")).toHaveTextContent("hybrid");
    expect(document.querySelector("mark.ambra-search-mark")?.textContent).toBe(
      "RRF",
    );

    // Switch mode to vector -> re-runs query
    fireEvent.click(screen.getByRole("radio", { name: "语义 (Vector)" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_search_hybrid", {
        query: "RRF",
        limit: 20,
        mode: "vector",
      });
    });

    fireEvent.click(screen.getByText("Memory Design"));
    await waitFor(() => {
      expect(onOpenNote).toHaveBeenCalledWith("Notes/Memory.md");
    });
  });

  it("GraphView renders SVG nodes/edges, highlights neighbors on hover, and opens note or ghost target on click", async () => {
    const graphData: VaultGraph = {
      nodes: [
        { id: "Notes/A.md", label: "Note A", degree: 2 },
        { id: "Notes/B.md", label: "Note B", degree: 1 },
        { id: "MissingGhost", label: "MissingGhost", degree: 1 },
      ],
      edges: [
        { source: "Notes/A.md", target: "Notes/B.md", resolved: true },
        { source: "Notes/A.md", target: "MissingGhost", resolved: false },
      ],
    };

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "vault_get_graph") return graphData;
      if (cmd === "vault_read_doc") {
        return makeDoc(String(args?.path ?? "Notes/B.md"), "# B");
      }
      if (cmd === "vault_create_doc") {
        return {
          path: String(args?.path ?? "MissingGhost.md"),
          contentHash: "ghost1",
          wordCount: 2,
          mtimeMs: 1000,
        };
      }
      if (cmd === "vault_get_tree") return [];
      if (cmd === "editor_set_active_doc") return undefined;
      return null;
    });

    const onOpenNote = vi.fn();
    render(<GraphView onOpenNote={onOpenNote} />);

    await waitFor(() => {
      expect(screen.getByTestId("graph-svg")).toBeInTheDocument();
    });

    const unresolvedEdges = document.querySelectorAll(".ambra-graph-edge.is-unresolved");
    expect(unresolvedEdges).toHaveLength(1);

    const nodeA = document.querySelector('[data-node-id="Notes/A.md"]')!;
    fireEvent.mouseEnter(nodeA);
    expect(screen.getByTestId("graph-hover-info")).toHaveTextContent("Note A");
    expect(screen.getByTestId("graph-hover-info")).toHaveTextContent("连接度 2");
    fireEvent.mouseLeave(nodeA);
    expect(screen.queryByTestId("graph-hover-info")).toBeNull();

    const nodeB = document.querySelector('[data-node-id="Notes/B.md"]')!;
    fireEvent.click(nodeB);
    await waitFor(() => {
      expect(onOpenNote).toHaveBeenCalledWith("Notes/B.md");
    });

    const ghostNode = document.querySelector('[data-node-id="MissingGhost"]')!;
    fireEvent.click(ghostNode);
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_create_doc", {
        path: "MissingGhost.md",
        initialContent: "# MissingGhost\n\n",
      });
    });
    expect(onOpenNote).toHaveBeenCalledWith("MissingGhost.md");
  });

  it("VaultWorkbench + OutlinePanel + BacklinksPanel manage tabs, view modes, inspector, and backlinks", async () => {
    const docA = makeDoc("Notes/A.md", "# Title A\n## Section 1\nSee [[B]]", {
      tags: ["design"],
      backlinks: [
        {
          sourcePath: "Notes/Origin.md",
          sourceTitle: "Origin",
          targetRaw: "A",
          alias: "AliasA",
        },
      ],
      outlinks: [
        { targetRaw: "B", targetPath: "Notes/B.md", alias: "Note B" },
        { targetRaw: "Missing", targetPath: null, alias: null },
      ],
    });
    const docB = makeDoc("Notes/B.md", "# Title B\nContent B");

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "vault_read_doc") {
        if (args?.path === "Notes/B.md") return docB;
        if (args?.path === "Notes/Origin.md") {
          return makeDoc("Notes/Origin.md", "# Origin\nRef to [[A]]");
        }
        return docA;
      }
      if (cmd === "editor_set_active_doc") return undefined;
      if (cmd === "vault_write_doc") {
        return {
          path: String(args?.path ?? "Notes/A.md"),
          contentHash: "saved",
          wordCount: 12,
          mtimeMs: 5000,
        };
      }
      return null;
    });

    const onOpenQuickSwitcher = vi.fn();
    const { unmount } = render(
      <VaultWorkbench onOpenQuickSwitcher={onOpenQuickSwitcher} />,
    );

    // Empty state before opening a doc
    expect(screen.getByTestId("workbench-empty-state")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "快速切换 (Ctrl+O)" }));
    expect(onOpenQuickSwitcher).toHaveBeenCalledTimes(1);

    // Open Note A
    await act(async () => {
      await useEditorStore.getState().openDoc("Notes/A.md");
    });
    await waitFor(() => {
      expect(screen.getByTestId("ambra-markdown-editor")).toBeInTheDocument();
    });

    // Outline and Backlinks are visible in inspector
    const outlinePanel = screen.getByTestId("outline-panel");
    expect(outlinePanel).toHaveTextContent("Section 1");
    expect(screen.getByTestId("backlinks-panel")).toHaveTextContent("#design");
    expect(screen.getByTestId("backlinks-panel")).toHaveTextContent("Origin");
    expect(screen.getByTestId("backlinks-panel")).toHaveTextContent("[[A|AliasA]]");
    expect(screen.getByTestId("backlinks-panel")).toHaveTextContent("Note B");

    // Click heading in outline & verify live document statusbar
    fireEvent.click(within(outlinePanel).getByText("Section 1"));
    expect(screen.getByTestId("selected-heading-hint")).toHaveTextContent(
      "定位至 L2: Section 1",
    );
    expect(screen.getByTestId("editor-statusbar")).toHaveTextContent(
      "Notes/A.md",
    );

    // Click outlink to open B.md
    fireEvent.click(screen.getByText("Note B"));
    await waitFor(() => {
      expect(useEditorStore.getState().activeTabPath).toBe("Notes/B.md");
    });

    // Switch back to A.md, mark draft dirty, verify dirty dot, save
    fireEvent.click(screen.getByRole("button", { name: "A" }));
    await waitFor(() => {
      expect(useEditorStore.getState().activeTabPath).toBe("Notes/A.md");
    });
    act(() => {
      useEditorStore.getState().updateDraft("Notes/A.md", "# Title A\nEdited");
    });
    expect(screen.getByTestId("dirty-dot-Notes/A.md")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("vault_write_doc", {
        path: "Notes/A.md",
        content: "# Title A\nEdited",
      });
    });

    // Switch view modes: reading -> source
    fireEvent.click(screen.getByRole("button", { name: "阅读" }));
    expect(screen.getByTestId("ambra-reading-view")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "源码" }));
    expect(screen.getByTestId("ambra-markdown-editor")).toHaveAttribute(
      "data-view-mode",
      "source",
    );

    // Cycle reading measure: wide -> standard -> full -> wide
    expect(screen.getByTestId("ambra-markdown-editor")).toHaveAttribute(
      "data-measure",
      "wide",
    );
    fireEvent.click(screen.getByLabelText("切换排版宽度"));
    expect(screen.getByTestId("ambra-markdown-editor")).toHaveAttribute(
      "data-measure",
      "standard",
    );
    fireEvent.click(screen.getByLabelText("切换排版宽度"));
    expect(screen.getByTestId("ambra-markdown-editor")).toHaveAttribute(
      "data-measure",
      "full",
    );

    // Apply Markdown quick-format button (Bold)
    expect(screen.getByTestId("markdown-format-ribbon")).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText("格式：加粗"));
    expect(useEditorStore.getState().draftsByPath["Notes/A.md"]).toContain(
      "**加粗文本**",
    );

    // Toggle inspector off & on
    fireEvent.click(screen.getByRole("button", { name: "收起大纲与双链" }));
    expect(screen.queryByTestId("workbench-inspector")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "展开大纲与双链" }));
    expect(screen.getByTestId("workbench-inspector")).toBeInTheDocument();

    // Close tab
    fireEvent.click(screen.getByRole("button", { name: "关闭标签 A" }));
    await waitFor(() => {
      expect(useEditorStore.getState().openTabs).toEqual(["Notes/B.md"]);
    });

    // Standalone BacklinksPanel + OutlinePanel empty rendering check
    unmount();
    act(() => {
      useEditorStore.getState().reset();
    });
    render(
      <>
        <OutlinePanel />
        <BacklinksPanel />
      </>,
    );
    expect(screen.getByText("未打开笔记")).toBeInTheDocument();
  });
});
