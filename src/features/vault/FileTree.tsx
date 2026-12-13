import React, { useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ChevronDown,
  ChevronRight,
  Edit3,
  FilePlus,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { Button, Modal, toast } from "../../components";
import type { VaultNode } from "../../lib/types";
import { normalizeVaultPath, useEditorStore } from "../../stores/editorStore";
import { useVaultStore } from "../../stores/vaultStore";

export interface FileTreeProps {
  onSelectNote?: (path: string) => void;
  className?: string;
}

function ensureMarkdownExt(rawPath: string): string {
  const trimmed = normalizeVaultPath(rawPath);
  if (!trimmed) return "";
  return trimmed.toLowerCase().endsWith(".md") ? trimmed : `${trimmed}.md`;
}

function deriveNoteTitle(path: string): string {
  const stem = (path.split("/").pop() ?? path).replace(/\.md$/i, "");
  return stem || "Untitled";
}

export const FileTree: React.FC<FileTreeProps> = ({
  onSelectNote,
  className = "",
}) => {
  const vaultInfo = useVaultStore((s) => s.vaultInfo);
  const tree = useVaultStore((s) => s.tree);
  const loading = useVaultStore((s) => s.loading);
  const error = useVaultStore((s) => s.error);
  const openOrCreateVault = useVaultStore((s) => s.openOrCreateVault);
  const createDoc = useVaultStore((s) => s.createDoc);
  const renameDoc = useVaultStore((s) => s.renameDoc);
  const deleteDoc = useVaultStore((s) => s.deleteDoc);
  const createFolder = useVaultStore((s) => s.createFolder);
  const renameFolder = useVaultStore((s) => s.renameFolder);

  const activeTabPath = useEditorStore((s) => s.activeTabPath);
  const openDoc = useEditorStore((s) => s.openDoc);

  const [expandedDirs, setExpandedDirs] = useState<Record<string, boolean>>({});
  const [filterText, setFilterText] = useState("");
  const [creatingNote, setCreatingNote] = useState(false);
  const [newNotePath, setNewNotePath] = useState("");
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderPath, setNewFolderPath] = useState("");
  const [draggedDocPath, setDraggedDocPath] = useState<string | null>(null);
  const [dropTargetDir, setDropTargetDir] = useState<string | null>(null);
  const [renameIsFolder, setRenameIsFolder] = useState(false);
  const [vaultModalOpen, setVaultModalOpen] = useState(false);
  const [manualVaultPath, setManualVaultPath] = useState(
    vaultInfo?.rootPath ?? "",
  );
  const [createIfMissing, setCreateIfMissing] = useState(true);

  const [renameTarget, setRenameTarget] = useState<string | null>(null);
  const [renameNextPath, setRenameNextPath] = useState("");
  const [updateBacklinks, setUpdateBacklinks] = useState(true);

  const [deleteTarget, setDeleteTarget] = useState<string | null>(null);

  const sortedTree = useMemo(() => {
    const sortNodes = (nodes: VaultNode[]): VaultNode[] =>
      [...nodes]
        .sort((a, b) => {
          if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
          return a.name.localeCompare(b.name);
        })
        .map((n) =>
          n.children ? { ...n, children: sortNodes(n.children) } : n,
        );
    return sortNodes(tree);
  }, [tree]);

  const filteredTree = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    if (!q) return sortedTree;
    const filterNodes = (nodes: VaultNode[]): VaultNode[] => {
      const kept: VaultNode[] = [];
      for (const n of nodes) {
        if (n.isDir) {
          const matchingChildren = filterNodes(n.children ?? []);
          if (matchingChildren.length > 0 || n.name.toLowerCase().includes(q)) {
            kept.push({ ...n, children: matchingChildren });
          }
        } else if (
          n.name.toLowerCase().includes(q) ||
          n.path.toLowerCase().includes(q)
        ) {
          kept.push(n);
        }
      }
      return kept;
    };
    return filterNodes(sortedTree);
  }, [filterText, sortedTree]);
  const toggleDir = (dirPath: string) => {
    setExpandedDirs((prev) => {
      const current = prev[dirPath] ?? true;
      return { ...prev, [dirPath]: !current };
    });
  };

  const handleOpenVaultPicker = async () => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "选择 Vault 文件夹",
      });
      if (typeof selected === "string" && selected.trim()) {
        const info = await openOrCreateVault(selected.trim(), true);
        if (info) {
          toast.success(`已打开 Vault：${info.name}`);
        }
        return;
      }
      if (selected === null) {
        return;
      }
    } catch {
      // Fallback to manual path modal in non-Tauri/test environments
    }
    setManualVaultPath(vaultInfo?.rootPath ?? "");
    setVaultModalOpen(true);
  };

  const handleManualVaultSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = manualVaultPath.trim();
    if (!trimmed) return;
    const info = await openOrCreateVault(trimmed, createIfMissing);
    if (info) {
      toast.success(`已打开 Vault：${info.name}`);
      setVaultModalOpen(false);
    }
  };

  const handleCreateNote = async (e: React.FormEvent) => {
    e.preventDefault();
    const targetPath = ensureMarkdownExt(newNotePath);
    if (!targetPath) return;
    const title = deriveNoteTitle(targetPath);
    const receipt = await createDoc(targetPath, `# ${title}\n\n`);
    if (receipt) {
      setNewNotePath("");
      setCreatingNote(false);
      await openDoc(receipt.path);
      onSelectNote?.(receipt.path);
    }
  };

  const handleCreateFolder = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = normalizeVaultPath(newFolderPath);
    if (!trimmed) return;
    const created = await createFolder(trimmed);
    if (created) {
      setNewFolderPath("");
      setCreatingFolder(false);
      toast.success(`已新建文件夹：${created}`);
    }
  };

  const handleMoveDocToDir = async (sourcePath: string, targetDir: string) => {
    const fileName = sourcePath.split("/").pop();
    if (!fileName) return;
    const dest = targetDir ? `${targetDir}/${fileName}` : fileName;
    if (normalizeVaultPath(dest) === normalizeVaultPath(sourcePath)) return;
    const receipt = await renameDoc(sourcePath, dest, true);
    if (receipt) {
      toast.success(
        receipt.updatedLinkCount > 0
          ? `已移动至 ${receipt.newPath}（同步更新 ${receipt.updatedLinkCount} 处双链）`
          : `已移动至 ${receipt.newPath}`,
      );
    }
  };

  const handleConfirmRename = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!renameTarget) return;
    if (renameIsFolder) {
      const target = normalizeVaultPath(renameNextPath);
      if (!target || target === normalizeVaultPath(renameTarget)) {
        setRenameTarget(null);
        return;
      }
      const receipt = await renameFolder(renameTarget, target, updateBacklinks);
      if (receipt) {
        toast.success(
          updateBacklinks && receipt.updatedLinkCount > 0
            ? `已重命名文件夹并更新 ${receipt.updatedLinkCount} 处双链`
            : `已重命名文件夹为 ${receipt.newPath}`,
        );
        setRenameTarget(null);
      }
      return;
    }
    const target = ensureMarkdownExt(renameNextPath);
    if (!target || target === normalizeVaultPath(renameTarget)) {
      setRenameTarget(null);
      return;
    }
    const receipt = await renameDoc(renameTarget, target, updateBacklinks);
    if (receipt) {
      toast.success(
        updateBacklinks && receipt.updatedLinkCount > 0
          ? `已重命名并更新 ${receipt.updatedLinkCount} 处双链`
          : `已重命名为 ${receipt.newPath}`,
      );
      setRenameTarget(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget) return;
    const ok = await deleteDoc(deleteTarget);
    if (ok) {
      toast.info(`已移至系统回收站：${deleteTarget}`);
      setDeleteTarget(null);
    }
  };

  const handleOpenNote = async (path: string) => {
    await openDoc(path);
    onSelectNote?.(path);
  };

  const renderNode = (node: VaultNode, depth: number): React.ReactNode => {
    const normPath = normalizeVaultPath(node.path);
    if (node.isDir) {
      const isExpanded = expandedDirs[normPath] ?? true;
      const isDropOver = dropTargetDir === normPath;
      return (
        <div
          key={normPath}
          className={`ambra-tree-folder${isDropOver ? " is-drop-target" : ""}`}
          onDragOver={(e) => {
            if (!draggedDocPath) return;
            e.preventDefault();
            e.stopPropagation();
            setDropTargetDir(normPath);
          }}
          onDragLeave={(e) => {
            e.stopPropagation();
            if (dropTargetDir === normPath) setDropTargetDir(null);
          }}
          onDrop={(e) => {
            e.preventDefault();
            e.stopPropagation();
            const src =
              draggedDocPath || e.dataTransfer.getData("text/plain").trim();
            setDraggedDocPath(null);
            setDropTargetDir(null);
            if (src) void handleMoveDocToDir(src, normPath);
          }}
        >
          <div className="ambra-tree-row-wrap">
            <button
              type="button"
              className="ambra-tree-row is-dir"
              style={{ paddingLeft: `${8 + depth * 12}px` }}
              onClick={() => toggleDir(normPath)}
              aria-expanded={isExpanded}
            >
              {isExpanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
              <Folder size={14} className="ambra-tree-icon" />
              <span className="ambra-tree-label">{node.name}</span>
            </button>
            <div className="ambra-tree-actions">
              <button
                type="button"
                className="ambra-tree-action-btn"
                aria-label={`重命名文件夹 ${node.name}`}
                title="重命名文件夹"
                onClick={() => {
                  setRenameIsFolder(true);
                  setRenameTarget(normPath);
                  setRenameNextPath(normPath);
                  setUpdateBacklinks(true);
                }}
              >
                <Edit3 size={12} />
              </button>
            </div>
          </div>
          {isExpanded && node.children && node.children.length > 0 && (
            <div className="ambra-tree-children">
              {node.children.map((child) => renderNode(child, depth + 1))}
            </div>
          )}
        </div>
      );
    }

    const isActive = activeTabPath === normPath;
    return (
      <div
        key={normPath}
        className={`ambra-tree-row-wrap${isActive ? " is-active" : ""}`}
        draggable
        onDragStart={(e) => {
          setDraggedDocPath(normPath);
          e.dataTransfer.setData("text/plain", normPath);
          e.dataTransfer.effectAllowed = "move";
        }}
        onDragEnd={() => {
          setDraggedDocPath(null);
          setDropTargetDir(null);
        }}
      >
        <button
          type="button"
          className={`ambra-tree-row is-file${isActive ? " is-active" : ""}`}
          style={{ paddingLeft: `${12 + depth * 12}px` }}
          onClick={() => void handleOpenNote(normPath)}
          title={normPath}
        >
          <FileText size={13} className="ambra-tree-icon" />
          <span className="ambra-tree-label">{node.name}</span>
        </button>
        <div className="ambra-tree-actions">
          <button
            type="button"
            className="ambra-tree-action-btn"
            aria-label={`重命名 ${node.name}`}
            title="重命名笔记"
            onClick={() => {
              setRenameIsFolder(false);
              setRenameTarget(normPath);
              setRenameNextPath(normPath);
              setUpdateBacklinks(true);
            }}
          >
            <Edit3 size={12} />
          </button>
          <button
            type="button"
            className="ambra-tree-action-btn is-danger"
            aria-label={`删除 ${node.name}`}
            title="移至回收站"
            onClick={() => setDeleteTarget(normPath)}
          >
            <Trash2 size={12} />
          </button>
        </div>
      </div>
    );
  };

  return (
    <section
      className={`ambra-file-tree ${className}`.trim()}
      data-testid="vault-file-tree"
      aria-label="Vault 文件树"
    >
      <div className="ambra-file-tree-header">
        <span className="ambra-file-tree-title" title={vaultInfo?.rootPath}>
          {vaultInfo ? vaultInfo.name : "未打开 Vault"}
        </span>
        <div className="ambra-file-tree-toolbar">
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="新建笔记"
            title="新建笔记"
            onClick={() => {
              setCreatingFolder(false);
              setCreatingNote((v) => !v);
            }}
          >
            <FilePlus size={14} />
          </button>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="新建文件夹"
            title="新建文件夹"
            onClick={() => {
              setCreatingNote(false);
              setCreatingFolder((v) => !v);
            }}
          >
            <FolderPlus size={14} />
          </button>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="打开 Vault"
            title="打开 Vault 文件夹"
            onClick={() => void handleOpenVaultPicker()}
          >
            <FolderOpen size={14} />
          </button>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="输入 Vault 路径"
            title="手动输入 Vault 路径"
            onClick={() => {
              setManualVaultPath(vaultInfo?.rootPath ?? "");
              setVaultModalOpen(true);
            }}
          >
            <Edit3 size={13} />
          </button>
        </div>
      </div>

      {sortedTree.length > 0 && (
        <div className="ambra-tree-filter-wrap">
          <Search size={12} className="ambra-tree-filter-icon" />
          <input
            type="text"
            className="ambra-tree-filter-input"
            aria-label="筛选文件树笔记"
            placeholder="筛选笔记..."
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
          />
          {filterText && (
            <button
              type="button"
              className="ambra-tree-filter-clear"
              aria-label="清除文件树筛选"
              onClick={() => setFilterText("")}
            >
              <X size={11} />
            </button>
          )}
        </div>
      )}

      {creatingNote && (
        <form className="ambra-tree-create-form" onSubmit={(e) => void handleCreateNote(e)}>
          <input
            type="text"
            className="ambra-input ambra-input--sm"
            placeholder="例如 Notes/Idea.md"
            aria-label="新笔记路径"
            value={newNotePath}
            onChange={(e) => setNewNotePath(e.target.value)}
            autoFocus
          />
          <div className="ambra-tree-create-actions">
            <Button type="submit" size="sm" variant="primary">
              创建
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => setCreatingNote(false)}
            >
              取消
            </Button>
          </div>
        </form>
      )}

      {creatingFolder && (
        <form
          className="ambra-tree-create-form"
          onSubmit={(e) => void handleCreateFolder(e)}
        >
          <input
            type="text"
            className="ambra-input ambra-input--sm"
            placeholder="例如 Projects/2026"
            aria-label="新文件夹路径"
            value={newFolderPath}
            onChange={(e) => setNewFolderPath(e.target.value)}
            autoFocus
          />
          <div className="ambra-tree-create-actions">
            <Button type="submit" size="sm" variant="primary">
              创建文件夹
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => setCreatingFolder(false)}
            >
              取消
            </Button>
          </div>
        </form>
      )}

      {error && (
        <div className="ambra-inline-error" role="alert">
          {error}
        </div>
      )}

      <div
        className={`ambra-file-tree-list${dropTargetDir === "" ? " is-drop-target" : ""}`}
        onDragOver={(e) => {
          if (!draggedDocPath) return;
          e.preventDefault();
          setDropTargetDir("");
        }}
        onDragLeave={() => {
          if (dropTargetDir === "") setDropTargetDir(null);
        }}
        onDrop={(e) => {
          e.preventDefault();
          const src =
            draggedDocPath || e.dataTransfer.getData("text/plain").trim();
          setDraggedDocPath(null);
          setDropTargetDir(null);
          if (src) void handleMoveDocToDir(src, "");
        }}
      >
        {loading ? (
          <p className="ambra-tree-empty">正在加载 Vault...</p>
        ) : sortedTree.length === 0 ? (
          <div className="ambra-tree-empty">
            <p>暂无 Markdown 笔记</p>
            {!vaultInfo && (
              <Button
                size="sm"
                variant="ghost"
                onClick={() => void handleOpenVaultPicker()}
              >
                打开 Vault
              </Button>
            )}
          </div>
        ) : filteredTree.length === 0 ? (
          <p className="ambra-tree-empty">未找到匹配「{filterText}」的笔记</p>
        ) : (
          filteredTree.map((node) => renderNode(node, 0))
        )}
      </div>

      <Modal
        open={vaultModalOpen}
        onClose={() => setVaultModalOpen(false)}
        title="打开或创建 Vault"
      >
        <form className="ambra-modal-form" onSubmit={(e) => void handleManualVaultSubmit(e)}>
          <label className="ambra-field">
            <span className="ambra-field-label">Vault 目录路径</span>
            <input
              type="text"
              className="ambra-input"
              placeholder="例如 D:/AmbraVault"
              value={manualVaultPath}
              onChange={(e) => setManualVaultPath(e.target.value)}
            />
          </label>
          <label className="ambra-checkbox-row">
            <input
              type="checkbox"
              checked={createIfMissing}
              onChange={(e) => setCreateIfMissing(e.target.checked)}
            />
            <span>若目录不存在则自动创建</span>
          </label>
          <div className="ambra-modal-form-actions">
            <Button type="button" variant="ghost" onClick={() => setVaultModalOpen(false)}>
              取消
            </Button>
            <Button type="submit" variant="primary">
              确认打开
            </Button>
          </div>
        </form>
      </Modal>

      <Modal
        open={renameTarget !== null}
        onClose={() => setRenameTarget(null)}
        title="重命名笔记"
      >
        <form className="ambra-modal-form" onSubmit={(e) => void handleConfirmRename(e)}>
          <label className="ambra-field">
            <span className="ambra-field-label">新路径</span>
            <input
              type="text"
              className="ambra-input"
              aria-label="重命名新路径"
              value={renameNextPath}
              onChange={(e) => setRenameNextPath(e.target.value)}
            />
          </label>
          <label className="ambra-checkbox-row">
            <input
              type="checkbox"
              checked={updateBacklinks}
              onChange={(e) => setUpdateBacklinks(e.target.checked)}
            />
            <span>自动更新全库反向双链（updateBacklinks）</span>
          </label>
          <div className="ambra-modal-form-actions">
            <Button type="button" variant="ghost" onClick={() => setRenameTarget(null)}>
              取消
            </Button>
            <Button type="submit" variant="primary">
              确认重命名
            </Button>
          </div>
        </form>
      </Modal>

      <Modal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        title="确认移至回收站"
        footer={
          <>
            <Button variant="ghost" onClick={() => setDeleteTarget(null)}>
              取消
            </Button>
            <Button variant="danger" onClick={() => void handleConfirmDelete()}>
              移至回收站
            </Button>
          </>
        }
      >
        <p className="ambra-muted-copy">
          确定要将 <strong>{deleteTarget}</strong> 移动到系统回收站并从本地索引中移除吗？
        </p>
      </Modal>
    </section>
  );
};
