import { convertFileSrc } from "@tauri-apps/api/core";
import { syntaxTree } from "@codemirror/language";
import type { Range } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { selectionTouchesLine } from "./livePreviewPlugin";

const IMAGE_EXT_RE = /\.(png|jpe?g|gif|webp|svg|bmp|avif)$/i;

export interface ParsedImageToken {
  from: number;
  to: number;
  rawTarget: string;
  alt: string;
  widthPx?: number;
}

/**
 * Resolves a Markdown image link or Obsidian `![[image.png]]` embed to a renderable `<img>` URL.
 */
export function resolveVaultImageSrc(
  rawTarget: string,
  vaultRootPath?: string | null,
  docPath?: string,
): string {
  const cleaned = rawTarget.trim().replace(/^<|>$/g, "");
  if (!cleaned) return "";
  if (/^(https?:|data:|blob:|asset:|tauri:)/i.test(cleaned)) {
    return cleaned;
  }

  let normalized = cleaned.replace(/\\/g, "/");
  if (normalized.startsWith("./") && docPath) {
    const dir = docPath.replace(/\\/g, "/").split("/").slice(0, -1).join("/");
    normalized = dir ? `${dir}/${normalized.slice(2)}` : normalized.slice(2);
  } else if (normalized.startsWith("/")) {
    normalized = normalized.slice(1);
  } else if (!normalized.includes("/") && IMAGE_EXT_RE.test(normalized)) {
    // Ambra saves pasted/dropped images to `Attachments/<file>` and embeds as `![[<file>]]`.
    normalized = `Attachments/${normalized}`;
  }

  const root = vaultRootPath?.trim();
  if (!root) {
    return normalized;
  }

  const sep = root.includes("\\") ? "\\" : "/";
  const trimmedRoot = root.replace(/[\\/]+$/, "");
  const joined = `${trimmedRoot}${sep}${normalized.replace(/\//g, sep)}`;
  try {
    return convertFileSrc(joined);
  } catch {
    return normalized;
  }
}

export function extractLineImages(lineText: string, lineFrom: number): ParsedImageToken[] {
  const results: ParsedImageToken[] = [];
  // Matches `![alt](path)` or `![[file.png]]` / `![[file.png|360]]`
  const combined =
    /!\[([^\]\n]*)\]\(([^)\n]+)\)|!\[\[([^\]|\n]+?)(?:\|([^\]\n]+))?\]\]/g;
  let match: RegExpExecArray | null;
  while ((match = combined.exec(lineText)) !== null) {
    const from = lineFrom + match.index;
    const to = from + match[0].length;
    if (match[2] !== undefined) {
      // Standard Markdown image ![alt](target)
      const rawAlt = match[1].trim();
      let alt = rawAlt;
      let widthPx: number | undefined;
      const pipeMatch = rawAlt.match(/^(.*?)\|(\d{2,4})$/);
      if (pipeMatch) {
        alt = pipeMatch[1].trim();
        widthPx = Number(pipeMatch[2]);
      }
      results.push({
        from,
        to,
        rawTarget: match[2].trim(),
        alt,
        widthPx,
      });
    } else if (match[3] !== undefined) {
      // Obsidian embed ![[file.png|width]]
      const target = match[3].trim();
      if (!IMAGE_EXT_RE.test(target)) {
        continue;
      }
      const modifier = match[4]?.trim();
      let widthPx: number | undefined;
      let alt = target.split("/").pop() ?? target;
      if (modifier) {
        if (/^\d{2,4}$/.test(modifier)) {
          widthPx = Number(modifier);
        } else {
          alt = modifier;
        }
      }
      results.push({
        from,
        to,
        rawTarget: target,
        alt,
        widthPx,
      });
    }
  }
  return results;
}

class InlineImageWidget extends WidgetType {
  constructor(
    private readonly src: string,
    private readonly alt: string,
    private readonly sourcePos: number,
    private readonly widthPx?: number,
  ) {
    super();
  }

  eq(other: InlineImageWidget): boolean {
    return (
      other.src === this.src &&
      other.alt === this.alt &&
      other.widthPx === this.widthPx &&
      other.sourcePos === this.sourcePos
    );
  }

  toDOM(view: EditorView): HTMLElement {
    const figure = document.createElement("figure");
    figure.className = "cm-ambra-image-widget";
    figure.setAttribute("data-testid", "cm-image-preview");
    figure.title = "点击编辑图片 Markdown 源码";

    const img = document.createElement("img");
    img.src = this.src;
    img.alt = this.alt || "文档图片";
    img.loading = "lazy";
    if (this.widthPx && this.widthPx >= 40 && this.widthPx <= 1600) {
      img.style.maxWidth = `${this.widthPx}px`;
    }
    img.addEventListener("error", () => {
      figure.classList.add("is-broken");
    });
    figure.appendChild(img);

    if (this.alt) {
      const cap = document.createElement("figcaption");
      cap.textContent = this.alt;
      figure.appendChild(cap);
    }

    figure.addEventListener("mousedown", (e) => {
      e.preventDefault();
      view.dispatch({
        selection: { anchor: this.sourcePos },
      });
      view.focus();
    });

    return figure;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

export interface ImagePreviewOptions {
  getVaultRootPath?: () => string | null | undefined;
  getDocPath?: () => string | undefined;
}

export function createImagePreviewExtension(options: ImagePreviewOptions = {}) {
  const build = (view: EditorView): DecorationSet => {
    const { state } = view;
    const tree = syntaxTree(state);
    const codeRanges: Array<{ from: number; to: number }> = [];
    for (const { from, to } of view.visibleRanges) {
      tree.iterate({
        from,
        to,
        enter(node) {
          if (node.name === "FencedCode" || node.name === "InlineCode") {
            codeRanges.push({ from: node.from, to: node.to });
          }
        },
      });
    }

    const decorations: Range<Decoration>[] = [];
    const processed = new Set<number>();
    const vaultRoot = options.getVaultRootPath?.();
    const docPath = options.getDocPath?.();

    for (const { from, to } of view.visibleRanges) {
      const startLn = state.doc.lineAt(from).number;
      const endLn = state.doc.lineAt(to).number;
      for (let ln = startLn; ln <= endLn; ln += 1) {
        if (processed.has(ln)) continue;
        processed.add(ln);

        const line = state.doc.line(ln);
        if (!line.text.includes("![")) continue;
        if (selectionTouchesLine(state, line.from, line.to)) continue;

        const images = extractLineImages(line.text, line.from);
        for (const item of images) {
          const inCode = codeRanges.some(
            (r) => item.from < r.to && item.to > r.from,
          );
          if (inCode) continue;
          const src = resolveVaultImageSrc(item.rawTarget, vaultRoot, docPath);
          if (!src) continue;
          decorations.push(
            Decoration.replace({
              widget: new InlineImageWidget(
                src,
                item.alt,
                item.from,
                item.widthPx,
              ),
            }).range(item.from, item.to),
          );
        }
      }
    }

    return Decoration.set(decorations, true);
  };

  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(view: EditorView) {
        this.decorations = build(view);
      }
      update(update: ViewUpdate) {
        if (
          update.docChanged ||
          update.viewportChanged ||
          update.selectionSet
        ) {
          this.decorations = build(update.view);
        }
      }
    },
    { decorations: (plugin) => plugin.decorations },
  );
}
