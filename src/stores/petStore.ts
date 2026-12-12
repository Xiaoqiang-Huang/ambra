import { create } from "zustand";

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

const PAT_LINES = [
  "嘿嘿，头顶暖暖的~ 今天写笔记也很认真呢！",
  "琥珀酱能量满格 ✨ 有什么灵感随时告诉我哦~",
  "摸头收到！我会一直守着你的本地记忆宫殿~",
  "呜哇~ 发型要乱掉啦，不过羁绊值 +2 哟！",
];

const POKE_LINES = [
  "噗…别戳脸颊啦，我正在帮你盯紧待办循环呢 >_<",
  "唔！戳我干嘛，要不要一起开个 25 分钟番茄钟？",
  "被你发现了~ 点击下方『闪念』可以一秒记下想法哦！",
];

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
  addAffinity: (delta: number) => void;
  startFocus: (minutes?: number) => void;
  pauseFocus: () => void;
  resetFocus: (minutes?: number) => void;
  tickFocus: () => boolean;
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
  bubbleText: "嗨~ 我是琥珀酱！摸摸头或点下方按钮试试吧 ✨",
  bubbleTargetTab: null,
  affinity: typeof window !== "undefined" ? loadSavedAffinity() : 14,
  focusRunning: false,
  focusRemainingSec: DEFAULT_FOCUS_SEC,
  completedPomodoros: 0,

  setVisible: (visible) => set({ visible }),
  setMinimized: (minimized) => set({ minimized }),
  setDesktopMode: (desktopMode) => set({ desktopMode }),
  setAvatarEngine: (avatarEngine) =>
    set({
      avatarEngine,
      bubbleText:
        avatarEngine === "live2d"
          ? "已切换至开源 l2d (Live2D) 渲染引擎~"
          : "已切换回零延迟原生『琥珀酱』互动立绘~",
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

  patHead: (activeNoteTitle) => {
    const state = get();
    const nextAffinity = state.affinity + 2;
    saveAffinity(nextAffinity);
    const idx = nextAffinity % PAT_LINES.length;
    const line = activeNoteTitle
      ? `正在陪你写《${activeNoteTitle}》~ 摸头能量 +2 ✨`
      : PAT_LINES[idx];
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
    const idx = nextAffinity % POKE_LINES.length;
    set({
      affinity: nextAffinity,
      emotion: "shy",
      motion: "wave",
      bubbleText: POKE_LINES[idx],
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
      bubbleText: "戴上专注眼镜啦 👓 接下来 25 分钟一起沉浸推进吧！",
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

  reset: () =>
    set({
      visible: true,
      minimized: true,
      desktopMode: false,
      avatarEngine: "ambra-chan",
      live2dModelUrl: LIVE2D_PRESET_MODELS[0].url,
      emotion: "idle",
      motion: "none",
      bubbleText: "嗨~ 我是琥珀酱！摸摸头或点下方按钮试试吧 ✨",
      bubbleTargetTab: null,
      affinity: 14,
      focusRunning: false,
      focusRemainingSec: DEFAULT_FOCUS_SEC,
      completedPomodoros: 0,
    }),
}));
