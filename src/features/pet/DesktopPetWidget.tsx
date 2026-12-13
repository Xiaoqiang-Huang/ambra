import React, { useEffect, useRef, useState } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import {
  BookOpen,
  ExternalLink,
  GripHorizontal,
  Heart,
  MessageCircle,
  Minimize2,
  Pause,
  Play,
  Send,
  Sliders,
  Sparkles,
  Timer,
  Undo2,
  X,
  Zap,
} from "lucide-react";
import { toast } from "../../components";
import {
  listenAmbraEvent,
  petSetDesktopWindow,
  quickCaptureSave,
  vaultCreateDoc,
  vaultReadDoc,
  vaultWriteDoc,
} from "../../lib/ipc";
import type { AmbraNavTab, AmbraTheme } from "../../App";
import { toAssetUrl } from "../../lib/assets";
import { useCompanionStore } from "../../stores/companionStore";
import { pathStem, useEditorStore } from "../../stores/editorStore";
import { useMemoryStore } from "../../stores/memoryStore";
import {
  BUILTIN_PET_NAME,
  findActiveCharacter,
  LIVE2D_PRESET_MODELS,
  type PetEmotion,
  type PetMotion,
  usePetStore,
} from "../../stores/petStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AmbraBuiltinAvatar } from "./AmbraBuiltinAvatar";
import { Live2DCanvas } from "./Live2DCanvas";
import { SpritePet } from "./SpritePet";
import { SpriteSheetPet } from "./SpriteSheetPet";
import "./pet.css";

export interface DesktopPetWidgetProps {
  theme?: AmbraTheme;
  standalone?: boolean;
  autoSubscribe?: boolean;
  onNavigateTab?: (tab: AmbraNavTab) => void;
  onExpandCompanionCabin?: () => void;
}

function formatCountdown(totalSec: number): string {
  const m = Math.floor(totalSec / 60);
  const s = totalSec % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function normalizePetEmotion(raw: string): PetEmotion {
  if (
    raw === "idle" ||
    raw === "happy" ||
    raw === "thinking" ||
    raw === "working" ||
    raw === "shy" ||
    raw === "focus" ||
    raw === "sleepy"
  ) {
    return raw;
  }
  return "happy";
}

function normalizePetMotion(raw: string): PetMotion {
  if (
    raw === "bounce" ||
    raw === "wave" ||
    raw === "sparkle" ||
    raw === "nod"
  ) {
    return raw;
  }
  return "sparkle";
}

function mapMoodToPetEmotion(
  valence: number,
  arousal: number,
  relationMode?: string,
): PetEmotion {
  if (valence >= 0.45) return "happy";
  if (relationMode === "intimate" && valence >= 0.25) return "shy";
  if (valence <= -0.3) return arousal < 0.35 ? "sleepy" : "shy";
  if (arousal >= 0.65) return "focus";
  return "idle";
}

export const DesktopPetWidget: React.FC<DesktopPetWidgetProps> = ({
  theme = "light",
  standalone = false,
  autoSubscribe = true,
  onNavigateTab,
  onExpandCompanionCabin,
}) => {
  const visible = usePetStore((s) => s.visible);
  const minimized = usePetStore((s) => s.minimized);
  const desktopMode = usePetStore((s) => s.desktopMode);
  const avatarEngine = usePetStore((s) => s.avatarEngine);
  const live2dModelUrl = usePetStore((s) => s.live2dModelUrl);
  const emotion = usePetStore((s) => s.emotion);
  const motion = usePetStore((s) => s.motion);
  const bubbleText = usePetStore((s) => s.bubbleText);
  const bubbleTargetTab = usePetStore((s) => s.bubbleTargetTab);
  const affinity = usePetStore((s) => s.affinity);
  const focusRunning = usePetStore((s) => s.focusRunning);
  const focusRemainingSec = usePetStore((s) => s.focusRemainingSec);
  const completedPomodoros = usePetStore((s) => s.completedPomodoros);
  const characterId = usePetStore((s) => s.characterId);
  const characters = usePetStore((s) => s.characters);
  const activeCharacter = findActiveCharacter({ characterId, characters });
  const displayName = activeCharacter?.manifest.name ?? BUILTIN_PET_NAME;
  const applyCharacter = usePetStore((s) => s.applyCharacter);
  const passBall = usePetStore((s) => s.passBall);

  const setMinimized = usePetStore((s) => s.setMinimized);
  const setDesktopMode = usePetStore((s) => s.setDesktopMode);
  const setAvatarEngine = usePetStore((s) => s.setAvatarEngine);
  const setLive2dModelUrl = usePetStore((s) => s.setLive2dModelUrl);
  const say = usePetStore((s) => s.say);
  const patHead = usePetStore((s) => s.patHead);
  const pokeCheek = usePetStore((s) => s.pokeCheek);
  const addAffinity = usePetStore((s) => s.addAffinity);
  const startFocus = usePetStore((s) => s.startFocus);
  const pauseFocus = usePetStore((s) => s.pauseFocus);
  const tickFocus = usePetStore((s) => s.tickFocus);

  const activeDocPath = useEditorStore((s) => s.activeTabPath);
  const pendingCandidates = useMemoryStore((s) => s.pendingCount);
  const prevPendingRef = useRef(pendingCandidates);
  const companionMood = useCompanionStore(
    (s) => s.companionState?.moodLabel ?? null,
  );
  const openLoopCount = useCompanionStore((s) => s.openLoops.length);

  useEffect(() => {
    if (pendingCandidates > prevPendingRef.current && pendingCandidates > 0) {
      say(
        `发现 ${pendingCandidates} 条新记忆候选待审核 → 点气泡前往`,
        "happy",
        "sparkle",
        "memory",
      );
    }
    prevPendingRef.current = pendingCandidates;
  }, [pendingCandidates, say]);

  const [drawerMode, setDrawerMode] = useState<
    "none" | "chat" | "capture" | "model"
  >("none");
  const [miniInput, setMiniInput] = useState("");
  const [customModelDraft, setCustomModelDraft] = useState(live2dModelUrl);

  const bondLevel = Math.floor(affinity / 20) + 1;

  // 25-minute Pomodoro timer tick
  useEffect(() => {
    if (!focusRunning) return undefined;
    const timer = window.setInterval(() => {
      tickFocus();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [focusRunning, tickFocus]);

  const pendingMiniTurnRef = useRef<string | null>(null);

  // Live linkage with Pi Agent tools, pet_express, companion mood/replies, and proactive nudges
  useEffect(() => {
    if (!autoSubscribe) return undefined;
    const unlisteners: Array<() => void> = [];
    let active = true;

    const register = async (p: Promise<() => void>) => {
      try {
        const stop = await p;
        if (typeof stop === "function") {
          if (active) unlisteners.push(stop);
          else stop();
        }
      } catch {
        // Safe no-op outside Tauri runtime
      }
    };

    if (standalone) {
      void useCompanionStore.getState().loadInitial().catch(() => undefined);
      void register(useCompanionStore.getState().subscribeCompanionEvents());
    }

    void Promise.all([
      register(
        listenAmbraEvent("pi:agent-event", (ev) => {
          if (!ev || typeof ev !== "object") return;
          if (ev.type === "tool_execution_start") {
            const label = ev.toolLabel || ev.toolName;
            say(`Pi 引擎正在执行「${label}」… 📖`, "thinking", "nod");
          } else if (ev.type === "tool_execution_end" && !ev.isError) {
            if (ev.toolName === "vault_write_note") {
              addAffinity(2);
              say("已经帮你把笔记稳稳写进本地库啦 ✍️", "working", "sparkle", "editor");
            } else if (ev.toolName === "memory_stage_candidate") {
              addAffinity(2);
              say("新记忆已放入 L2 候选池，点我可去审核 ✨", "happy", "bounce", "memory");
            }
          }
        }),
      ),
      register(
        listenAmbraEvent("pet:express", (ev) => {
          if (!ev) return;
          say(
            ev.bubble || "收到啦 ✨",
            normalizePetEmotion(ev.emotion),
            normalizePetMotion(ev.action),
          );
        }),
      ),
      register(
        listenAmbraEvent("pet:character-changed", (ev) => {
          void usePetStore
            .getState()
            .syncCharacterFromConfig({ petCharacterId: ev?.characterId ?? null });
        }),
      ),
      register(
        listenAmbraEvent("companion:state-updated", (ev) => {
          if (!ev || typeof ev.moodValence !== "number") return;
          const mapped = mapMoodToPetEmotion(
            ev.moodValence,
            ev.moodArousal ?? 0.3,
            ev.relationMode,
          );
          usePetStore.setState({ emotion: mapped });
        }),
      ),
      register(
        listenAmbraEvent("chat:turn-complete", (ev) => {
          if (!ev) return;
          const isMiniReply =
            standalone ||
            (pendingMiniTurnRef.current !== null &&
              pendingMiniTurnRef.current === ev.turnId);
          if (pendingMiniTurnRef.current === ev.turnId) {
            pendingMiniTurnRef.current = null;
          }
          const preview = ev.bubbles?.[0]?.trim();
          if (isMiniReply && preview) {
            const clipped =
              preview.length > 72 ? `${preview.slice(0, 70)}…` : preview;
            const emotion = mapMoodToPetEmotion(
              ev.moodValence ?? 0.35,
              ev.moodArousal ?? 0.4,
            );
            say(clipped, emotion === "idle" ? "happy" : emotion, "nod");
          }
        }),
      ),
      register(
        listenAmbraEvent("companion:proactive-message", (ev) => {
          const preview = ev?.message?.bubbles?.[0];
          if (preview) {
            say(preview, "happy", "wave");
          }
        }),
      ),
    ]);

    return () => {
      active = false;
      for (const fn of unlisteners) fn();
    };
  }, [addAffinity, autoSubscribe, say, standalone]);

  if (!standalone && !visible) {
    return null;
  }

  const activeNoteTitle = activeDocPath ? pathStem(activeDocPath) : undefined;

  const handleOpenTodayDiary = async () => {
    const today = new Date().toISOString().slice(0, 10);
    const diaryPath = `Daily/${today}.md`;
    try {
      await vaultReadDoc(diaryPath);
    } catch {
      try {
        await vaultCreateDoc(
          diaryPath,
          `---\ntitle: ${today} 日记\ntags: [daily]\n---\n\n# ${today} · 今日记录\n\n`,
        );
        await useVaultStore.getState().refreshTree();
      } catch {
        // Ignore if vault not opened yet
      }
    }
    await useEditorStore.getState().openDoc(diaryPath);
    onNavigateTab?.("editor");
    addAffinity(2);
    say(`已为你翻开今日日记《${today}》📖`, "happy", "nod", "editor");
  };

  const handleRecordFocusLog = async () => {
    const now = new Date();
    const today = now.toISOString().slice(0, 10);
    const hhmm = now.toTimeString().slice(0, 5);
    const diaryPath = `Daily/${today}.md`;
    const logLine = `- **${hhmm}** 🍅 与${displayName}完成专注陪伴（累计 ${Math.max(1, completedPomodoros)} 个番茄钟） #focus`;
    try {
      let base = "";
      try {
        const existing = await vaultReadDoc(diaryPath);
        base = existing.content.trimEnd();
      } catch {
        base = `---\ntitle: ${today} 日记\ntags: [daily, focus]\n---\n\n# ${today} · 今日记录`;
      }
      await vaultWriteDoc(diaryPath, `${base}\n${logLine}\n`);
      await useVaultStore.getState().refreshTree();
      await useEditorStore.getState().openDoc(diaryPath);
      onNavigateTab?.("editor");
      addAffinity(3);
      say(`已将专注印记写入 ${diaryPath} ✨`, "happy", "sparkle", "editor");
      toast.success(`专注记录已写入 ${diaryPath}`);
    } catch {
      say("请先打开一个本地笔记库，就能写入今日专注日记啦~", "thinking");
    }
  };

  const handleMiniSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const text = miniInput.trim();
    if (!text) return;
    setMiniInput("");

    if (drawerMode === "capture") {
      try {
        const receipt = await quickCaptureSave(text, ["桌宠闪念"]);
        addAffinity(2);
        say(`闪念已存好：${receipt.path} ✨`, "happy", "bounce", "editor");
        setDrawerMode("none");
      } catch {
        say("闪念保存失败，请确认已打开本地 Vault~", "thinking");
      }
      return;
    }

    if (drawerMode === "chat") {
      onExpandCompanionCabin?.();
      say("正在连接 Pi Agent 为你思考回复… 💭", "thinking", "nod");
      setDrawerMode("none");
      const turnId = await useCompanionStore
        .getState()
        .sendMessage(text, "auto", activeDocPath ?? undefined);
      if (turnId) {
        pendingMiniTurnRef.current = turnId;
        addAffinity(2);
      }
    }
  };

  const handleToggleDesktopWindow = async () => {
    const targetOpen = standalone ? false : !desktopMode;
    try {
      const opened = await petSetDesktopWindow(targetOpen);
      setDesktopMode(opened);
      if (standalone && !targetOpen) {
        const win = getCurrentWebviewWindow();
        await win.hide();
      } else if (opened) {
        say(`已释放独立透明桌面${displayName}！可拖拽到屏幕任意位置 ✨`, "happy", "sparkle");
      } else {
        say(`已将桌面${displayName}收回工作台~`, "idle", "nod");
      }
    } catch {
      say("独立透明桌面窗需要在桌面客户端环境开启哦~", "shy");
    }
  };

  const handleStartWindowDrag = async () => {
    if (!standalone) return;
    try {
      await getCurrentWebviewWindow().startDragging();
    } catch {
      // Safe no-op in browser preview / Vitest
    }
  };

  if (!standalone && minimized) {
    return (
      <button
        type="button"
        className="ambra-pet-mini-pill"
        data-theme={theme}
        data-testid="desktop-pet-minimized"
        aria-label="唤醒桌宠"
        onClick={() => setMinimized(false)}
      >
        <span className="ambra-pet-mini-dot" aria-hidden="true">
          {activeCharacter ? "✨" : "🏀"}
        </span>
        <span>{displayName} · Lv.{bondLevel}</span>
        {focusRunning && (
          <span className="ambra-pet-mini-timer">
            {formatCountdown(focusRemainingSec)}
          </span>
        )}
      </button>
    );
  }

  return (
    <section
      className={`ambra-pet-dock${standalone ? " is-standalone" : ""}`}
      data-theme={theme}
      data-testid={standalone ? "desktop-pet-standalone" : "desktop-pet-widget"}
      aria-label={`${displayName} · 互动桌宠`}
    >
      {/* Top Status & Drag Handle */}
      <div
        className="ambra-pet-header"
        onMouseDown={() => {
          if (standalone) void handleStartWindowDrag();
        }}
      >
        <div className="ambra-pet-badges">
          <span className="ambra-pet-bond-pill" title={`羁绊值 ${affinity}`}>
            <Heart size={10} />
            <span>Lv.{bondLevel}</span>
          </span>
          {companionMood && (
            <span className="ambra-pet-mood-tag">{companionMood}</span>
          )}
          {pendingCandidates > 0 && (
            <button
              type="button"
              className="ambra-pet-alert-tag"
              title="查看待审核记忆候选"
              onClick={() => onNavigateTab?.("memory")}
            >
              记忆+{pendingCandidates}
            </button>
          )}
          {openLoopCount > 0 && (
            <span className="ambra-pet-loop-tag" title="当前待跟进 Open Loops">
              待办·{openLoopCount}
            </span>
          )}
        </div>

        <div className="ambra-pet-win-btns">
          {standalone && (
            <span className="ambra-pet-drag-grip" title="按住拖拽桌宠位置">
              <GripHorizontal size={13} />
            </span>
          )}
          <button
            type="button"
            className="ambra-pet-win-btn"
            aria-label={standalone ? "收回桌宠窗口" : "最小化桌宠"}
            title={standalone ? "收回工作台" : "收起为迷你徽章"}
            onClick={() => {
              if (standalone) {
                void handleToggleDesktopWindow();
              } else {
                setMinimized(true);
              }
            }}
          >
            {standalone ? <X size={12} /> : <Minimize2 size={12} />}
          </button>
        </div>
      </div>

      {/* Speech Bubble (Clickable when linked to a feature tab) */}
      <div
        className={`ambra-pet-bubble${bubbleTargetTab ? " is-clickable" : ""}`}
        data-testid="desktop-pet-bubble"
        role={bubbleTargetTab ? "button" : "status"}
        tabIndex={bubbleTargetTab ? 0 : undefined}
        onClick={() => {
          if (bubbleTargetTab) {
            onNavigateTab?.(bubbleTargetTab);
          }
        }}
        onKeyDown={(e) => {
          if (bubbleTargetTab && (e.key === "Enter" || e.key === " ")) {
            e.preventDefault();
            onNavigateTab?.(bubbleTargetTab);
          }
        }}
      >
        <span>{bubbleText}</span>
      </div>

      {/* Focus Pomodoro Countdown Pill */}
      {(focusRunning || completedPomodoros > 0) && (
        <div className="ambra-pet-focus-bar" data-testid="pet-focus-bar">
          <Timer size={12} />
          <span className="ambra-pet-focus-clock">
            {formatCountdown(focusRemainingSec)}
          </span>
          <button
            type="button"
            className="ambra-pet-focus-log-btn"
            onClick={() => void handleRecordFocusLog()}
          >
            记入日记
          </button>
        </div>
      )}

      {/* Character Stage: custom character pack (sprite / spritesheet / Live2D) or built-in mascot */}
      <div className="ambra-pet-character-wrap" data-character={activeCharacter?.manifest.id ?? "builtin"}>
        {activeCharacter?.manifest.renderer === "sprite" ? (
          <SpritePet
            character={activeCharacter}
            emotion={emotion}
            motion={motion}
            onPatHead={() => patHead(activeNoteTitle)}
            onPokeCheek={() => pokeCheek()}
          />
        ) : activeCharacter?.manifest.renderer === "spritesheet" ? (
          <SpriteSheetPet
            character={activeCharacter}
            emotion={emotion}
            motion={motion}
            onPatHead={() => patHead(activeNoteTitle)}
            onPokeCheek={() => pokeCheek()}
          />
        ) : activeCharacter?.manifest.renderer === "live2d" ? (
          <Live2DCanvas
            modelUrl={toAssetUrl(activeCharacter.modelPath)}
            scale={activeCharacter.manifest.live2d?.scale ?? 1}
            emotion={emotion}
            motion={motion}
            onPatHead={() => patHead(activeNoteTitle)}
            onPokeCheek={() => pokeCheek()}
          />
        ) : avatarEngine === "live2d" ? (
          <Live2DCanvas
            modelUrl={live2dModelUrl}
            emotion={emotion}
            motion={motion}
            onPatHead={() => patHead(activeNoteTitle)}
            onPokeCheek={() => pokeCheek()}
          />
        ) : (
          <AmbraBuiltinAvatar
            emotion={emotion}
            motion={motion}
            onPatHead={() => patHead(activeNoteTitle)}
            onPokeCheek={() => pokeCheek()}
          />
        )}
      </div>

      {/* Expandable Mini Drawer: Quick Chat / Quick Capture / Live2D Model Switcher */}
      {drawerMode !== "none" && (
        <div className="ambra-pet-drawer" data-testid="desktop-pet-drawer">
          {drawerMode === "model" && activeCharacter ? (
            <div className="ambra-pet-model-box" data-testid="pet-custom-character-info">
              <span className="ambra-pet-character-note">
                当前角色：{activeCharacter.manifest.name}（
                {activeCharacter.manifest.renderer === "live2d"
                  ? "Live2D"
                  : activeCharacter.manifest.renderer === "spritesheet"
                    ? "精灵图动画"
                    : "图片角色"}
                ）
              </span>
              <button
                type="button"
                className="ambra-pet-chip"
                onClick={() => void applyCharacter(null)}
              >
                <Undo2 size={11} /> 恢复内置「{BUILTIN_PET_NAME}」
              </button>
            </div>
          ) : drawerMode === "model" ? (
            <div className="ambra-pet-model-box">
              <div className="ambra-pet-engine-switch">
                <button
                  type="button"
                  className={`ambra-pet-chip${avatarEngine === "ambra-chan" ? " is-active" : ""}`}
                  onClick={() => setAvatarEngine("ambra-chan")}
                >
                  内置·{BUILTIN_PET_NAME}
                </button>
                <button
                  type="button"
                  className={`ambra-pet-chip${avatarEngine === "live2d" ? " is-active" : ""}`}
                  onClick={() => setAvatarEngine("live2d")}
                >
                  开源 Live2D (l2d)
                </button>
              </div>
              {avatarEngine === "live2d" && (
                <>
                  <select
                    className="ambra-pet-mini-select"
                    aria-label="选择开源 Live2D 预设模型"
                    value={
                      LIVE2D_PRESET_MODELS.some((m) => m.url === live2dModelUrl)
                        ? live2dModelUrl
                        : "custom"
                    }
                    onChange={(e) => {
                      if (e.target.value !== "custom") {
                        setLive2dModelUrl(e.target.value);
                        setCustomModelDraft(e.target.value);
                      }
                    }}
                  >
                    {LIVE2D_PRESET_MODELS.map((m) => (
                      <option key={m.id} value={m.url}>
                        {m.name}
                      </option>
                    ))}
                    <option value="custom">自定义 .model3.json 地址</option>
                  </select>
                  <div className="ambra-pet-mini-form">
                    <input
                      type="text"
                      className="ambra-pet-mini-input"
                      aria-label="自定义 Live2D 模型路径"
                      placeholder="输入本地或远程 .model3.json"
                      value={customModelDraft}
                      onChange={(e) => setCustomModelDraft(e.target.value)}
                    />
                    <button
                      type="button"
                      className="ambra-pet-send-btn"
                      onClick={() => {
                        if (customModelDraft.trim()) {
                          setLive2dModelUrl(customModelDraft.trim());
                        }
                      }}
                    >
                      加载
                    </button>
                  </div>
                </>
              )}
            </div>
          ) : (
            <form className="ambra-pet-mini-form" onSubmit={(e) => void handleMiniSubmit(e)}>
              <input
                type="text"
                className="ambra-pet-mini-input"
                aria-label={drawerMode === "chat" ? "向桌宠发送快聊" : "桌宠快速记闪念"}
                placeholder={
                  drawerMode === "chat"
                    ? `和${displayName}快聊 (联动 Pi Agent)…`
                    : "一句话闪念存入 Inbox…"
                }
                value={miniInput}
                onChange={(e) => setMiniInput(e.target.value)}
              />
              <button
                type="submit"
                className="ambra-pet-send-btn"
                aria-label="提交桌宠输入"
              >
                <Send size={12} />
              </button>
            </form>
          )}
        </div>
      )}

      {/* Quick Action Bar Connecting Core Client Features */}
      <div className="ambra-pet-actions" role="toolbar" aria-label="桌宠快捷交互栏">
        <button
          type="button"
          className="ambra-pet-action-btn"
          aria-label="摸头打气"
          title="摸头打气 (+2 羁绊)"
          onClick={() => patHead(activeNoteTitle)}
        >
          <Sparkles size={12} />
          <span>打气</span>
        </button>

        <button
          type="button"
          className="ambra-pet-action-btn"
          aria-label="传球律动"
          title="传球律动 (+1 羁绊)"
          onClick={() => passBall()}
        >
          <span aria-hidden="true">🏀</span>
          <span>传球</span>
        </button>

        {!standalone && (
          <button
            type="button"
            className={`ambra-pet-action-btn${drawerMode === "chat" ? " is-active" : ""}`}
            aria-label="桌宠快聊"
            title="联动 Pi Agent 快聊"
            onClick={() =>
              setDrawerMode((m) => (m === "chat" ? "none" : "chat"))
            }
          >
            <MessageCircle size={12} />
            <span>快聊</span>
          </button>
        )}

        <button
          type="button"
          className={`ambra-pet-action-btn${drawerMode === "capture" ? " is-active" : ""}`}
          aria-label="桌宠记闪念"
          title="一秒存入本地 Inbox 闪念"
          onClick={() =>
            setDrawerMode((m) => (m === "capture" ? "none" : "capture"))
          }
        >
          <Zap size={12} />
          <span>闪念</span>
        </button>

        <button
          type="button"
          className={`ambra-pet-action-btn${focusRunning ? " is-active" : ""}`}
          aria-label={focusRunning ? "暂停桌宠番茄钟" : "开启桌宠专注番茄钟"}
          title="25 分钟专注陪伴番茄钟"
          onClick={() => (focusRunning ? pauseFocus() : startFocus())}
        >
          {focusRunning ? <Pause size={12} /> : <Play size={12} />}
          <span>专注</span>
        </button>

        {!standalone && (
          <button
            type="button"
            className="ambra-pet-action-btn"
            aria-label="打开今日日记"
            title="打开或创建今日 Daily 日记"
            onClick={() => void handleOpenTodayDiary()}
          >
            <BookOpen size={12} />
            <span>日记</span>
          </button>
        )}

        <button
          type="button"
          className={`ambra-pet-action-btn${drawerMode === "model" ? " is-active" : ""}`}
          aria-label="切换 Live2D 模型"
          title="切换内置立绘 / 开源 l2d Live2D 模型"
          onClick={() =>
            setDrawerMode((m) => (m === "model" ? "none" : "model"))
          }
        >
          <Sliders size={12} />
        </button>

        {!standalone && (
          <button
            type="button"
            className={`ambra-pet-action-btn${desktopMode ? " is-active" : ""}`}
            aria-label="释放透明桌面桌宠"
            title="释放为独立透明置顶桌面桌宠窗口"
            onClick={() => void handleToggleDesktopWindow()}
          >
            <ExternalLink size={12} />
          </button>
        )}
      </div>
    </section>
  );
};
