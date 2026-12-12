import React from "react";
import { ListTree } from "lucide-react";
import { type EditorHeading, useEditorStore } from "../../stores/editorStore";

export interface OutlinePanelProps {
  onSelectHeading?: (heading: EditorHeading) => void;
}

export const OutlinePanel: React.FC<OutlinePanelProps> = ({
  onSelectHeading,
}) => {
  const headings = useEditorStore((s) => s.headings);
  const activeTabPath = useEditorStore((s) => s.activeTabPath);

  return (
    <section className="ambra-inspector-section" data-testid="outline-panel">
      <h3 className="ambra-inspector-heading">
        <ListTree size={13} />
        <span>大纲目录 ({headings.length})</span>
      </h3>

      {!activeTabPath ? (
        <p className="ambra-inspector-empty">未打开笔记</p>
      ) : headings.length === 0 ? (
        <p className="ambra-inspector-empty">当前笔记暂无标题</p>
      ) : (
        <ul className="ambra-outline-list">
          {headings.map((heading, idx) => (
            <li key={`${heading.line}-${idx}`}>
              <button
                type="button"
                className="ambra-outline-item"
                style={{ paddingLeft: `${8 + (heading.level - 1) * 12}px` }}
                onClick={() => onSelectHeading?.(heading)}
              >
                <span className="ambra-outline-text">{heading.text}</span>
                <span className="ambra-outline-line">L{heading.line}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
};
