import { create } from "zustand";
import {
  editorSetActiveDoc,
  formatAmbraError,
  vaultReadDoc,
  vaultWriteDoc,
} from "../lib/ipc";
import type { DocumentDetail, WriteReceipt } from "../lib/types";
import { useVaultStore } from "./vaultStore";

export type EditorViewMode = "live-preview" | "source" | "reading";

export interface EditorHeading {
  level: number;
  text: string;
  line: number;
}

export function normalizeVaultPath(path: string): string {
  const segments: string[] = [];
  for (const seg of path.trim().replace(/\\/g, "/").split("/")) {
    if (!seg || seg === ".") continue;
    segments.push(seg);
  }
  return segments.join("/");
}

export function stripMdExtension(path: string): string {
  return path.toLowerCase().endsWith(".md") ? path.slice(0, -3) : path;
}

export function pathStem(path: string): string {
  const norm = normalizeVaultPath(path);
  const fileName = norm.split("/").pop() ?? norm;
  return stripMdExtension(fileName);
}

function pickUniqueShortest(candidates: string[]): string | null {
  if (candidates.length === 0) return null;
  if (candidates.length === 1) return candidates[0];

  const ranked = candidates
    .map((p) => ({
      path: p,
      depth: (p.match(/\//g) ?? []).length,
      len: p.length,
    }))
    .sort((a, b) => a.depth - b.depth || a.len - b.len);

  if (
    ranked[0].depth < ranked[1].depth ||
    (ranked[0].depth === ranked[1].depth && ranked[0].len < ranked[1].len)
  ) {
    return ranked[0].path;
  }
  return null;
}

export function resolveWikilinkInPaths(
  rawTarget: string,
  allNotePaths: string[],
): string | null {
  const withoutAlias = rawTarget.split("|")[0] ?? rawTarget;
  const pathPart = (withoutAlias.split("#")[0] ?? "").trim();
  if (!pathPart) return null;

  const normTarget = normalizeVaultPath(pathPart);
  if (!normTarget) return null;

  const normalizedVault = allNotePaths.map(normalizeVaultPath);
  const withMd = normTarget.toLowerCase().endsWith(".md")
    ? normTarget
    : `${normTarget}.md`;

  const exact = normalizedVault.find(
    (p) => p === normTarget || p === withMd,
  );
  if (exact) return exact;

  const lowerTarget = normTarget.toLowerCase();
  const lowerWithMd = withMd.toLowerCase();
  const exactCi = normalizedVault.find((p) => {
    const lp = p.toLowerCase();
    return lp === lowerTarget || lp === lowerWithMd;
  });
  if (exactCi) return exactCi;

  if (normTarget.includes("/")) {
    const suffixExact = `/${normTarget}`;
    const suffixMd = `/${withMd}`;
    let matches = normalizedVault.filter(
      (p) => p.endsWith(suffixExact) || p.endsWith(suffixMd),
    );
    if (matches.length === 0) {
      const lowerS = suffixExact.toLowerCase();
      const lowerSmd = suffixMd.toLowerCase();
      matches = normalizedVault.filter((p) => {
        const lp = p.toLowerCase();
        return lp.endsWith(lowerS) || lp.endsWith(lowerSmd);
      });
    }
    return pickUniqueShortest(matches);
  }

  const targetStem = stripMdExtension(normTarget);
  const exactStemMatches = normalizedVault.filter(
    (p) => pathStem(p) === targetStem,
  );
  if (exactStemMatches.length > 0) {
    const unique = pickUniqueShortest(exactStemMatches);
    if (unique) return unique;
  }

  const lowerStem = targetStem.toLowerCase();
  const ciStemMatches = normalizedVault.filter(
    (p) => pathStem(p).toLowerCase() === lowerStem,
  );
  return pickUniqueShortest(ciStemMatches);
}

export function extractHeadings(content: string): EditorHeading[] {
  const lines = content.split(/\r?\n/);
  const headings: EditorHeading[] = [];
  let i = 0;

  if (lines[0]?.trim() === "---") {
    i = 1;
    while (i < lines.length) {
      const trimmed = lines[i].trim();
      if (trimmed === "---" || trimmed === "...") {
        i += 1;
        break;
      }
      i += 1;
    }
  }

  let activeFence: string | null = null;
  for (; i < lines.length; i += 1) {
    const line = lines[i];
    const trimmed = line.trimStart();
    const fenceMatch = trimmed.match(/^(`{3,}|~{3,})/);
    if (fenceMatch) {
      const marker = fenceMatch[1][0];
      if (activeFence === null) {
        activeFence = marker;
      } else if (activeFence === marker && trimmed.replace(new RegExp(`^${marker}+`), "").trim() === "") {
        activeFence = null;
      }
      continue;
    }
    if (activeFence !== null) continue;

    const headingMatch = line.match(/^\s{0,3}(#{1,6})\s+(.+?)\s*#*\s*$/);
    if (headingMatch) {
      headings.push({
        level: headingMatch[1].length,
        text: headingMatch[2].trim(),
        line: i + 1,
      });
    }
  }

  return headings;
}

export interface EditorState {
  openTabs: string[];
  activeTabPath: string | null;
  docsByPath: Record<string, DocumentDetail>;
  draftsByPath: Record<string, string>;
  dirtyByPath: Record<string, boolean>;
  viewMode: EditorViewMode;
  saving: boolean;
  loadingDoc: boolean;
  error: string | null;
  headings: EditorHeading[];
  openDoc: (path: string) => Promise<DocumentDetail | null>;
  closeTab: (path: string) => Promise<void>;
  setActiveTab: (path: string | null) => Promise<void>;
  updateDraft: (path: string, content: string) => void;
  saveDoc: (path?: string) => Promise<WriteReceipt | null>;
  setViewMode: (mode: EditorViewMode) => void;
  handleRenamePropagation: (
    oldPath: string,
    newPath: string,
    updatedFiles: string[],
  ) => Promise<void>;
  resolveWikilinkTarget: (rawTarget: string) => Promise<string | null>;
  clearError: () => void;
  reset: () => void;
}

const INITIAL_STATE = {
  openTabs: [] as string[],
  activeTabPath: null as string | null,
  docsByPath: {} as Record<string, DocumentDetail>,
  draftsByPath: {} as Record<string, string>,
  dirtyByPath: {} as Record<string, boolean>,
  viewMode: "live-preview" as EditorViewMode,
  saving: false,
  loadingDoc: false,
  error: null as string | null,
  headings: [] as EditorHeading[],
};

export const useEditorStore = create<EditorState>((set, get) => ({
  ...INITIAL_STATE,

  openDoc: async (path) => {
    set({ loadingDoc: true, error: null });
    try {
      const doc = await vaultReadDoc(path);
      const normPath = normalizeVaultPath(doc.path || path);
      const normalizedDoc: DocumentDetail = { ...doc, path: normPath };

      set((state) => {
        const nextTabs = state.openTabs.includes(normPath)
          ? state.openTabs
          : [...state.openTabs, normPath];
        const isAlreadyDirty = Boolean(state.dirtyByPath[normPath]);
        const nextDraft = isAlreadyDirty
          ? (state.draftsByPath[normPath] ?? doc.content)
          : doc.content;

        return {
          openTabs: nextTabs,
          activeTabPath: normPath,
          docsByPath: { ...state.docsByPath, [normPath]: normalizedDoc },
          draftsByPath: { ...state.draftsByPath, [normPath]: nextDraft },
          dirtyByPath: { ...state.dirtyByPath, [normPath]: isAlreadyDirty },
          headings: extractHeadings(nextDraft),
          loadingDoc: false,
        };
      });

      await editorSetActiveDoc(normPath);
      return normalizedDoc;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loadingDoc: false });
      return null;
    }
  },

  closeTab: async (path) => {
    const norm = normalizeVaultPath(path);
    const state = get();
    const idx = state.openTabs.indexOf(norm);
    if (idx === -1) return;

    const nextTabs = state.openTabs.filter((tab) => tab !== norm);
    let nextActive = state.activeTabPath;
    const closingActive = state.activeTabPath === norm;

    if (closingActive) {
      nextActive =
        nextTabs[idx] ?? nextTabs[idx - 1] ?? nextTabs[0] ?? null;
    }

    const nextDocs = { ...state.docsByPath };
    const nextDrafts = { ...state.draftsByPath };
    const nextDirty = { ...state.dirtyByPath };
    delete nextDocs[norm];
    delete nextDrafts[norm];
    delete nextDirty[norm];

    const nextContent = nextActive
      ? (nextDrafts[nextActive] ?? nextDocs[nextActive]?.content ?? "")
      : "";

    set({
      openTabs: nextTabs,
      activeTabPath: nextActive,
      docsByPath: nextDocs,
      draftsByPath: nextDrafts,
      dirtyByPath: nextDirty,
      headings: nextActive ? extractHeadings(nextContent) : [],
    });

    if (closingActive) {
      try {
        await editorSetActiveDoc(nextActive);
      } catch (err) {
        set({ error: formatAmbraError(err).message });
      }
    }
  },

  setActiveTab: async (path) => {
    if (path === null) {
      set({ activeTabPath: null, headings: [] });
      try {
        await editorSetActiveDoc(null);
      } catch (err) {
        set({ error: formatAmbraError(err).message });
      }
      return;
    }

    const norm = normalizeVaultPath(path);
    const state = get();
    const content =
      state.draftsByPath[norm] ?? state.docsByPath[norm]?.content ?? "";

    set({
      activeTabPath: norm,
      headings: extractHeadings(content),
    });

    try {
      await editorSetActiveDoc(norm);
    } catch (err) {
      set({ error: formatAmbraError(err).message });
    }
  },

  updateDraft: (path, content) => {
    const norm = normalizeVaultPath(path);
    set((state) => {
      const savedContent = state.docsByPath[norm]?.content ?? "";
      const isDirty = content !== savedContent;
      return {
        draftsByPath: { ...state.draftsByPath, [norm]: content },
        dirtyByPath: { ...state.dirtyByPath, [norm]: isDirty },
        headings:
          state.activeTabPath === norm
            ? extractHeadings(content)
            : state.headings,
      };
    });
  },

  saveDoc: async (path) => {
    const state = get();
    const target = path ? normalizeVaultPath(path) : state.activeTabPath;
    if (!target) return null;

    const content =
      state.draftsByPath[target] ?? state.docsByPath[target]?.content ?? "";

    set({ saving: true, error: null });
    try {
      const receipt = await vaultWriteDoc(target, content);
      set((curr) => {
        const existing = curr.docsByPath[target];
        const updatedDoc: DocumentDetail = existing
          ? {
              ...existing,
              content,
              mtimeMs: receipt.mtimeMs,
              wordCount: receipt.wordCount,
            }
          : {
              path: target,
              title: pathStem(target),
              content,
              frontmatter: {},
              tags: [],
              aiExcluded: false,
              wordCount: receipt.wordCount,
              mtimeMs: receipt.mtimeMs,
              backlinks: [],
              outlinks: [],
            };

        return {
          docsByPath: { ...curr.docsByPath, [target]: updatedDoc },
          draftsByPath: { ...curr.draftsByPath, [target]: content },
          dirtyByPath: { ...curr.dirtyByPath, [target]: false },
          saving: false,
        };
      });
      return receipt;
    } catch (err) {
      set({ error: formatAmbraError(err).message, saving: false });
      return null;
    }
  },

  setViewMode: (mode) => set({ viewMode: mode }),

  handleRenamePropagation: async (oldPath, newPath, updatedFiles) => {
    const normOld = normalizeVaultPath(oldPath);
    const normNew = normalizeVaultPath(newPath);
    const state = get();

    const wasActive = state.activeTabPath === normOld;
    const nextTabs: string[] = [];
    for (const tab of state.openTabs) {
      const mapped = tab === normOld ? normNew : tab;
      if (!nextTabs.includes(mapped)) {
        nextTabs.push(mapped);
      }
    }

    const nextDocs = { ...state.docsByPath };
    const nextDrafts = { ...state.draftsByPath };
    const nextDirty = { ...state.dirtyByPath };

    if (normOld !== normNew) {
      if (nextDocs[normOld]) {
        nextDocs[normNew] = { ...nextDocs[normOld], path: normNew };
        delete nextDocs[normOld];
      }
      if (normOld in nextDrafts) {
        nextDrafts[normNew] = nextDrafts[normOld];
        delete nextDrafts[normOld];
      }
      if (normOld in nextDirty) {
        nextDirty[normNew] = nextDirty[normOld];
        delete nextDirty[normOld];
      }
    }

    const nextActive = wasActive ? normNew : state.activeTabPath;
    set({
      openTabs: nextTabs,
      activeTabPath: nextActive,
      docsByPath: nextDocs,
      draftsByPath: nextDrafts,
      dirtyByPath: nextDirty,
    });

    if (wasActive) {
      try {
        await editorSetActiveDoc(normNew);
      } catch (err) {
        set({ error: formatAmbraError(err).message });
      }
    }

    const affectedSet = new Set(updatedFiles.map(normalizeVaultPath));
    if (nextTabs.includes(normNew)) {
      affectedSet.add(normNew);
    }

    const openAffected = nextTabs.filter((tab) => affectedSet.has(tab));
    for (const tabPath of openAffected) {
      try {
        const fresh = await vaultReadDoc(tabPath);
        const freshNorm = normalizeVaultPath(fresh.path || tabPath);
        const normalizedFresh: DocumentDetail = { ...fresh, path: freshNorm };
        set((curr) => ({
          docsByPath: { ...curr.docsByPath, [freshNorm]: normalizedFresh },
          draftsByPath: { ...curr.draftsByPath, [freshNorm]: fresh.content },
          dirtyByPath: { ...curr.dirtyByPath, [freshNorm]: false },
          headings:
            curr.activeTabPath === freshNorm
              ? extractHeadings(fresh.content)
              : curr.headings,
        }));
      } catch (err) {
        set({ error: formatAmbraError(err).message });
      }
    }
  },

  resolveWikilinkTarget: async (rawTarget) => {
    const trimmed = rawTarget.split("|")[0]?.split("#")[0]?.trim() ?? "";
    if (!trimmed) return null;

    const allNotePaths = useVaultStore.getState().allNotePaths;
    const resolved = resolveWikilinkInPaths(rawTarget, allNotePaths);
    if (resolved) {
      await get().openDoc(resolved);
      return resolved;
    }

    const norm = normalizeVaultPath(trimmed);
    const targetPath = norm.toLowerCase().endsWith(".md")
      ? norm
      : `${norm}.md`;
    const title = pathStem(targetPath);

    const created = await useVaultStore
      .getState()
      .createDoc(targetPath, `# ${title}\n\n`);
    if (!created) {
      return null;
    }

    const finalPath = normalizeVaultPath(created.path || targetPath);
    await get().openDoc(finalPath);
    return finalPath;
  },

  clearError: () => set({ error: null }),

  reset: () => set({ ...INITIAL_STATE }),
}));
