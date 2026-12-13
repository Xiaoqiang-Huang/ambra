import type {
  Completion,
  CompletionContext,
  CompletionResult,
  CompletionSource,
} from "@codemirror/autocomplete";
import type { EditorView } from "@codemirror/view";

interface SlashTemplate {
  label: string;
  detail: string;
  info: string;
  insert: string | (() => string);
  cursorOffsetFromEnd?: number;
}

const SLASH_TEMPLATES: SlashTemplate[] = [
  {
    label: "/h1",
    detail: "一级标题",
    info: "插入 Markdown H1 标题",
    insert: "# ",
  },
  {
    label: "/h2",
    detail: "二级标题",
    info: "插入 Markdown H2 章节标题",
    insert: "## ",
  },
  {
    label: "/h3",
    detail: "三级标题",
    info: "插入 Markdown H3 子标题",
    insert: "### ",
  },
  {
    label: "/todo",
    detail: "待办任务",
    info: "插入可交互勾选任务项",
    insert: "- [ ] ",
  },
  {
    label: "/bullet",
    detail: "无序列表",
    info: "插入列表项",
    insert: "- ",
  },
  {
    label: "/quote",
    detail: "引用块",
    info: "插入人文衬线引用段落",
    insert: "> ",
  },
  {
    label: "/callout",
    detail: "提示卡片 Callout",
    info: "插入高亮提示块",
    insert: "> [!NOTE] 核心要点\n> ",
  },
  {
    label: "/tip",
    detail: "技巧提示 TIP",
    info: "插入绿色技巧提示卡片",
    insert: "> [!TIP] 实用技巧\n> ",
  },
  {
    label: "/warning",
    detail: "风险警示 WARNING",
    info: "插入警示卡片",
    insert: "> [!WARNING] 注意事项\n> ",
  },
  {
    label: "/math",
    detail: "公式块 LaTeX",
    info: "插入居中数学公式块",
    insert: "$$\nE = mc^2\n$$",
    cursorOffsetFromEnd: 3,
  },
  {
    label: "/image",
    detail: "插入图片",
    info: "插入本地或网络图片语法（也可直接 Ctrl+V 粘贴截图）",
    insert: "![图片描述](Attachments/)",
    cursorOffsetFromEnd: 1,
  },
  {
    label: "/code",
    detail: "代码块",
    info: "插入围栏代码块",
    insert: "```ts\n\n```",
    cursorOffsetFromEnd: 4,
  },
  {
    label: "/table",
    detail: "三列表格",
    info: "插入标准 Markdown 表格模板",
    insert:
      "| 模块 | 状态 | 说明 |\n| :--- | :--- | :--- |\n| 核心项 | 进行中 |  |",
    cursorOffsetFromEnd: 2,
  },
  {
    label: "/link",
    detail: "双向链接 [[]]",
    info: "插入本地笔记双链引用",
    insert: "[[]]",
    cursorOffsetFromEnd: 2,
  },
  {
    label: "/divider",
    detail: "分割线",
    info: "插入章节水平分割线",
    insert: "---\n",
  },
  {
    label: "/today",
    detail: "今日日期",
    info: "插入当前本地日期 YYYY-MM-DD",
    insert: () => new Date().toISOString().slice(0, 10),
  },
];

/**
 * CodeMirror 6 `/` slash-command completion source (activates at line start or after whitespace).
 */
export function createSlashCommandCompletionSource(): CompletionSource {
  return (context: CompletionContext): CompletionResult | null => {
    const line = context.state.doc.lineAt(context.pos);
    const beforeCursor = line.text.slice(0, context.pos - line.from);
    const match = beforeCursor.match(/(?:^|\s)(\/[a-zA-Z0-9-]*)$/);
    if (!match) {
      return null;
    }

    const token = match[1];
    const from = context.pos - token.length;
    const query = token.toLowerCase();

    const options: Completion[] = SLASH_TEMPLATES.filter(
      (item) =>
        item.label.startsWith(query) ||
        item.detail.toLowerCase().includes(query.slice(1)),
    ).map((item) => ({
      label: item.label,
      detail: item.detail,
      info: item.info,
      type: "keyword",
      apply: (view: EditorView, _completion: Completion, fromPos: number, toPos: number) => {
        const text =
          typeof item.insert === "function" ? item.insert() : item.insert;
        const anchor =
          fromPos + text.length - (item.cursorOffsetFromEnd ?? 0);
        view.dispatch({
          changes: { from: fromPos, to: toPos, insert: text },
          selection: { anchor },
        });
        view.focus();
      },
    }));

    if (options.length === 0) {
      return null;
    }

    return {
      from,
      options,
      validFor: /^\/[a-zA-Z0-9-]*$/,
    };
  };
}
