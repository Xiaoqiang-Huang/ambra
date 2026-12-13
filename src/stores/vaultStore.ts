import type { UnlistenFn } from "@tauri-apps/api/event";
import { create } from "zustand";
import {
  formatAmbraError,
  listenAmbraEvent,
  vaultCreateDoc,
  vaultCreateFolder,
  vaultDeleteDoc,
  vaultGetGraph,
  vaultGetTree,
  vaultOpenOrCreate,
  vaultRenameDoc,
  vaultRenameFolder,
  vaultSearchHybrid,
} from "../lib/ipc";
import type {
  RenameReceipt,
  SearchHit,
  SearchMode,
  VaultGraph,
  VaultIndexUpdatedEvent,
  VaultInfo,
  VaultNode,
  WriteReceipt,
} from "../lib/types";
import { normalizeVaultPath, useEditorStore } from "./editorStore";

export function flattenNotePaths(nodes: VaultNode[]): string[] {
  const collected = new Set<string>();

  const walk = (items: VaultNode[]) => {
    for (const node of items) {
      if (node.isDir) {
        if (node.children && node.children.length > 0) {
          walk(node.children);
        }
      } else if (node.path.toLowerCase().endsWith(".md")) {
        collected.add(normalizeVaultPath(node.path));
      }
    }
  };

  walk(nodes);
  return Array.from(collected).sort((a, b) => a.localeCompare(b));
}

export interface VaultState {
  vaultInfo: VaultInfo | null;
  tree: VaultNode[];
  allNotePaths: string[];
  loading: boolean;
  error: string | null;
  lastIndexEvent: VaultIndexUpdatedEvent | null;
  openOrCreateVault: (
    path: string,
    createIfMissing: boolean,
  ) => Promise<VaultInfo | null>;
  refreshTree: () => Promise<VaultNode[]>;
  createDoc: (
    path: string,
    initialContent?: string,
  ) => Promise<WriteReceipt | null>;
  deleteDoc: (path: string) => Promise<boolean>;
  renameDoc: (
    oldPath: string,
    newPath: string,
    updateBacklinks?: boolean,
  ) => Promise<RenameReceipt | null>;
  createFolder: (path: string) => Promise<string | null>;
  renameFolder: (
    oldPath: string,
    newPath: string,
    updateBacklinks?: boolean,
  ) => Promise<RenameReceipt | null>;
  searchHybrid: (
    query: string,
    limit?: number,
    mode?: SearchMode,
  ) => Promise<SearchHit[]>;
  getGraph: (centerPath?: string, depth?: number) => Promise<VaultGraph>;
  subscribeWatcherEvents: () => Promise<UnlistenFn>;
  clearError: () => void;
  reset: () => void;
}

const INITIAL_STATE = {
  vaultInfo: null as VaultInfo | null,
  tree: [] as VaultNode[],
  allNotePaths: [] as string[],
  loading: false,
  error: null as string | null,
  lastIndexEvent: null as VaultIndexUpdatedEvent | null,
};

export const useVaultStore = create<VaultState>((set, get) => ({
  ...INITIAL_STATE,

  openOrCreateVault: async (path, createIfMissing) => {
    set({ loading: true, error: null });
    try {
      const vaultInfo = await vaultOpenOrCreate(path, createIfMissing);
      set({ vaultInfo });
      await get().refreshTree();
      set({ loading: false });
      return vaultInfo;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  refreshTree: async () => {
    try {
      const tree = await vaultGetTree();
      const allNotePaths = flattenNotePaths(tree);
      set({ tree, allNotePaths });
      return tree;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return [];
    }
  },

  createDoc: async (path, initialContent) => {
    set({ error: null });
    try {
      const receipt = await vaultCreateDoc(path, initialContent);
      await get().refreshTree();
      return receipt;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  deleteDoc: async (path) => {
    set({ error: null });
    try {
      await vaultDeleteDoc(path);
      const norm = normalizeVaultPath(path);
      const editorState = useEditorStore.getState();
      if (editorState.openTabs.includes(norm)) {
        await editorState.closeTab(norm);
      }
      await get().refreshTree();
      return true;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return false;
    }
  },

  renameDoc: async (oldPath, newPath, updateBacklinks = true) => {
    set({ error: null });
    try {
      const receipt = await vaultRenameDoc(oldPath, newPath, updateBacklinks);
      await get().refreshTree();
      await useEditorStore
        .getState()
        .handleRenamePropagation(
          receipt.oldPath,
          receipt.newPath,
          receipt.updatedFiles,
        );
      return receipt;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  createFolder: async (path) => {
    set({ error: null });
    try {
      const created = await vaultCreateFolder(path);
      await get().refreshTree();
      return created;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  renameFolder: async (oldPath, newPath, updateBacklinks = true) => {
    set({ error: null });
    try {
      const receipt = await vaultRenameFolder(oldPath, newPath, updateBacklinks);
      await get().refreshTree();
      return receipt;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  searchHybrid: async (query, limit, mode) => {
    set({ error: null });
    try {
      return await vaultSearchHybrid(query, limit, mode);
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return [];
    }
  },

  getGraph: async (centerPath, depth) => {
    set({ error: null });
    try {
      return await vaultGetGraph(centerPath, depth);
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return { nodes: [], edges: [] };
    }
  },

  subscribeWatcherEvents: async () => {
    return listenAmbraEvent("vault:index-updated", (payload) => {
      set({ lastIndexEvent: payload });
      void get().refreshTree();
    });
  },

  clearError: () => set({ error: null }),

  reset: () => set({ ...INITIAL_STATE }),
}));
