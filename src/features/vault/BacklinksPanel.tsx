import React from "react";
import { ArrowDownLeft, ArrowUpRight, Hash } from "lucide-react";
import { useEditorStore } from "../../stores/editorStore";

export interface BacklinksPanelProps {
  onOpenNote?: (path: string) => void;
  onSearchTag?: (tag: string) => void;
}

export const BacklinksPanel: React.FC<BacklinksPanelProps> = ({
  onOpenNote,
  onSearchTag,
}) => {
  const activeTabPath = useEditorStore((s) => s.activeTabPath);
  const docsByPath = useEditorStore((s) => s.docsByPath);
  const openDoc = useEditorStore((s) => s.openDoc);
  const resolveWikilinkTarget = useEditorStore((s) => s.resolveWikilinkTarget);

  const doc = activeTabPath ? docsByPath[activeTabPath] : undefined;

  if (!doc) {
    return (
      <section className="ambra-inspector-section" data-testid="backlinks-panel">
        <h3 className="ambra-inspector-heading">双链与标签</h3>
        <p className="ambra-inspector-empty">打开一篇笔记以查看反向链接与出链。</p>
      </section>
    );
  }

  const handleOpenBacklink = async (sourcePath: string) => {
    await openDoc(sourcePath);
    onOpenNote?.(sourcePath);
  };

  const handleOpenOutlink = async (targetRaw: string, targetPath: string | null) => {
    if (targetPath) {
      await openDoc(targetPath);
      onOpenNote?.(targetPath);
      return;
    }
    const resolved = await resolveWikilinkTarget(targetRaw);
    if (resolved) {
      onOpenNote?.(resolved);
    }
  };

  return (
    <section className="ambra-inspector-section" data-testid="backlinks-panel">
      <div className="ambra-inspector-block">
        <h3 className="ambra-inspector-heading">
          <Hash size={13} />
          <span>标签 ({doc.tags.length})</span>
        </h3>
        {doc.tags.length === 0 ? (
          <p className="ambra-inspector-empty">暂无标签</p>
        ) : (
          <div className="ambra-tag-list">
            {doc.tags.map((tag) =>
              onSearchTag ? (
                <button
                  key={tag}
                  type="button"
                  className="ambra-chip is-interactive"
                  title={`在混合检索中查找 #${tag}`}
                  onClick={() => onSearchTag(tag)}
                >
                  #{tag}
                </button>
              ) : (
                <span key={tag} className="ambra-chip">
                  #{tag}
                </span>
              ),
            )}
          </div>
        )}
      </div>

      <div className="ambra-inspector-block">
        <h3 className="ambra-inspector-heading">
          <ArrowDownLeft size={13} />
          <span>反向链接 ({doc.backlinks.length})</span>
        </h3>
        {doc.backlinks.length === 0 ? (
          <p className="ambra-inspector-empty">暂无反向链接</p>
        ) : (
          <ul className="ambra-inspector-list">
            {doc.backlinks.map((hit, idx) => (
              <li key={`${hit.sourcePath}-${idx}`}>
                <button
                  type="button"
                  className="ambra-inspector-item"
                  onClick={() => void handleOpenBacklink(hit.sourcePath)}
                >
                  <span className="ambra-inspector-item-title">
                    {hit.sourceTitle || hit.sourcePath}
                  </span>
                  <span className="ambra-inspector-item-sub">
                    {`[[${hit.targetRaw}${hit.alias ? `|${hit.alias}` : ""}]]`}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      <div className="ambra-inspector-block">
        <h3 className="ambra-inspector-heading">
          <ArrowUpRight size={13} />
          <span>出链 ({doc.outlinks.length})</span>
        </h3>
        {doc.outlinks.length === 0 ? (
          <p className="ambra-inspector-empty">暂无出链</p>
        ) : (
          <ul className="ambra-inspector-list">
            {doc.outlinks.map((out, idx) => (
              <li key={`${out.targetRaw}-${idx}`}>
                <button
                  type="button"
                  className={`ambra-inspector-item${out.targetPath ? "" : " is-ghost"}`}
                  onClick={() =>
                    void handleOpenOutlink(out.targetRaw, out.targetPath)
                  }
                >
                  <span className="ambra-inspector-item-title">
                    {out.alias ?? out.targetRaw}
                  </span>
                  <span className="ambra-inspector-item-sub">
                    {out.targetPath ?? "未创建 · 点击新建"}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
};
