import { create } from "zustand";
import {
  aiDetectLocalOllama,
  aiHasSecret,
  aiSetSecret,
  aiTestConnection,
  formatAmbraError,
  settingsGet,
  settingsUpdate,
} from "../lib/ipc";
import type {
  AiConnectionTestResult,
  AiSlotName,
  AppConfig,
  DeepPartial,
  OllamaModelInfo,
} from "../lib/types";

export interface SettingsState {
  config: AppConfig | null;
  loading: boolean;
  error: string | null;
  ollamaModels: OllamaModelInfo[];
  ollamaRunning: boolean;
  slotSecrets: Partial<Record<AiSlotName, boolean>>;
  testingSlot: AiSlotName | null;
  loadSettings: () => Promise<AppConfig | null>;
  updateSettings: (patch: DeepPartial<AppConfig>) => Promise<AppConfig | null>;
  saveSlotSecret: (slot: AiSlotName, apiKey: string) => Promise<boolean>;
  checkSlotSecret: (slot: AiSlotName) => Promise<boolean>;
  testSlotConnection: (slot: AiSlotName) => Promise<AiConnectionTestResult>;
  detectOllama: (baseUrl?: string) => Promise<void>;
  clearError: () => void;
  reset: () => void;
}

const INITIAL_STATE = {
  config: null as AppConfig | null,
  loading: false,
  error: null as string | null,
  ollamaModels: [] as OllamaModelInfo[],
  ollamaRunning: false,
  slotSecrets: {} as Partial<Record<AiSlotName, boolean>>,
  testingSlot: null as AiSlotName | null,
};

export const useSettingsStore = create<SettingsState>((set) => ({
  ...INITIAL_STATE,

  loadSettings: async () => {
    set({ loading: true, error: null });
    try {
      const config = await settingsGet();
      set({ config, loading: false });
      return config;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  updateSettings: async (patch) => {
    set({ loading: true, error: null });
    try {
      const config = await settingsUpdate(patch);
      set({ config, loading: false });
      return config;
    } catch (err) {
      set({ error: formatAmbraError(err).message, loading: false });
      return null;
    }
  },

  saveSlotSecret: async (slot, apiKey) => {
    set({ error: null });
    try {
      await aiSetSecret(slot, apiKey);
      set((state) => ({
        slotSecrets: {
          ...state.slotSecrets,
          [slot]: apiKey.trim().length > 0,
        },
      }));
      return true;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return false;
    }
  },

  checkSlotSecret: async (slot) => {
    try {
      const hasSecret = await aiHasSecret(slot);
      set((state) => ({
        slotSecrets: { ...state.slotSecrets, [slot]: hasSecret },
      }));
      return hasSecret;
    } catch (err) {
      set({ error: formatAmbraError(err).message });
      return false;
    }
  },

  testSlotConnection: async (slot) => {
    set({ testingSlot: slot, error: null });
    try {
      const result = await aiTestConnection(slot);
      set({ testingSlot: null });
      if (!result.ok && result.error) {
        set({ error: result.error });
      }
      return result;
    } catch (err) {
      const msg = formatAmbraError(err).message;
      set({ testingSlot: null, error: msg });
      return { ok: false, latencyMs: 0, error: msg };
    }
  },

  detectOllama: async (baseUrl) => {
    set({ error: null });
    try {
      const res = await aiDetectLocalOllama(baseUrl);
      set({
        ollamaRunning: res.running,
        ollamaModels: res.models,
      });
    } catch (err) {
      set({
        ollamaRunning: false,
        ollamaModels: [],
        error: formatAmbraError(err).message,
      });
    }
  },

  clearError: () => set({ error: null }),

  reset: () => set({ ...INITIAL_STATE }),
}));
