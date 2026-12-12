import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { SaveAttachmentReceipt } from "../lib/types";

export type SaveAttachmentFn = (
  fileName: string,
  bytesBase64: string,
) => Promise<Pick<SaveAttachmentReceipt, "markdownLink"> | SaveAttachmentReceipt>;

export async function fileToBase64(file: Blob): Promise<string> {
  if (typeof file.arrayBuffer === "function") {
    const buffer = await file.arrayBuffer();
    const bytes = new Uint8Array(buffer);
    let binary = "";
    const chunkSize = 0x8000;
    for (let i = 0; i < bytes.length; i += chunkSize) {
      binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
    }
    return btoa(binary);
  }

  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const idx = result.indexOf("base64,");
      resolve(idx >= 0 ? result.slice(idx + 7) : result);
    };
    reader.onerror = () => reject(reader.error ?? new Error("Failed to read file"));
    reader.readAsDataURL(file);
  });
}

function extractImageFile(clipboardData: DataTransfer | null): File | null {
  if (!clipboardData) return null;

  if (clipboardData.files && clipboardData.files.length > 0) {
    for (let i = 0; i < clipboardData.files.length; i += 1) {
      const file = clipboardData.files[i];
      if (file && file.type.startsWith("image/")) {
        return file;
      }
    }
  }

  if (clipboardData.items && clipboardData.items.length > 0) {
    for (let i = 0; i < clipboardData.items.length; i += 1) {
      const item = clipboardData.items[i];
      if (item.kind === "file" && item.type.startsWith("image/")) {
        const file = item.getAsFile();
        if (file) return file;
      }
    }
  }

  return null;
}

function buildFallbackFileName(file: File): string {
  if (file.name && file.name.trim().length > 0) {
    return file.name.trim();
  }
  const ext = file.type.split("/")[1]?.replace(/[^a-z0-9]/gi, "") || "png";
  return `pasted-${Date.now()}.${ext}`;
}

export function createImagePasteHandler(
  getSaveHandler: () => SaveAttachmentFn | undefined,
): Extension {
  return EditorView.domEventHandlers({
    paste(event, view) {
      const saveFn = getSaveHandler();
      if (!saveFn) return false;

      const imageFile = extractImageFile(event.clipboardData);
      if (!imageFile) return false;

      event.preventDefault();
      const fileName = buildFallbackFileName(imageFile);
      const selection = view.state.selection.main;
      const insertFrom = selection.from;
      const insertTo = selection.to;

      void (async () => {
        try {
          const base64 = await fileToBase64(imageFile);
          const receipt = await saveFn(fileName, base64);
          const markdownLink =
            receipt.markdownLink || `![[${fileName}]]`;
          view.dispatch({
            changes: {
              from: insertFrom,
              to: insertTo,
              insert: markdownLink,
            },
            selection: {
              anchor: insertFrom + markdownLink.length,
            },
          });
        } catch {
          // Errors should be surfaced by caller's attachment handler / store
        }
      })();

      return true;
    },
  });
}
