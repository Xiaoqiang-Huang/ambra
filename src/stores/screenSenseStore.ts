import type { UnlistenFn } from "@tauri-apps/api/event";
import { create } from "zustand";
import {
  formatAmbraError,
  listenAmbraEvent,
  screenAddBlacklistApp,
  screenDeleteBlock,
  screenDisable,
  screenEnableWithConsent,
  screenGenerateDailyDraft,
  screenGetStatus,
  screenGetTimeline,
  screenPause,
  screenPurgeToday,
  screenResume,
  vaultWriteDoc,
} from "../lib/ipc";
import type {
  AppConfig,
  DailyDraftResult,
  ScreenActivityBlockDto,
  ScreenCacheStatsDto,
  ScreenSenseStatusDto,
  WriteReceipt,
} from "../lib/types";
import { useSettingsStore } from "./settingsStore";
import { useVaultStore } from "./vaultStore";

export type DailyDraftReceipt = DailyDraftResult;

export function getLocalDateString(now = new Date()): string {
  const year = now.getFullYear();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

export function getCacheBytesUsed(
  stats: ScreenCacheStatsDto | null | undefined,
): number {
  if (!stats) return 0;
  return typeof stats.bytesUsed === "number" ? stats.bytesUsed : 0;
}

function isScreenSenseStatusDto(value: unknown): value is ScreenSenseStatusDto {
  return (
    typeof value === "object" &&
    value !== null &&
    "enabled" in value &&
    typeof (value as ScreenSenseStatusDto).enabled === "boolean" &&
    "state" in value
  );
}

function isScreenCacheStatsDto(value: unknown): value is ScreenCacheStatsDto {
  if (typeof value !== "object" || value === null) return false;
  const candidate = value as ScreenCacheStatsDto;
  return (
    typeof candidate.bytesUsed === "number" &&
    typeof candidate.fileCount === "number" &&
    typeof candidate.maxBytes === "number"
  );
}

function isAppConfig(value: unknown): value is AppConfig {
  return (
    typeof value === "object" &&
    value !== null &&
    "screenSense" in value &&
    "aiSlots" in value
  );
}

export interface ScreenSenseState {
  status: ScreenSenseStatusDto | null;
  timelineDate: string;
  blocks: ScreenActivityBlockDto[];
  dailyDraft: DailyDraftReceipt | null;
  consentModalOpen: boolean;
  loading: boolean;
  error: string | null;

  setTimelineDate: (date: string) => void;
  setDailyDraftMarkdown: (markdown: string) => void;
  clearError: () => void;
  reset: () => void;

  loadStatus: () => Promise<ScreenSenseStatusDto | null>;
  requestEnable: () => void;
  cancelConsent: () => void;
  confirmConsent: (version?: number) => Promise<ScreenSenseStatusDto | null>;
  disableScreenSense: () => Promise<ScreenSenseStatusDto | null>;
  pauseScreenSense: (minutes?: number) => Promise<ScreenSenseStatusDto | null>;
  resumeScreenSense: () => Promise<ScreenSenseStatusDto | null>;
  loadTimeline: (date?: string) => Promise<ScreenActivityBlockDto[]>;
  deleteBlock: (id: string) => Promise<boolean>;
  purgeToday: () => Promise<boolean>;
  generateDailyDraft: (date?: string) => Promise<DailyDraftReceipt | null>;
  saveDraftToVault: (
    path: string,
    markdown: string,
  ) => Promise<WriteReceipt | null>;
  addBlacklistApp: (appName: string) => Promise<AppConfig | null>;
  subscribeScreenEvents: () => Promise<UnlistenFn>;
}

const createInitialState = () => ({
  status: null as ScreenSenseStatusDto | null,
  timelineDate: getLocalDateString(),
  blocks: [] as ScreenActivityBlockDto[],
  dailyDraft: null as DailyDraftReceipt | null,
  consentModalOpen: false,
  loading: false,
  error: null as string | null,
});

export const useScreenSenseStore = create<ScreenSenseState>((set, get) => ({
  ...createInitialState(),

  setTimelineDate: (timelineDate) => set({ timelineDate }),

  setDailyDraftMarkdown: (markdown) =>
    set((state) =>
      state.dailyDraft
        ? { dailyDraft: { ...state.dailyDraft, markdown } }
        : {},
    ),

  clearError: () => set({ error: null }),

  reset: () => set(createInitialState()),

  loadStatus: async () => {
    set({ error: null });
    try {
      const res = await screenGetStatus();
      if (isScreenSenseStatusDto(res)) {
        set({ status: res });
        return res;
      }
      return null;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  requestEnable: () => {
    set({ consentModalOpen: true, error: null });
  },

  cancelConsent: () => {
    set({ consentModalOpen: false });
  },

  confirmConsent: async (version = 1) => {
    set({ loading: true, error: null });
    try {
      const enabledStatus = await screenEnableWithConsent(version);
      set({ consentModalOpen: false, loading: false });

      if (isScreenSenseStatusDto(enabledStatus)) {
        set({ status: enabledStatus });
      } else {
        await get().loadStatus();
      }

      const settingsConfig = useSettingsStore.getState().config;
      if (settingsConfig) {
        useSettingsStore.setState({
          config: {
            ...settingsConfig,
            screenSense: {
              ...settingsConfig.screenSense,
              enabled: true,
              consentVersion: version,
            },
          },
        });
      }

      return get().status;
    } catch (err) {
      set({
        error: formatAmbraError(err).message,
        loading: false,
      });
      return null;
    }
  },

  disableScreenSense: async () => {
    set({ loading: true, error: null });
    try {
      const nextStatus = await screenDisable();
      set({ loading: false });
      if (isScreenSenseStatusDto(nextStatus)) {
        set({ status: nextStatus });
      }
      const settingsConfig = useSettingsStore.getState().config;
      if (settingsConfig) {
        useSettingsStore.setState({
          config: {
            ...settingsConfig,
            screenSense: {
              ...settingsConfig.screenSense,
              enabled: false,
            },
          },
        });
      }
      return isScreenSenseStatusDto(nextStatus) ? nextStatus : get().status;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  pauseScreenSense: async (minutes) => {
    set({ loading: true, error: null });
    try {
      const nextStatus = await screenPause(minutes);
      set({ loading: false });
      if (isScreenSenseStatusDto(nextStatus)) {
        set({ status: nextStatus });
        return nextStatus;
      }
      return get().status;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  resumeScreenSense: async () => {
    set({ loading: true, error: null });
    try {
      const nextStatus = await screenResume();
      set({ loading: false });
      if (isScreenSenseStatusDto(nextStatus)) {
        set({ status: nextStatus });
        return nextStatus;
      }
      return get().status;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  loadTimeline: async (date) => {
    const targetDate = date ?? get().timelineDate;
    set({ timelineDate: targetDate, loading: true, error: null });
    try {
      const res = await screenGetTimeline(targetDate);
      const blocks = Array.isArray(res) ? res : [];
      set({ blocks, loading: false });
      return blocks;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return [];
    }
  },

  deleteBlock: async (id) => {
    set({ error: null });
    try {
      const cacheStats = await screenDeleteBlock(id);
      set((state) => ({
        blocks: state.blocks.filter((b) => b.id !== id),
        status:
          state.status && isScreenCacheStatsDto(cacheStats)
            ? { ...state.status, cacheStats }
            : state.status,
      }));
      return true;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return false;
    }
  },

  purgeToday: async () => {
    set({ loading: true, error: null });
    try {
      const cacheStats = await screenPurgeToday();
      const today = getLocalDateString();
      set((state) => ({
        blocks: state.timelineDate === today ? [] : state.blocks,
        dailyDraft: null,
        loading: false,
        status:
          state.status && isScreenCacheStatsDto(cacheStats)
            ? { ...state.status, cacheStats }
            : state.status,
      }));
      return true;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return false;
    }
  },

  generateDailyDraft: async (date) => {
    const targetDate = date ?? get().timelineDate;
    set({ loading: true, error: null });
    try {
      const draft = await screenGenerateDailyDraft(targetDate);
      if (draft && typeof draft.markdown === "string") {
        set({ dailyDraft: draft, loading: false });
        return draft;
      }
      set({ loading: false });
      return null;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  saveDraftToVault: async (path, markdown) => {
    set({ loading: true, error: null });
    try {
      const receipt = await vaultWriteDoc(path, markdown);
      set({ loading: false });
      void useVaultStore.getState().refreshTree();
      return receipt ?? null;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  addBlacklistApp: async (appName) => {
    const trimmed = appName.trim();
    if (!trimmed) return null;
    set({ error: null });
    try {
      const updatedConfig = await screenAddBlacklistApp(trimmed);
      if (isAppConfig(updatedConfig)) {
        useSettingsStore.setState({ config: updatedConfig });
        return updatedConfig;
      }
      return useSettingsStore.getState().config;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return null;
    }
  },

  subscribeScreenEvents: async () => {
    const unlisteners: UnlistenFn[] = [];
    const register = async (promise: Promise<UnlistenFn>) => {
      try {
        const stop = await promise;
        if (typeof stop === "function") {
          unlisteners.push(stop);
        }
      } catch {
        // Ignore unavailable event bus in non-Tauri environments
      }
    };

    await Promise.all([
      register(
        listenAmbraEvent("screen:status-changed", (payload) => {
          if (isScreenSenseStatusDto(payload)) {
            set({ status: payload });
          }
        }),
      ),
      register(
        listenAmbraEvent("screen:block-recorded", (block) => {
          if (!block || typeof block.id !== "string") return;
          set((state) => {
            if (block.date !== state.timelineDate) {
              return {};
            }
            const idx = state.blocks.findIndex((item) => item.id === block.id);
            if (idx >= 0) {
              const nextBlocks = [...state.blocks];
              nextBlocks[idx] = block;
              return { blocks: nextBlocks };
            }
            return { blocks: [...state.blocks, block] };
          });
        }),
      ),
    ]);

    return () => {
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  },
}));
