import type { UnlistenFn } from "@tauri-apps/api/event";
import { create } from "zustand";
import {
  formatAmbraError,
  listenAmbraEvent,
  memoryExportOverviewMd,
  memoryForget,
  memoryGetEvolutionChain,
  memoryGetMentalModel,
  memoryList,
  memoryListCandidates,
  memoryPromoteCandidate,
  memoryRejectCandidate,
  vaultImportLegacy,
  type MemoryListParams,
} from "../lib/ipc";
import type {
  CandidateEdits,
  ExportOverviewReceipt,
  ImportLegacyReceipt,
  MemoryCandidateDto,
  MemoryRole,
  MemoryStatus,
  MentalModelDto,
  PersonaDimension,
  PersonaMemoryDto,
} from "../lib/types";
import { useVaultStore } from "./vaultStore";

export type DimensionFilter = PersonaDimension | "all";
export type StatusFilter = MemoryStatus | "all";
export type RoleFilter = MemoryRole | "all";

export interface MemoryState {
  memories: PersonaMemoryDto[];
  candidates: MemoryCandidateDto[];
  pendingCount: number;
  mentalModel: MentalModelDto | null;
  evolutionChain: PersonaMemoryDto[];
  selectedDimension: DimensionFilter;
  selectedStatus: StatusFilter;
  selectedRole: RoleFilter;
  searchQuery: string;
  loading: boolean;
  error: string | null;

  setSelectedDimension: (dimension: DimensionFilter) => void;
  setSelectedStatus: (status: StatusFilter) => void;
  setSelectedRole: (role: RoleFilter) => void;
  setSearchQuery: (query: string) => void;
  clearEvolutionChain: () => void;
  clearError: () => void;
  reset: () => void;

  loadMemories: (params?: MemoryListParams) => Promise<PersonaMemoryDto[]>;
  loadCandidates: (status?: "pending" | "all") => Promise<MemoryCandidateDto[]>;
  promoteCandidate: (
    id: string,
    edits?: CandidateEdits,
  ) => Promise<PersonaMemoryDto | null>;
  rejectCandidate: (id: string) => Promise<boolean>;
  forgetMemory: (id: string) => Promise<boolean>;
  loadEvolutionChain: (id: string) => Promise<PersonaMemoryDto[]>;
  loadMentalModel: () => Promise<MentalModelDto | null>;
  exportOverviewMd: () => Promise<ExportOverviewReceipt | null>;
  importLegacyVault: (sourcePath: string) => Promise<ImportLegacyReceipt | null>;
  subscribeCandidateEvents: () => Promise<UnlistenFn>;
}

const INITIAL_STATE = {
  memories: [] as PersonaMemoryDto[],
  candidates: [] as MemoryCandidateDto[],
  pendingCount: 0,
  mentalModel: null as MentalModelDto | null,
  evolutionChain: [] as PersonaMemoryDto[],
  selectedDimension: "all" as DimensionFilter,
  selectedStatus: "all" as StatusFilter,
  selectedRole: "all" as RoleFilter,
  searchQuery: "",
  loading: false,
  error: null as string | null,
};

function countPending(items: MemoryCandidateDto[]): number {
  return items.filter((item) => item.status === "pending").length;
}

export const useMemoryStore = create<MemoryState>((set, get) => ({
  ...INITIAL_STATE,

  setSelectedDimension: (selectedDimension) => set({ selectedDimension }),
  setSelectedStatus: (selectedStatus) => set({ selectedStatus }),
  setSelectedRole: (selectedRole) => set({ selectedRole }),
  setSearchQuery: (searchQuery) => set({ searchQuery }),
  clearEvolutionChain: () => set({ evolutionChain: [] }),
  clearError: () => set({ error: null }),
  reset: () => set({ ...INITIAL_STATE }),

  loadMemories: async (params) => {
    set({ loading: true, error: null });
    try {
      const state = get();
      const effectiveParams: MemoryListParams = {};

      const dim = params?.dimension ?? (state.selectedDimension === "all" ? undefined : state.selectedDimension);
      if (dim) effectiveParams.dimension = dim;

      const status = params?.status ?? (state.selectedStatus === "all" ? undefined : state.selectedStatus);
      if (status) effectiveParams.status = status;

      const role = params?.role ?? (state.selectedRole === "all" ? undefined : state.selectedRole);
      if (role) effectiveParams.role = role;

      const queryRaw = params?.query ?? state.searchQuery;
      const trimmed = queryRaw.trim();
      if (trimmed) effectiveParams.query = trimmed;

      const res = await memoryList(effectiveParams);
      const memories = Array.isArray(res) ? res : [];
      set({ memories, loading: false });
      return memories;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return [];
    }
  },

  loadCandidates: async (status) => {
    set({ error: null });
    try {
      const res = await memoryListCandidates(status);
      const candidates = Array.isArray(res) ? res : [];
      set({
        candidates,
        pendingCount: countPending(candidates),
      });
      return candidates;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return [];
    }
  },

  promoteCandidate: async (id, edits) => {
    set({ loading: true, error: null });
    try {
      const promoted = await memoryPromoteCandidate(id, edits);
      const nextCandidates = get().candidates.filter((c) => c.id !== id);
      set({
        candidates: nextCandidates,
        pendingCount: countPending(nextCandidates),
        loading: false,
      });
      await Promise.all([get().loadMemories(), get().loadCandidates("pending")]);
      return promoted ?? null;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  rejectCandidate: async (id) => {
    set({ error: null });
    try {
      await memoryRejectCandidate(id);
      const nextCandidates = get().candidates.filter((c) => c.id !== id);
      set({
        candidates: nextCandidates,
        pendingCount: countPending(nextCandidates),
      });
      return true;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return false;
    }
  },

  forgetMemory: async (id) => {
    set({ error: null });
    try {
      await memoryForget(id);
      const { selectedStatus, memories } = get();
      const nextMemories =
        selectedStatus === "forgotten"
          ? memories.map((m) =>
              m.id === id ? { ...m, status: "forgotten" as const } : m,
            )
          : memories.filter((m) => m.id !== id);
      set({ memories: nextMemories });
      return true;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return false;
    }
  },

  loadEvolutionChain: async (id) => {
    set({ error: null });
    try {
      const res = await memoryGetEvolutionChain(id);
      const evolutionChain = Array.isArray(res) ? res : [];
      set({ evolutionChain });
      return evolutionChain;
    } catch (err) {
      set({ error: formatAmbraError(err).message, evolutionChain: [] });
      return [];
    }
  },

  loadMentalModel: async () => {
    set({ error: null });
    try {
      const mentalModel = await memoryGetMentalModel();
      set({ mentalModel: mentalModel ?? null });
      return mentalModel ?? null;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  exportOverviewMd: async () => {
    set({ error: null });
    try {
      const receipt = await memoryExportOverviewMd();
      return receipt ?? null;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  importLegacyVault: async (sourcePath) => {
    set({ loading: true, error: null });
    try {
      const receipt = await vaultImportLegacy(sourcePath);
      await Promise.all([
        get().loadCandidates("pending"),
        useVaultStore.getState().refreshTree(),
      ]);
      set({ loading: false });
      return receipt ?? null;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  subscribeCandidateEvents: async () => {
    try {
      const unlisten = await listenAmbraEvent(
        "memory:candidates-updated",
        (payload) => {
          if (payload && typeof payload.pendingCount === "number") {
            set({ pendingCount: payload.pendingCount });
          }
        },
      );
      return typeof unlisten === "function" ? unlisten : () => {};
    } catch {
      return () => {};
    }
  },
}));
