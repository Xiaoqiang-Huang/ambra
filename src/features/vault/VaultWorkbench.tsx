import React, { useMemo, useState } from "react";
import {
  BookOpen,
  CheckCircle2,
  Code2,
  Eye,
  FilePlus,
  PanelRight,
  Save,
  Search,
  ShieldOff,
  X,
} from "lucide-react";
import { Button, toast } from "../../components";
import {
  type EditorJumpRequest,
  MarkdownEditor,
} from "../../editor/MarkdownEditor";
import { vaultSaveAttachment } from "../../lib/ipc";
import {
  type EditorHeading,
  type EditorViewMode,
  pathStem,
  useEditorStore,
} from "../../stores/editorStore";
import { useVaultStore } from "../../stores/vaultStore";
import { BacklinksPanel } from "./BacklinksPanel";
import { OutlinePanel } from "./OutlinePanel";

export interface VaultWorkbenchProps {
  theme?: "light" | "dark";
  onOpenQuickSwitcher?: () => void;
  onSearchTag?: (tag: string) => void;
}

function computeContentMetrics(text: string): {
  words: number;
  lines: number;
  readMinutes: number;
} {
  if (!text) return { words: 0, lines: 1, readMinutes: 1 };
  const lines = text.split(/\r?\n/).length;
  const cjkCount = (text.match(/[\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af]/g) ?? []).length;
  const latinWords = (
    text
      .replace(/[\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af]/g, " ")
      .match(/[A-Za-z0-9_'-]+/g) ?? []
  ).length;
  const words = cjkCount + latinWords;
  const readMinutes = Math.max(1, Math.ceil(words / 320));
  return { words, lines, readMinutes };
}

const VIEW_MODES: { id: EditorViewMode; label: string; icon: React.ReactNode }[] = [
  { id: "live-preview", label: "实时预览", icon: <Eye size={13} /> },
  { id: "source", label: "源码", icon: <Code2 size={13} /> },
  { id: "reading", label: "阅读", icon: <BookOpen size={13} /> },
];

export const VaultWorkbench: React.FC<VaultWorkbenchProps> = ({
  theme = "light",
  onOpenQuickSwitcher,
  onSearchTag,
}) => {
  const allNotePaths = useVaultStore((s) => s.allNotePaths);
  const createDoc = useVaultStore((s) => s.createDoc);

  const openTabs = useEditorStore((s) => s.openTabs);
  const activeTabPath = useEditorStore((s) => s.activeTabPath);
  const docsByPath = useEditorStore((s) => s.docsByPath);
  const draftsByPath = useEditorStore((s) => s.draftsByPath);
  const dirtyByPath = useEditorStore((s) => s.dirtyByPath);
  const viewMode = useEditorStore((s) => s.viewMode);
  const saving = useEditorStore((s) => s.saving);
  const setActiveTab = useEditorStore((s) => s.setActiveTab);
  const closeTab = useEditorStore((s) => s.closeTab);
  const updateDraft = useEditorStore((s) => s.updateDraft);
  const saveDoc = useEditorStore((s) => s.saveDoc);
  const setViewMode = useEditorStore((s) => s.setViewMode);
  const openDoc = useEditorStore((s) => s.openDoc);
  const resolveWikilinkTarget = useEditorStore((s) => s.resolveWikilinkTarget);

  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [selectedHeading, setSelectedHeading] = useState<EditorHeading | null>(
    null,
  );
  const [jumpRequest, setJumpRequest] = useState<EditorJumpRequest | null>(
    null,
  );

  const activeDoc = activeTabPath ? docsByPath[activeTabPath] : undefined;
  const activeContent = activeTabPath
    ? (draftsByPath[activeTabPath] ?? activeDoc?.content ?? "")
    : "";
  const isActiveDirty = Boolean(activeTabPath && dirtyByPath[activeTabPath]);
  const docMetrics = useMemo(
    () => computeContentMetrics(activeContent),
    [activeContent],
  );

  const handleQuickNewNote = async () => {
    const stamp = new Date().toISOString().slice(0, 10);
    const candidate = `Inbox/Note-${stamp}-${Math.floor(Math.random() * 1000)}.md`;
    const receipt = await createDoc(candidate, `# 新建笔记\n\n`);
    if (receipt) {
      await openDoc(receipt.path);
    }
  };

  return (
    <div className="ambra-vault-workbench" data-testid="vault-workbench">
      {/* Multi-tab bar & mode controls */}
      <div className="ambra-workbench-bar">
        <div className="ambra-tab-strip" role="tablist" aria-label="已打开笔记标签页">
          {openTabs.map((tabPath) => {
            const isActive = tabPath === activeTabPath;
            const isDirty = Boolean(dirtyByPath[tabPath]);
            const label = docsByPath[tabPath]?.title || pathStem(tabPath);
            return (
              <div
                key={tabPath}
                className={`ambra-doc-tab${isActive ? " is-active" : ""}`}
                role="tab"
                aria-selected={isActive}
              >
                <button
                  type="button"
                  className="ambra-doc-tab-btn"
                  title={tabPath}
                  onClick={() => void setActiveTab(tabPath)}
                >
                  {isDirty && (
                    <span
                      className="ambra-dirty-dot"
                      aria-label="未保存修改"
                      data-testid={`dirty-dot-${tabPath}`}
                    />
                  )}
                  <span className="ambra-doc-tab-label">{label}</span>
                </button>
                <button
                  type="button"
                  className="ambra-doc-tab-close"
                  aria-label={`关闭标签 ${label}`}
                  onClick={() => void closeTab(tabPath)}
                >
                  <X size={12} />
                </button>
              </div>
            );
          })}
        </div>

        <div className="ambra-workbench-tools">
          <div className="ambra-segmented" role="group" aria-label="编辑器视图模式">
            {VIEW_MODES.map((m) => (
              <button
                key={m.id}
                type="button"
                className={`ambra-segmented-btn${viewMode === m.id ? " is-active" : ""}`}
                aria-pressed={viewMode === m.id}
                onClick={() => setViewMode(m.id)}
              >
                {m.icon}
                <span>{m.label}</span>
              </button>
            ))}
          </div>

          {activeTabPath && (
            <Button
              size="sm"
              variant="ghost"
              icon={<Save size={13} />}
              loading={saving}
              onClick={() => void saveDoc(activeTabPath)}
            >
              保存
            </Button>
          )}

          <button
            type="button"
            className={`ambra-icon-btn${inspectorOpen ? " is-active" : ""}`}
            aria-label={inspectorOpen ? "收起大纲与双链" : "展开大纲与双链"}
            title="大纲与双链检查器"
            onClick={() => setInspectorOpen((v) => !v)}
          >
            <PanelRight size={15} />
          </button>
        </div>
      </div>

      {/* Editor + Collapsible Right Inspector */}
      <div className="ambra-workbench-body">
        <div className="ambra-workbench-editor-pane">
          {activeTabPath ? (
            <>
              <MarkdownEditor
                docPath={activeTabPath}
                content={activeContent}
                viewMode={viewMode}
                theme={theme}
                allNotePaths={allNotePaths}
                jumpToLine={jumpRequest}
                onChange={(nextContent) => updateDraft(activeTabPath, nextContent)}
                onSave={() => saveDoc(activeTabPath)}
                onOpenWikilink={(target) => {
                  void resolveWikilinkTarget(target);
                }}
                onSaveAttachment={async (fileName, bytesBase64) => {
                  const receipt = await vaultSaveAttachment(
                    activeTabPath,
                    fileName,
                    bytesBase64,
                  );
                  toast.success(`已保存附件 ${receipt.relPath}`);
                  return receipt;
                }}
              />
              <footer
                className="ambra-editor-statusbar"
                data-testid="editor-statusbar"
                aria-label="当前文档状态栏"
              >
                <div className="ambra-editor-statusbar-left">
                  <span className="ambra-statusbar-path">{activeTabPath}</span>
                  {activeDoc?.aiExcluded && (
                    <span
                      className="ambra-statusbar-privacy"
                      title="已标记 ai_exclude / #private，AI 与屏幕感知不会读取此文档"
                    >
                      <ShieldOff size={11} />
                      <span>AI 隐私排除</span>
                    </span>
                  )}
                </div>
                <div className="ambra-editor-statusbar-right">
                  <span>{docMetrics.words} 字</span>
                  <span>·</span>
                  <span>{docMetrics.lines} 行</span>
                  <span>·</span>
                  <span>约 {docMetrics.readMinutes} 分钟阅读</span>
                  <span>·</span>
                  <span
                    className={`ambra-statusbar-sync${isActiveDirty ? " is-dirty" : ""}`}
                  >
                    {saving ? (
                      "保存中..."
                    ) : isActiveDirty ? (
                      "未保存 (Ctrl+S)"
                    ) : (
                      <>
                        <CheckCircle2 size={11} />
                        <span>已同步本地</span>
                      </>
                    )}
                  </span>
                </div>
              </footer>
            </>
          ) : (
            <article className="ambra-gallery-paper" data-testid="workbench-empty-state">
              <div className="ambra-chip is-purple">Ambra 工作台 · M1</div>
              <h1 className="ambra-paper-title">选择或创建一篇本地笔记</h1>
              <p className="ambra-muted-copy">
                支持 Obsidian 风格 Live Preview、双向链接自动补全与重命名全库同步、任务勾选与剪贴板图片粘贴。
              </p>
              <div className="ambra-empty-actions">
                <Button
                  variant="primary"
                  icon={<FilePlus size={15} />}
                  onClick={() => void handleQuickNewNote()}
                >
                  新建笔记
                </Button>
                {onOpenQuickSwitcher && (
                  <Button
                    variant="ghost"
                    icon={<Search size={15} />}
                    onClick={onOpenQuickSwitcher}
                  >
                    快速切换 (Ctrl+O)
                  </Button>
                )}
              </div>
            </article>
          )}
        </div>

        {inspectorOpen && (
          <aside
            className="ambra-workbench-inspector"
            data-testid="workbench-inspector"
            aria-label="笔记大纲与双链检查器"
          >
            {selectedHeading && (
              <div className="ambra-inspector-jump-hint" data-testid="selected-heading-hint">
                定位至 L{selectedHeading.line}: {selectedHeading.text}
              </div>
            )}
            <OutlinePanel
              onSelectHeading={(heading) => {
                setSelectedHeading(heading);
                setJumpRequest((prev) => ({
                  line: heading.line,
                  nonce: (prev?.nonce ?? 0) + 1,
                }));
              }}
            />
            <BacklinksPanel onSearchTag={onSearchTag} />
          </aside>
        )}
      </div>
    </div>
  );
};
