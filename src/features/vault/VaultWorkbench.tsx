import React, { useMemo, useRef, useState } from "react";
import {
  Bold,
  BookOpen,
  CheckCircle2,
  Code,
  Code2,
  Columns2,
  Eye,
  FileCode2,
  FilePlus,
  Heading1,
  Heading2,
  Heading3,
  Highlighter,
  Italic,
  Link,
  Link2,
  ListTodo,
  Maximize2,
  Minimize2,
  Minus,
  PanelRight,
  PanelRightOpen,
  Pin,
  Plus,
  Quote,
  Save,
  Search,
  ShieldOff,
  Sigma,
  Sparkles,
  Strikethrough,
  Table,
  Type,
  X,
} from "lucide-react";
import { Button, toast } from "../../components";
import {
  type EditorCursorPosition,
  type EditorJumpRequest,
  type EditorMeasureMode,
  MarkdownEditor,
  type MarkdownEditorHandle,
} from "../../editor/MarkdownEditor";
import type { MarkdownFormatAction } from "../../editor/markdownFormatting";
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
  zenMode?: boolean;
  onToggleZenMode?: () => void;
  cabinCollapsed?: boolean;
  onExpandCabin?: () => void;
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

const MEASURE_ORDER: EditorMeasureMode[] = ["wide", "standard", "full"];
const MEASURE_LABELS: Record<EditorMeasureMode, string> = {
  standard: "标准",
  wide: "宽幅",
  full: "全宽",
};

const FORMAT_ITEMS: {
  action: MarkdownFormatAction;
  label: string;
  shortcut?: string;
  icon: React.ReactNode;
}[] = [
  { action: "h1", label: "一级标题", icon: <Heading1 size={13} /> },
  { action: "h2", label: "二级标题", icon: <Heading2 size={13} /> },
  { action: "h3", label: "三级标题", icon: <Heading3 size={13} /> },
  { action: "bold", label: "加粗", shortcut: "Ctrl+B", icon: <Bold size={13} /> },
  { action: "italic", label: "斜体", shortcut: "Ctrl+I", icon: <Italic size={13} /> },
  { action: "strikethrough", label: "删除线", shortcut: "Ctrl+Shift+X", icon: <Strikethrough size={13} /> },
  { action: "highlight", label: "高亮", shortcut: "Ctrl+Shift+H", icon: <Highlighter size={13} /> },
  { action: "inline-code", label: "行内代码", shortcut: "Ctrl+E", icon: <Code size={13} /> },
  { action: "link", label: "超链接", shortcut: "Ctrl+K", icon: <Link size={13} /> },
  { action: "math", label: "数学公式", icon: <Sigma size={13} /> },
  { action: "todo", label: "待办任务", shortcut: "Ctrl+L", icon: <ListTodo size={13} /> },
  { action: "quote", label: "引用段落", icon: <Quote size={13} /> },
  { action: "callout", label: "提示卡片 Callout", icon: <Sparkles size={13} /> },
  { action: "wikilink", label: "双向链接", icon: <Link2 size={13} /> },
  { action: "code-block", label: "代码块", icon: <FileCode2 size={13} /> },
  { action: "table", label: "插入表格", icon: <Table size={13} /> },
  { action: "divider", label: "分割线", icon: <Minus size={13} /> },
];

export const VaultWorkbench: React.FC<VaultWorkbenchProps> = ({
  theme = "light",
  zenMode = false,
  onToggleZenMode,
  cabinCollapsed = false,
  onExpandCabin,
  onOpenQuickSwitcher,
  onSearchTag,
}) => {
  const vaultInfo = useVaultStore((s) => s.vaultInfo);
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

  const editorRef = useRef<MarkdownEditorHandle | null>(null);
  const [inspectorOpen, setInspectorOpen] = useState<boolean>(() => {
    if (typeof window === "undefined") return true;
    const isJsdom = /jsdom/i.test(window.navigator?.userAgent ?? "");
    return isJsdom || window.innerWidth >= 1640;
  });
  const [inspectorLayout, setInspectorLayout] = useState<"float" | "dock">(
    "float",
  );
  const [measure, setMeasure] = useState<EditorMeasureMode>("wide");
  const [formatBarOpen, setFormatBarOpen] = useState(true);
  const [selectedHeading, setSelectedHeading] = useState<EditorHeading | null>(
    null,
  );
  const [jumpRequest, setJumpRequest] = useState<EditorJumpRequest | null>(
    null,
  );
  const [cursorPos, setCursorPos] = useState<EditorCursorPosition>({
    line: 1,
    col: 1,
    selectedChars: 0,
  });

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
          <button
            type="button"
            className="ambra-icon-btn ambra-tab-new-btn"
            aria-label="快速新建笔记"
            title="新建笔记"
            onClick={() => void handleQuickNewNote()}
          >
            <Plus size={14} />
          </button>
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

          <button
            type="button"
            className="ambra-topbar-shortcut"
            aria-label="切换排版宽度"
            title={`当前行宽：${MEASURE_LABELS[measure]}（点击切换 标准 / 宽幅 / 全宽）`}
            onClick={() =>
              setMeasure((curr) => {
                const idx = MEASURE_ORDER.indexOf(curr);
                return MEASURE_ORDER[(idx + 1) % MEASURE_ORDER.length];
              })
            }
          >
            <Columns2 size={12} />
            <span>{MEASURE_LABELS[measure]}</span>
          </button>

          {activeTabPath && viewMode !== "reading" && (
            <button
              type="button"
              className={`ambra-icon-btn${formatBarOpen ? " is-active" : ""}`}
              aria-label={formatBarOpen ? "收起格式工具栏" : "展开格式工具栏"}
              title="Markdown 快捷排版工具栏"
              onClick={() => setFormatBarOpen((v) => !v)}
            >
              <Type size={14} />
            </button>
          )}

          {onOpenQuickSwitcher && (
            <button
              type="button"
              className="ambra-topbar-shortcut"
              aria-label="快速切换笔记"
              title="快速搜索切换笔记 (Ctrl+O)"
              onClick={onOpenQuickSwitcher}
            >
              <Search size={12} />
              <span>Ctrl+O</span>
            </button>
          )}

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

          {onToggleZenMode && (
            <button
              type="button"
              className={`ambra-icon-btn${zenMode ? " is-active" : ""}`}
              aria-label="切换专注写作模式"
              title={zenMode ? "退出专注模式 (Ctrl+Shift+Z)" : "专注写作模式 (Ctrl+Shift+Z)"}
              aria-pressed={zenMode}
              onClick={onToggleZenMode}
            >
              {zenMode ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            </button>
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

          {cabinCollapsed && onExpandCabin && (
            <button
              type="button"
              className="ambra-icon-btn"
              aria-label="展开陪伴舱"
              title="展开右侧陪伴舱"
              onClick={onExpandCabin}
            >
              <PanelRightOpen size={15} />
            </button>
          )}
        </div>
      </div>

      {/* Editor + Floating / Dockable Glass Inspector */}
      <div
        className="ambra-workbench-body"
        data-inspector-layout={inspectorLayout}
      >
        <div className="ambra-workbench-editor-pane">
          {activeTabPath ? (
            <>
              {viewMode !== "reading" && formatBarOpen && (
                <div
                  className="ambra-format-ribbon"
                  role="toolbar"
                  aria-label="Markdown 快捷排版栏"
                  data-testid="markdown-format-ribbon"
                >
                  <div className="ambra-format-ribbon-actions">
                    {FORMAT_ITEMS.map((item) => (
                      <button
                        key={item.action}
                        type="button"
                        className="ambra-format-btn"
                        aria-label={`格式：${item.label}`}
                        title={
                          item.shortcut
                            ? `${item.label} (${item.shortcut})`
                            : item.label
                        }
                        onClick={() => editorRef.current?.applyFormat(item.action)}
                      >
                        {item.icon}
                      </button>
                    ))}
                  </div>
                  <span className="ambra-format-hint">
                    行首输入 <code>/</code> 呼出快捷块菜单
                  </span>
                </div>
              )}

              <MarkdownEditor
                ref={editorRef}
                docPath={activeTabPath}
                vaultRootPath={vaultInfo?.rootPath ?? null}
                content={activeContent}
                viewMode={viewMode}
                theme={theme}
                measure={measure}
                allNotePaths={allNotePaths}
                jumpToLine={jumpRequest}
                onChange={(nextContent) => updateDraft(activeTabPath, nextContent)}
                onSave={() => saveDoc(activeTabPath)}
                onCursorChange={setCursorPos}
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
                  {viewMode !== "reading" && (
                    <>
                      <span data-testid="editor-cursor-pos">
                        行 {cursorPos.line}, 列 {cursorPos.col}
                        {cursorPos.selectedChars > 0
                          ? ` (已选 ${cursorPos.selectedChars})`
                          : ""}
                      </span>
                      <span>·</span>
                    </>
                  )}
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
            data-layout={inspectorLayout}
            data-testid="workbench-inspector"
            aria-label="笔记大纲与双链检查器"
          >
            <div className="ambra-inspector-toolbar">
              <span className="ambra-inspector-toolbar-title">大纲与双链</span>
              <div className="ambra-inspector-toolbar-btns">
                <button
                  type="button"
                  className={`ambra-icon-btn${inspectorLayout === "dock" ? " is-active" : ""}`}
                  aria-label={
                    inspectorLayout === "float" ? "固定停靠检查器" : "切换为悬浮抽屉"
                  }
                  title={
                    inspectorLayout === "float"
                      ? "固定并排停靠（适合超宽屏）"
                      : "切换为悬浮玻璃抽屉（不挤压正文宽度）"
                  }
                  onClick={() =>
                    setInspectorLayout((m) => (m === "float" ? "dock" : "float"))
                  }
                >
                  <Pin size={12} />
                </button>
                <button
                  type="button"
                  className="ambra-icon-btn"
                  aria-label="关闭检查器"
                  onClick={() => setInspectorOpen(false)}
                >
                  <X size={13} />
                </button>
              </div>
            </div>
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
