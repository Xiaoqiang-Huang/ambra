import { create } from "zustand";
import {
  companionRecordPetInteraction,
  customizationOpenDir,
  formatAmbraError,
  petApply,
  petCreateFromImages,
  petDelete,
  petFetchCommunityCatalog,
  petInstallCommunityPet,
  petInstallFromDir,
  petInstallFromUrl,
  petInstallFromZip,
  petList,
  petWriteTemplate,
} from "../lib/ipc";
import type {
  AppConfig,
  CommunityPetInstallRequest,
  CommunityPetItemDto,
  PetCreateRequest,
  PetPackDto,
} from "../lib/types";

export type PetEmotion =
  | "idle"
  | "happy"
  | "thinking"
  | "working"
  | "shy"
  | "focus"
  | "sleepy";

export type PetMotion = "none" | "bounce" | "wave" | "sparkle" | "nod";
export type PetAvatarEngine = "ambra-chan" | "live2d";
export type PetTargetTab = "editor" | "memory" | "timeline" | null;

export interface Live2DPresetModel {
  id: string;
  name: string;
  url: string;
}

export const LIVE2D_PRESET_MODELS: Live2DPresetModel[] = [
  {
    id: "haru",
    name: "Haru Greeter (Cubism 4 · MIT Demo)",
    url: "https://raw.githubusercontent.com/guansss/pixi-live2d-display/master/test/assets/haru/haru_greeter_t03.model3.json",
  },
  {
    id: "shizuku",
    name: "Shizuku (Cubism 2 · Classic)",
    url: "https://raw.githubusercontent.com/guansss/pixi-live2d-display/master/test/assets/shizuku/shizuku.model.json",
  },
];

export const PET_EMOTIONS: PetEmotion[] = [
  "idle",
  "happy",
  "thinking",
  "working",
  "shy",
  "focus",
  "sleepy",
];

/** Display name of the original built-in desktop pet. */
export const BUILTIN_PET_NAME = "练习生阿坤";
export const BUILTIN_GREETING = `嗨~ 我是${BUILTIN_PET_NAME}！摸头打气或点下方按钮试试吧 🏀`;

const PAT_LINES = [
  "今天也来投进几篇好笔记吧！🏀",
  "打气收到！状态拉满，准备上场~",
  "运球、投篮、记笔记，节奏刚刚好！",
  "嘿嘿，被摸头啦~ 羁绊值 +2！",
];

const POKE_LINES = [
  "别戳啦~ 我正抱着篮球帮你盯紧待办循环呢 >_<",
  "唔！要不要一起来一场 25 分钟专注投篮？",
  "被你发现了~ 点下方『闪念』可以一秒记下想法哦！",
];

const PASS_LINES = [
  "接球！传球律动走起~ 🏀",
  "一个漂亮的击地传球，灵感全部接住！",
  "跟着节拍运个球，今天的笔记也很有节奏！",
];

function pickLine(custom: string[] | undefined, fallback: string[], seed: number): string {
  const pool = custom && custom.length > 0 ? custom : fallback;
  return pool[Math.abs(seed) % pool.length];
}

export function findActiveCharacter(
  state: Pick<PetStoreState, "characterId" | "characters">,
): PetPackDto | null {
  if (!state.characterId) return null;
  return state.characters.find((c) => c.manifest.id === state.characterId) ?? null;
}

function loadSavedAffinity(): number {
  try {
    const raw = Number(window.localStorage.getItem("ambra.pet.affinity"));
    return Number.isFinite(raw) && raw >= 0 ? raw : 14;
  } catch {
    return 14;
  }
}

function saveAffinity(next: number): void {
  try {
    window.localStorage.setItem("ambra.pet.affinity", String(next));
  } catch {
    // Ignore storage quota errors
  }
}

export interface PetStoreState {
  visible: boolean;
  minimized: boolean;
  desktopMode: boolean;
  avatarEngine: PetAvatarEngine;
  live2dModelUrl: string;
  emotion: PetEmotion;
  motion: PetMotion;
  bubbleText: string;
  bubbleTargetTab: PetTargetTab;
  affinity: number;
  focusRunning: boolean;
  focusRemainingSec: number;
  completedPomodoros: number;
  /** Installed custom character id (`null` = built-in character). */
  characterId: string | null;
  characters: PetPackDto[];
  charactersLoading: boolean;
  characterError: string | null;
  communityCatalog: CommunityPetItemDto[];
  communityLoading: boolean;
  communityError: string | null;

  setVisible: (visible: boolean) => void;
  setMinimized: (minimized: boolean) => void;
  setDesktopMode: (open: boolean) => void;
  setAvatarEngine: (engine: PetAvatarEngine) => void;
  setLive2dModelUrl: (url: string) => void;
  say: (
    text: string,
    emotion?: PetEmotion,
    motion?: PetMotion,
    targetTab?: PetTargetTab,
  ) => void;
  patHead: (activeNoteTitle?: string) => void;
  pokeCheek: () => void;
  passBall: () => void;
  addAffinity: (delta: number) => void;
  syncAffinityFromBackend: (affinity: number | undefined) => void;
  startFocus: (minutes?: number) => void;
  pauseFocus: () => void;
  resetFocus: (minutes?: number) => void;
  tickFocus: () => boolean;
  loadCharacters: () => Promise<PetPackDto[]>;
  syncCharacterFromConfig: (
    cfg: Partial<Pick<AppConfig, "petCharacterId">>,
  ) => Promise<void>;
  applyCharacter: (id: string | null) => Promise<boolean>;
  installCharacterFromDir: (path: string) => Promise<PetPackDto | null>;
  installCharacterFromZip: (path: string) => Promise<PetPackDto | null>;
  loadCommunityCatalog: () => Promise<CommunityPetItemDto[]>;
  installCommunityCharacter: (
    req: CommunityPetInstallRequest,
  ) => Promise<PetPackDto | null>;
  installCharacterFromUrl: (url: string) => Promise<PetPackDto | null>;
  createCharacter: (req: PetCreateRequest) => Promise<PetPackDto | null>;
  deleteCharacter: (id: string) => Promise<boolean>;
  writeCharacterTemplate: () => Promise<string | null>;
  openCharacterDir: () => Promise<void>;
  reset: () => void;
}

const DEFAULT_FOCUS_SEC = 25 * 60;

export const usePetStore = create<PetStoreState>((set, get) => ({
  visible: true,
  minimized: true,
  desktopMode: false,
  avatarEngine: "ambra-chan",
  live2dModelUrl: LIVE2D_PRESET_MODELS[0].url,
  emotion: "idle",
  motion: "none",
  bubbleText: BUILTIN_GREETING,
  bubbleTargetTab: null,
  affinity: typeof window !== "undefined" ? loadSavedAffinity() : 14,
  focusRunning: false,
  focusRemainingSec: DEFAULT_FOCUS_SEC,
  completedPomodoros: 0,
  characterId: null,
  characters: [],
  charactersLoading: false,
  characterError: null,
  communityCatalog: [],
  communityLoading: false,
  communityError: null,

  setVisible: (visible) => set({ visible }),
  setMinimized: (minimized) => set({ minimized }),
  setDesktopMode: (desktopMode) => set({ desktopMode }),
  setAvatarEngine: (avatarEngine) =>
    set({
      avatarEngine,
      bubbleText:
        avatarEngine === "live2d"
          ? "已切换至开源 l2d (Live2D) 渲染引擎~"
          : `已切换回零延迟内置『${BUILTIN_PET_NAME}』互动立绘~`,
    }),
  setLive2dModelUrl: (live2dModelUrl) => set({ live2dModelUrl }),

  say: (bubbleText, emotion, motion = "none", bubbleTargetTab = null) =>
    set((s) => ({
      bubbleText,
      emotion: emotion ?? (s.focusRunning ? "focus" : s.emotion),
      motion,
      bubbleTargetTab,
    })),

  addAffinity: (delta) =>
    set((s) => {
      const next = Math.max(0, s.affinity + delta);
      saveAffinity(next);
      return { affinity: next };
    }),

  syncAffinityFromBackend: (affinity) => {
    if (typeof affinity !== "number" || !Number.isFinite(affinity) || affinity < 0) {
      return;
    }
    saveAffinity(affinity);
    set({ affinity });
  },

  patHead: (activeNoteTitle) => {
    const state = get();
    const nextAffinity = state.affinity + 2;
    saveAffinity(nextAffinity);
    void Promise.resolve(companionRecordPetInteraction("pat")).catch(() => {});
    const lines = findActiveCharacter(state)?.manifest.lines;
    const line = activeNoteTitle
      ? `正在陪你写《${activeNoteTitle}》~ 打气能量 +2 🏀`
      : pickLine(lines?.pat ?? lines?.idle, PAT_LINES, nextAffinity);
    set({
      affinity: nextAffinity,
      emotion: "happy",
      motion: "bounce",
      bubbleText: line,
      bubbleTargetTab: null,
    });
  },

  pokeCheek: () => {
    const state = get();
    const nextAffinity = state.affinity + 1;
    saveAffinity(nextAffinity);
    void Promise.resolve(companionRecordPetInteraction("poke")).catch(() => {});
    const lines = findActiveCharacter(state)?.manifest.lines;
    set({
      affinity: nextAffinity,
      emotion: "shy",
      motion: "wave",
      bubbleText: pickLine(lines?.poke ?? lines?.idle, POKE_LINES, nextAffinity),
      bubbleTargetTab: null,
    });
  },

  passBall: () => {
    const state = get();
    const nextAffinity = state.affinity + 1;
    saveAffinity(nextAffinity);
    void Promise.resolve(companionRecordPetInteraction("pass")).catch(() => {});
    const lines = findActiveCharacter(state)?.manifest.lines;
    set({
      affinity: nextAffinity,
      emotion: "happy",
      motion: "sparkle",
      bubbleText: pickLine(lines?.idle, PASS_LINES, nextAffinity),
      bubbleTargetTab: null,
    });
  },

  startFocus: (minutes) =>
    set((s) => ({
      focusRunning: true,
      focusRemainingSec:
        minutes !== undefined
          ? Math.max(1, Math.round(minutes * 60))
          : s.focusRemainingSec > 0
            ? s.focusRemainingSec
            : DEFAULT_FOCUS_SEC,
      emotion: "focus",
      motion: "nod",
      bubbleText: "专注 25 分钟，稳稳命中！🏀",
      bubbleTargetTab: null,
    })),

  pauseFocus: () =>
    set({
      focusRunning: false,
      emotion: "idle",
      motion: "none",
      bubbleText: "先喘口气休息一下，准备好随时继续专注~",
    }),

  resetFocus: (minutes = 25) =>
    set({
      focusRunning: false,
      focusRemainingSec: Math.max(1, Math.round(minutes * 60)),
      emotion: "idle",
      motion: "none",
    }),

  tickFocus: () => {
    const state = get();
    if (!state.focusRunning) return false;
    if (state.focusRemainingSec <= 1) {
      const nextAffinity = state.affinity + 10;
      saveAffinity(nextAffinity);
      void Promise.resolve(companionRecordPetInteraction("pomodoro")).catch(() => {});
      set({
        focusRunning: false,
        focusRemainingSec: DEFAULT_FOCUS_SEC,
        completedPomodoros: state.completedPomodoros + 1,
        affinity: nextAffinity,
        emotion: "happy",
        motion: "sparkle",
        bubbleText: "太棒啦！完成一次专注陪伴 🍅 点『记入日记』留个印记吧！",
        bubbleTargetTab: "editor",
      });
      return true;
    }
    set({ focusRemainingSec: state.focusRemainingSec - 1 });
    return false;
  },

  loadCharacters: async () => {
    set({ charactersLoading: true, characterError: null });
    try {
      const characters = (await petList()) ?? [];
      set({ characters, charactersLoading: false });
      return characters;
    } catch (err) {
      set({ charactersLoading: false, characterError: formatAmbraError(err).message });
      return get().characters;
    }
  },

  syncCharacterFromConfig: async (cfg) => {
    const id = cfg.petCharacterId ?? null;
    if (!id) {
      set({ characterId: null });
      return;
    }
    const characters = await get().loadCharacters();
    const found = characters.find((c) => c.manifest.id === id);
    const greeting = found?.manifest.lines?.greeting;
    set({
      characterId: found ? id : null,
      ...(found
        ? {
            emotion: "idle" as PetEmotion,
            motion: "none" as PetMotion,
            bubbleText: pickLine(greeting, [`嗨~ 我是${found.manifest.name}！`], 0),
          }
        : {}),
    });
  },

  applyCharacter: async (id) => {
    set({ characterError: null });
    try {
      await petApply(id);
    } catch (err) {
      set({ characterError: formatAmbraError(err).message });
      return false;
    }
    if (id === null) {
      set({ characterId: null, bubbleText: BUILTIN_GREETING, emotion: "idle", motion: "none" });
    } else {
      await get().syncCharacterFromConfig({ petCharacterId: id });
    }
    return true;
  },

  installCharacterFromDir: async (path) => {
    set({ characterError: null });
    try {
      const pack = await petInstallFromDir(path);
      await get().loadCharacters();
      return pack;
    } catch (err) {
      set({ characterError: formatAmbraError(err).message });
      return null;
    }
  },

  installCharacterFromZip: async (path) => {
    set({ characterError: null });
    try {
      const pack = await petInstallFromZip(path);
      await get().loadCharacters();
      return pack;
    } catch (err) {
      set({ characterError: formatAmbraError(err).message });
      return null;
    }
  },

  loadCommunityCatalog: async () => {
    set({ communityLoading: true, communityError: null });
    try {
      const items = (await petFetchCommunityCatalog()) ?? [];
      set({ communityCatalog: items, communityLoading: false });
      return items;
    } catch (err) {
      set({
        communityLoading: false,
        communityError: formatAmbraError(err).message,
      });
      return get().communityCatalog;
    }
  },

  installCommunityCharacter: async (req) => {
    set({ characterError: null, communityError: null });
    try {
      const pack = await petInstallCommunityPet(req);
      await get().loadCharacters();
      return pack;
    } catch (err) {
      const msg = formatAmbraError(err).message;
      set({ characterError: msg, communityError: msg });
      return null;
    }
  },

  installCharacterFromUrl: async (url) => {
    set({ characterError: null, communityError: null });
    try {
      const pack = await petInstallFromUrl(url);
      await get().loadCharacters();
      return pack;
    } catch (err) {
      const msg = formatAmbraError(err).message;
      set({ characterError: msg, communityError: msg });
      return null;
    }
  },

  createCharacter: async (req) => {
    set({ characterError: null });
    try {
      const pack = await petCreateFromImages(req);
      await get().loadCharacters();
      return pack;
    } catch (err) {
      set({ characterError: formatAmbraError(err).message });
      return null;
    }
  },

  deleteCharacter: async (id) => {
    set({ characterError: null });
    try {
      await petDelete(id);
      if (get().characterId === id) {
        set({ characterId: null, bubbleText: BUILTIN_GREETING });
      }
      await get().loadCharacters();
      return true;
    } catch (err) {
      set({ characterError: formatAmbraError(err).message });
      return false;
    }
  },

  writeCharacterTemplate: async () => {
    try {
      const dir = await petWriteTemplate();
      if (dir) await customizationOpenDir("templates").catch(() => undefined);
      return dir;
    } catch (err) {
      set({ characterError: formatAmbraError(err).message });
      return null;
    }
  },

  openCharacterDir: async () => {
    try {
      await customizationOpenDir("pets");
    } catch (err) {
      set({ characterError: formatAmbraError(err).message });
    }
  },

  reset: () =>
    set({
      visible: true,
      minimized: true,
      desktopMode: false,
      avatarEngine: "ambra-chan",
      live2dModelUrl: LIVE2D_PRESET_MODELS[0].url,
      emotion: "idle",
      motion: "none",
      bubbleText: BUILTIN_GREETING,
      bubbleTargetTab: null,
      affinity: 14,
      focusRunning: false,
      focusRemainingSec: DEFAULT_FOCUS_SEC,
      completedPomodoros: 0,
      characterId: null,
      characters: [],
      charactersLoading: false,
      characterError: null,
      communityCatalog: [],
      communityLoading: false,
      communityError: null,
    }),
}));
