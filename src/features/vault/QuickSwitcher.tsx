import React, { useEffect, useMemo, useState } from "react";
import { FilePlus, FileText, Search } from "lucide-react";
import { Modal } from "../../components";
import { normalizeVaultPath, useEditorStore } from "../../stores/editorStore";
import { useVaultStore } from "../../stores/vaultStore";

export interface QuickSwitcherProps {
  open: boolean;
  onClose: () => void;
  onOpenNote?: (path: string) => void;
}

function ensureMd(path: string): string {
  const norm = normalizeVaultPath(path);
  if (!norm) return "";
  return norm.toLowerCase().endsWith(".md") ? norm : `${norm}.md`;
}

export const QuickSwitcher: React.FC<QuickSwitcherProps> = ({
  open,
  onClose,
  onOpenNote,
}) => {
  const allNotePaths = useVaultStore((s) => s.allNotePaths);
  const createDoc = useVaultStore((s) => s.createDoc);
  const openDoc = useEditorStore((s) => s.openDoc);

  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);

  const filteredPaths = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return allNotePaths.slice(0, 30);
    return allNotePaths
      .filter((p) => p.toLowerCase().includes(q))
      .slice(0, 30);
  }, [allNotePaths, query]);

  const missingCandidate = useMemo(() => {
    const trimmed = query.trim();
    if (!trimmed) return null;
    const candidate = ensureMd(trimmed);
    const exists = allNotePaths.some(
      (p) => p.toLowerCase() === candidate.toLowerCase(),
    );
    return exists ? null : candidate;
  }, [allNotePaths, query]);

  const totalOptions = filteredPaths.length + (missingCandidate ? 1 : 0);

  useEffect(() => {
    if (open) {
      setQuery("");
      setSelectedIndex(0);
    }
  }, [open]);

  useEffect(() => {
    setSelectedIndex((prev) => {
      if (totalOptions === 0) return 0;
      return Math.min(prev, totalOptions - 1);
    });
  }, [totalOptions]);

  const handlePickExisting = async (path: string) => {
    await openDoc(path);
    onOpenNote?.(path);
    onClose();
  };

  const handleCreateMissing = async (targetPath: string) => {
    const title = (targetPath.split("/").pop() ?? targetPath).replace(
      /\.md$/i,
      "",
    );
    const receipt = await createDoc(targetPath, `# ${title}\n\n`);
    if (receipt) {
      await openDoc(receipt.path);
      onOpenNote?.(receipt.path);
      onClose();
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) {
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (totalOptions > 0) {
        setSelectedIndex((prev) => (prev + 1) % totalOptions);
      }
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (totalOptions > 0) {
        setSelectedIndex((prev) => (prev - 1 + totalOptions) % totalOptions);
      }
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      if (selectedIndex < filteredPaths.length) {
        void handlePickExisting(filteredPaths[selectedIndex]);
      } else if (missingCandidate) {
        void handleCreateMissing(missingCandidate);
      }
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title="快速切换笔记 (Ctrl+O)"
      className="ambra-quick-switcher-modal"
    >
      <div className="ambra-quick-switcher" data-testid="quick-switcher">
        <div className="ambra-search-input-wrap">
          <Search size={15} className="ambra-search-icon" />
          <input
            type="text"
            className="ambra-input"
            placeholder="输入笔记名称或路径，回车打开或创建..."
            aria-label="快速切换搜索输入"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            onKeyDown={handleKeyDown}
            autoFocus
          />
        </div>

        <ul className="ambra-switcher-list" role="listbox" aria-label="匹配笔记列表">
          {filteredPaths.map((path, index) => (
            <li key={path}>
              <button
                type="button"
                role="option"
                aria-selected={selectedIndex === index}
                className={`ambra-switcher-item${selectedIndex === index ? " is-selected" : ""}`}
                onClick={() => void handlePickExisting(path)}
              >
                <FileText size={14} />
                <span className="ambra-switcher-path">{path}</span>
              </button>
            </li>
          ))}

          {missingCandidate && (
            <li>
              <button
                type="button"
                role="option"
                aria-selected={selectedIndex === filteredPaths.length}
                className={`ambra-switcher-item is-create${selectedIndex === filteredPaths.length ? " is-selected" : ""}`}
                onClick={() => void handleCreateMissing(missingCandidate)}
              >
                <FilePlus size={14} />
                <span>创建新笔记：{missingCandidate}</span>
              </button>
            </li>
          )}

          {totalOptions === 0 && (
            <li className="ambra-switcher-empty">输入关键词以筛选或创建笔记</li>
          )}
        </ul>
      </div>
    </Modal>
  );
};
