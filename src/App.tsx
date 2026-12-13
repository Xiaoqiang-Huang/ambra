import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  Activity,
  Brain,
  Cat,
  FileText,
  Moon,
  Network,
  Palette,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  Search,
  Settings,
  Sparkles,
  Sun,
} from "lucide-react";
import { ToastContainer } from "./components";
import { ChatCabin } from "./features/companion";
import { MemoryWorkbench } from "./features/memory";
import { OnboardingWizard } from "./features/onboarding/OnboardingWizard";
import { DesktopPetWidget } from "./features/pet";
import { QuickCaptureCapsule } from "./features/quick-capture";
import { SettingsWorkbench } from "./features/settings";
import type { SettingsSectionFilter } from "./features/settings/SettingsWorkbench";
import { ActivityTimeline } from "./features/timeline";
import {
  FileTree,
  GlobalSearch,
  GraphView,
  QuickSwitcher,
  VaultWorkbench,
} from "./features/vault";
import type { ScreenSenseStatusDto } from "./lib/types";
import { listenAmbraEvent, settingsGet } from "./lib/ipc";
import { useCompanionStore } from "./stores/companionStore";
import { useMemoryStore } from "./stores/memoryStore";
import { usePetStore } from "./stores/petStore";
import { useScreenSenseStore } from "./stores/screenSenseStore";
import { useSettingsStore } from "./stores/settingsStore";
import { useThemeStore } from "./stores/themeStore";
import { useVaultStore } from "./stores/vaultStore";
import "./styles/luminous-glass.css";

export type AmbraNavTab =
  | "editor"
  | "search"
  | "memory"
  | "timeline"
  | "graph"
  | "settings";

export type CabinMode = "expanded" | "ribbon" | "collapsed";
export type AmbraTheme = "light" | "dark";
export type AppRoute = "main" | "quick-capture" | "desktop-pet";

export interface CenterViewSlotContext {
  activeTab: AmbraNavTab;
  setActiveTab: (tab: AmbraNavTab) => void;
  theme: AmbraTheme;
  toggleTheme: () => void;
}

export interface RightCabinSlotContext {
  cabinMode: CabinMode;
  setCabinMode: (mode: CabinMode) => void;
  activeTab: AmbraNavTab;
  theme: AmbraTheme;
}

export interface QuickCaptureSlotContext {
  theme: AmbraTheme;
}

export interface SettingsSlotContext {
  theme: AmbraTheme;
  toggleTheme: () => void;
}

export interface OnboardingGateContext {
  completeOnboarding: () => void;
  theme: AmbraTheme;
}

export type SlotRenderer<TContext> =
  | React.ReactNode
  | ((context: TContext) => React.ReactNode);

export interface AppProps {
  initialTheme?: AmbraTheme;
  initialTab?: AmbraNavTab;
  initialCabinMode?: CabinMode;
  initialRoute?: AppRoute;
  onboardingCompleted?: boolean;
  onCompleteOnboarding?: () => void;
  autoBootstrap?: boolean;
  screenStatus?: Pick<ScreenSenseStatusDto, "enabled" | "state">;
  CenterViewSlot?: SlotRenderer<CenterViewSlotContext>;
  RightCabinSlot?: SlotRenderer<RightCabinSlotContext>;
  QuickCaptureRoute?: SlotRenderer<QuickCaptureSlotContext>;
  SettingsSlot?: SlotRenderer<SettingsSlotContext>;
  OnboardingGate?: SlotRenderer<OnboardingGateContext>;
}

interface NavItemConfig {
  id: AmbraNavTab;
  label: string;
  icon: React.ReactNode;
}

const NAV_ITEMS: NavItemConfig[] = [
  { id: "editor", label: "工作台笔记", icon: <FileText size={16} /> },
  { id: "search", label: "混合检索", icon: <Search size={16} /> },
  { id: "memory", label: "五维记忆", icon: <Brain size={16} /> },
  { id: "timeline", label: "屏幕时间轴", icon: <Activity size={16} /> },
  { id: "graph", label: "知识图谱", icon: <Network size={16} /> },
  { id: "settings", label: "系统设置", icon: <Settings size={16} /> },
];

function resolveSlot<T>(
  slot: SlotRenderer<T> | undefined,
  context: T,
): React.ReactNode | null {
  if (slot === undefined || slot === null) {
    return null;
  }
  if (typeof slot === "function") {
    return slot(context);
  }
  return slot;
}

export function detectAppRoute(
  search = typeof window !== "undefined" ? window.location.search : "",
  hash = typeof window !== "undefined" ? window.location.hash : "",
): AppRoute {
  const params = new URLSearchParams(search);
  if (params.get("window") === "quick-capture") {
    return "quick-capture";
  }
  if (params.get("window") === "desktop-pet") {
    return "desktop-pet";
  }
  if (hash === "#/quick-capture" || hash.startsWith("#/quick-capture?")) {
    return "quick-capture";
  }
  if (hash === "#/desktop-pet" || hash.startsWith("#/desktop-pet?")) {
    return "desktop-pet";
  }
  return "main";
}

export function App({
  initialTheme = "light",
  initialTab = "editor",
  initialCabinMode = "expanded",
  initialRoute,
  onboardingCompleted: initialOnboardingCompleted,
  onCompleteOnboarding,
  autoBootstrap = false,
  screenStatus,
  CenterViewSlot,
  RightCabinSlot,
  QuickCaptureRoute,
  SettingsSlot,
  OnboardingGate,
}: AppProps) {
  const [theme, setTheme] = useState<AmbraTheme>(initialTheme);
  const [activeTab, setActiveTab] = useState<AmbraNavTab>(initialTab);
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [cabinMode, setCabinMode] = useState<CabinMode>(initialCabinMode);
  const [zenMode, setZenMode] = useState(false);
  const zenPrevLayoutRef = useRef<{
    leftCollapsed: boolean;
    cabinMode: CabinMode;
  }>({ leftCollapsed: false, cabinMode: initialCabinMode });
  const [leftWidth, setLeftWidth] = useState<number>(() => {
    try {
      const raw = Number(window.localStorage.getItem("ambra.leftWidth"));
      return Number.isFinite(raw) && raw >= 184 && raw <= 340 ? raw : 216;
    } catch {
      return 216;
    }
  });
  const [rightWidth, setRightWidth] = useState<number>(() => {
    try {
      const raw = Number(window.localStorage.getItem("ambra.rightWidth"));
      return Number.isFinite(raw) && raw >= 280 && raw <= 480 ? raw : 328;
    } catch {
      return 328;
    }
  });
  const [onboardingDone, setOnboardingDone] = useState<boolean>(
    initialOnboardingCompleted ?? true,
  );
  const [quickSwitcherOpen, setQuickSwitcherOpen] = useState(false);
  const [settingsSection, setSettingsSection] =
    useState<SettingsSectionFilter>("all");
  const [pendingSearchQuery, setPendingSearchQuery] = useState<
    string | undefined
  >(undefined);
  const pendingCandidateCount = useMemoryStore((s) => s.pendingCount);
  const storeScreenStatus = useScreenSenseStore((s) => s.status);
  const petVisible = usePetStore((s) => s.visible);
  const setPetVisible = usePetStore((s) => s.setVisible);
  const setPetMinimized = usePetStore((s) => s.setMinimized);

  const route = initialRoute ?? detectAppRoute();

  // Follow the shared theme store (custom theme packs, system mode, live designer preview).
  useEffect(
    () =>
      useThemeStore.subscribe((state, prev) => {
        if (state.revision !== prev.revision) {
          setTheme(state.resolved);
        }
      }),
    [],
  );

  // Cross-window sync: theme / pet character changes broadcast by the backend, plus initial
  // appearance load for the lightweight quick-capture and desktop-pet windows.
  useEffect(() => {
    if (!autoBootstrap) return undefined;
    let cancelled = false;
    const stops: Array<() => void> = [];
    const keep = (p: Promise<() => void>) => {
      p.then((stop) => {
        if (cancelled) stop();
        else stops.push(stop);
      }).catch(() => undefined);
    };
    keep(
      listenAmbraEvent("theme:changed", (ev) => {
        void useThemeStore.getState().syncFromConfig(ev);
      }),
    );
    keep(
      listenAmbraEvent("pet:character-changed", (ev) => {
        void usePetStore
          .getState()
          .syncCharacterFromConfig({ petCharacterId: ev.characterId });
      }),
    );
    if (route === "quick-capture" || route === "desktop-pet") {
      settingsGet()
        .then(async (cfg) => {
          if (cancelled || !cfg) return;
          await useThemeStore.getState().syncFromConfig(cfg);
          await usePetStore.getState().syncCharacterFromConfig(cfg);
        })
        .catch(() => undefined);
    }
    return () => {
      cancelled = true;
      for (const stop of stops) stop();
    };
  }, [autoBootstrap, route]);

  useEffect(() => {
    if (!autoBootstrap || route === "quick-capture" || route === "desktop-pet") {
      return;
    }

    let cancelled = false;
    let unlisten: (() => void) | undefined;
    let unlistenScreen: (() => void) | undefined;
    let unlistenCandidates: (() => void) | undefined;
    let unlistenCompanion: (() => void) | undefined;

    const bootstrap = async () => {
      const cfg = await useSettingsStore.getState().loadSettings();
      if (!cancelled && cfg) {
        if (initialOnboardingCompleted === undefined) {
          setOnboardingDone(cfg.onboardingCompleted);
        }
        await useThemeStore.getState().syncFromConfig(cfg);
        await usePetStore.getState().syncCharacterFromConfig(cfg);
        if (cfg.vaultPath) {
          await useVaultStore
            .getState()
            .openOrCreateVault(cfg.vaultPath, false);
        }
      }

      const stop = await useVaultStore.getState().subscribeWatcherEvents();
      if (cancelled) {
        stop();
      } else {
        unlisten = stop;
      }

      const loadedScreenStatus = await useScreenSenseStore
        .getState()
        .loadStatus();
      if (!cancelled && loadedScreenStatus) {
        const stopScreen = await useScreenSenseStore
          .getState()
          .subscribeScreenEvents();
        if (cancelled) {
          stopScreen();
        } else {
          unlistenScreen = stopScreen;
        }
      }

      if (!cancelled && cfg?.vaultPath) {
        await useMemoryStore.getState().loadCandidates("pending");
        if (!cancelled) {
          const stopCandidates = await useMemoryStore
            .getState()
            .subscribeCandidateEvents();
          if (cancelled) {
            stopCandidates();
          } else {
            unlistenCandidates = stopCandidates;
          }
        }
        // Keep companion turn/proactive/state subscriptions alive even when ChatCabin is collapsed
        if (!cancelled) {
          const stopCompanion = await useCompanionStore
            .getState()
            .subscribeCompanionEvents();
          if (cancelled) {
            stopCompanion();
          } else {
            unlistenCompanion = stopCompanion;
          }
        }
      }
    };

    void bootstrap();

    return () => {
      cancelled = true;
      unlisten?.();
      unlistenScreen?.();
      unlistenCandidates?.();
      unlistenCompanion?.();
    };
  }, [autoBootstrap, initialOnboardingCompleted, route]);

  const toggleZenMode = useCallback(() => {
    setZenMode((prev) => {
      if (!prev) {
        zenPrevLayoutRef.current = { leftCollapsed, cabinMode };
        setLeftCollapsed(true);
        setCabinMode("collapsed");
        return true;
      }
      setLeftCollapsed(zenPrevLayoutRef.current.leftCollapsed);
      setCabinMode(zenPrevLayoutRef.current.cabinMode);
      return false;
    });
  }, [leftCollapsed, cabinMode]);

  const startPaneResize = useCallback(
    (side: "left" | "right", startClientX: number) => {
      const initialWidth = side === "left" ? leftWidth : rightWidth;
      const onMove = (ev: PointerEvent) => {
        const delta = ev.clientX - startClientX;
        if (side === "left") {
          const next = Math.round(Math.min(340, Math.max(184, initialWidth + delta)));
          setLeftWidth(next);
          try {
            window.localStorage.setItem("ambra.leftWidth", String(next));
          } catch {
            // ignore storage quota errors
          }
        } else {
          const next = Math.round(Math.min(480, Math.max(280, initialWidth - delta)));
          setRightWidth(next);
          try {
            window.localStorage.setItem("ambra.rightWidth", String(next));
          } catch {
            // ignore storage quota errors
          }
        }
      };
      const onUp = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    },
    [leftWidth, rightWidth],
  );

  useEffect(() => {
    if (route === "quick-capture" || route === "desktop-pet") return;

    const handleGlobalShortcuts = (e: KeyboardEvent) => {
      const hasMod = e.ctrlKey || e.metaKey;
      if (!hasMod) return;

      const key = e.key.toLowerCase();
      if (key === "o" && !e.shiftKey) {
        e.preventDefault();
        setQuickSwitcherOpen(true);
        return;
      }
      if (key === "f" && e.shiftKey) {
        e.preventDefault();
        setActiveTab("search");
        return;
      }
      if (key === "z" && e.shiftKey) {
        e.preventDefault();
        toggleZenMode();
        return;
      }
      if (key === "," && !e.shiftKey) {
        e.preventDefault();
        setActiveTab("settings");
        return;
      }
      if (key === "\\" && !e.shiftKey) {
        e.preventDefault();
        setLeftCollapsed((v) => !v);
      }
    };

    window.addEventListener("keydown", handleGlobalShortcuts);
    return () => window.removeEventListener("keydown", handleGlobalShortcuts);
  }, [route, toggleZenMode]);

  const toggleTheme = () => {
    const next: AmbraTheme = theme === "light" ? "dark" : "light";
    setTheme(next);
    void useThemeStore.getState().applyMode(next);
  };

  const openAppearanceSettings = () => {
    setSettingsSection("appearance");
    setActiveTab("settings");
  };

  if (route === "quick-capture") {
    const customQuickCapture = resolveSlot(QuickCaptureRoute, { theme });
    return customQuickCapture ?? <QuickCaptureCapsule theme={theme} />;
  }

  if (route === "desktop-pet") {
    return (
      <div className="ambra-desktop-pet-route" data-theme={theme}>
        <DesktopPetWidget
          theme={theme}
          standalone
          autoSubscribe={autoBootstrap}
        />
      </div>
    );
  }

  if (!onboardingDone) {
    const completeOnboarding = () => {
      setOnboardingDone(true);
      onCompleteOnboarding?.();
    };
    const customOnboarding = resolveSlot(OnboardingGate, {
      theme,
      completeOnboarding,
    });
    return (
      <div
        className="ambra-workbench"
        data-theme={theme}
        data-testid="onboarding-gate-host"
      >
        {customOnboarding ?? (
          <OnboardingWizard theme={theme} onComplete={completeOnboarding} />
        )}
        <ToastContainer />
      </div>
    );
  }

  const activeNav = NAV_ITEMS.find((item) => item.id === activeTab) ?? NAV_ITEMS[0];
  const effectiveScreenStatus = screenStatus ??
    storeScreenStatus ?? { enabled: false, state: "off" };
  const screenLabel = effectiveScreenStatus.enabled
    ? `屏幕感知 · ${effectiveScreenStatus.state}`
    : "屏幕感知已关闭";

  const renderCenterStage = () => {
    if (activeTab === "settings") {
      const customSettings = resolveSlot(SettingsSlot, { theme, toggleTheme });
      if (customSettings !== null) {
        return customSettings;
      }
      return (
        <SettingsWorkbench
          key={settingsSection}
          theme={theme}
          initialSection={settingsSection}
          onThemeChange={(nextTheme) => setTheme(nextTheme)}
        />
      );
    }

    const customCenter = resolveSlot(CenterViewSlot, {
      activeTab,
      setActiveTab,
      theme,
      toggleTheme,
    });
    if (customCenter !== null) {
      return customCenter;
    }

    if (activeTab === "editor") {
      return (
        <VaultWorkbench
          theme={theme}
          zenMode={zenMode}
          onToggleZenMode={toggleZenMode}
          cabinCollapsed={cabinMode === "collapsed"}
          onExpandCabin={() => setCabinMode("expanded")}
          onOpenQuickSwitcher={() => setQuickSwitcherOpen(true)}
          onSearchTag={(tag) => {
            setPendingSearchQuery(`#${tag}`);
            setActiveTab("search");
          }}
        />
      );
    }

    if (activeTab === "search") {
      return (
        <GlobalSearch
          initialQuery={pendingSearchQuery}
          onOpenNote={() => setActiveTab("editor")}
        />
      );
    }

    if (activeTab === "graph") {
      return <GraphView onOpenNote={() => setActiveTab("editor")} />;
    }

    if (activeTab === "memory") {
      return (
        <div
          className="ambra-memory-tab-host"
          data-testid="default-center-paper"
        >
          <MemoryWorkbench onOpenSourceNote={() => setActiveTab("editor")} />
        </div>
      );
    }

    if (activeTab === "timeline") {
      return (
        <div
          className="ambra-timeline-tab-host"
          data-testid="default-center-paper"
        >
          <ActivityTimeline
            onOpenNote={() => setActiveTab("editor")}
            onOpenSettings={() => setActiveTab("settings")}
          />
        </div>
      );
    }

    return (
      <article className="ambra-gallery-paper" data-testid="default-center-paper">
        <div className="ambra-chip is-purple">Ambra Luminous Glass · v0.1.0</div>
        <h1 className="ambra-paper-title">{activeNav.label}</h1>
        <p className="ambra-muted-copy">
          本地优先工作区已就绪。当前主题：{theme === "light" ? "Light Nebula" : "Dark Obsidian"}。
        </p>
      </article>
    );
  };

  const customCabin = resolveSlot(RightCabinSlot, {
    cabinMode,
    setCabinMode,
    activeTab,
    theme,
  });

  const hideStageTopbar =
    activeTab === "editor" && CenterViewSlot === undefined;
  const workbenchStyle = {
    "--lg-left-width": `${leftWidth}px`,
    "--lg-right-width": `${rightWidth}px`,
  } as React.CSSProperties;

  return (
    <div
      className="ambra-workbench"
      style={workbenchStyle}
      data-theme={theme}
      data-left-collapsed={leftCollapsed ? "true" : "false"}
      data-cabin-mode={cabinMode}
      data-zen-mode={zenMode ? "true" : "false"}
      data-active-tab={activeTab}
      data-testid="ambra-workbench"
    >
      {/* Left Wing */}
      <aside
        className="ambra-left-wing"
        data-collapsed={leftCollapsed ? "true" : "false"}
        aria-label="主导航侧边栏"
      >
        <div className="ambra-left-header">
          <div className="ambra-brand">
            <span className="ambra-brand-mark" aria-hidden="true">
              <span className="ambra-brand-gem" />
            </span>
            <div className="ambra-brand-text">
              <span className="ambra-brand-name">Ambra</span>
              <span className="ambra-brand-sub">琥珀</span>
            </div>
          </div>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label={leftCollapsed ? "展开侧边栏" : "折叠侧边栏"}
            onClick={() => setLeftCollapsed((v) => !v)}
          >
            {leftCollapsed ? (
              <PanelLeftOpen size={16} />
            ) : (
              <PanelLeftClose size={16} />
            )}
          </button>
        </div>

        <nav className="ambra-nav" aria-label="工作区视图切换">
          {NAV_ITEMS.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`ambra-nav-item${activeTab === item.id ? " is-active" : ""}`}
              aria-current={activeTab === item.id ? "page" : undefined}
              onClick={() => {
                if (item.id === "settings") setSettingsSection("all");
                setActiveTab(item.id);
              }}
            >
              {item.icon}
              <span className="ambra-nav-label">{item.label}</span>
              {item.id === "memory" && pendingCandidateCount > 0 && (
                <span
                  className="ambra-nav-badge"
                  data-testid="memory-pending-badge"
                >
                  {pendingCandidateCount}
                </span>
              )}
            </button>
          ))}
        </nav>

        {!leftCollapsed && activeTab === "editor" && (
          <div className="ambra-left-tree-host">
            <FileTree onSelectNote={() => setActiveTab("editor")} />
          </div>
        )}

        <div className="ambra-left-footer">
          <div className="ambra-status-row">
            <button
              type="button"
              className="ambra-status-pill"
              title={screenLabel}
              onClick={() => setActiveTab("timeline")}
            >
              <span
                className={`ambra-status-dot is-${effectiveScreenStatus.state}`}
                aria-hidden="true"
              />
              <span className="ambra-status-text">{screenLabel}</span>
            </button>
            <button
              type="button"
              className={`ambra-icon-btn${activeTab === "settings" && settingsSection === "appearance" ? " is-active" : ""}`}
              aria-label="外观与主题"
              title="外观与主题（自定义主题 / 桌宠角色）"
              onClick={openAppearanceSettings}
            >
              <Palette size={15} />
            </button>
            <button
              type="button"
              className={`ambra-icon-btn${petVisible ? " is-active" : ""}`}
              aria-label="显示或隐藏桌宠"
              title={petVisible ? "隐藏桌宠" : "召唤桌宠"}
              onClick={() => {
                if (petVisible) {
                  setPetVisible(false);
                } else {
                  setPetVisible(true);
                  setPetMinimized(false);
                }
              }}
            >
              <Cat size={15} />
            </button>
            <button
              type="button"
              className="ambra-icon-btn"
              aria-label="切换明暗主题"
              title={theme === "light" ? "切换到暗色主题" : "切换到亮色主题"}
              onClick={toggleTheme}
            >
              {theme === "light" ? <Moon size={16} /> : <Sun size={16} />}
            </button>
          </div>
        </div>
        {!leftCollapsed && (
          <div
            className="ambra-pane-resizer is-left"
            role="separator"
            aria-orientation="vertical"
            aria-label="调整左侧导航栏宽度"
            title="拖拽调整宽度（双击复位）"
            onPointerDown={(e) => {
              e.preventDefault();
              startPaneResize("left", e.clientX);
            }}
            onDoubleClick={() => setLeftWidth(216)}
          />
        )}
      </aside>

      {/* Center Stage */}
      <main className="ambra-center-stage" aria-label="主工作舞台">
        {!hideStageTopbar && (
          <header className="ambra-topbar">
            <div className="ambra-topbar-left">
              <span className="ambra-topbar-breadcrumb">
                Ambra / {activeNav.label}
              </span>
            </div>
            <div className="ambra-topbar-right">
              <button
                type="button"
                className="ambra-topbar-shortcut"
                aria-label="快速切换笔记"
                onClick={() => setQuickSwitcherOpen(true)}
              >
                <Search size={13} />
                <span>Ctrl+O</span>
              </button>
              {cabinMode === "collapsed" && (
                <button
                  type="button"
                  className="ambra-icon-btn"
                  aria-label="展开陪伴舱"
                  onClick={() => setCabinMode("expanded")}
                >
                  <PanelRightOpen size={16} />
                </button>
              )}
            </div>
          </header>
        )}
        <div className="ambra-center-scroll">
          <div key={activeTab} className="ambra-stage-view">
            {renderCenterStage()}
          </div>
        </div>
      </main>

      {/* Right Companion Cabin */}
      <aside
        className="ambra-right-cabin"
        data-cabin-mode={cabinMode}
        aria-label="右侧陪伴舱"
      >
        {cabinMode === "expanded" && (
          <div
            className="ambra-pane-resizer is-right"
            role="separator"
            aria-orientation="vertical"
            aria-label="调整右侧陪伴舱宽度"
            title="拖拽调整宽度（双击复位）"
            onPointerDown={(e) => {
              e.preventDefault();
              startPaneResize("right", e.clientX);
            }}
            onDoubleClick={() => setRightWidth(328)}
          />
        )}
        {cabinMode === "ribbon" ? (
          <div className="ambra-cabin-ribbon">
            <span className="ambra-orb is-size-sm" aria-hidden="true">
              <span className="ambra-orb-core" />
              <span className="ambra-orb-specular" />
            </span>
            <button
              type="button"
              className="ambra-cabin-title"
              onClick={() => setCabinMode("expanded")}
            >
              陪伴舱已收起 · 点击展开
            </button>
            <button
              type="button"
              className="ambra-icon-btn"
              aria-label="关闭陪伴浮标"
              onClick={() => setCabinMode("collapsed")}
            >
              <PanelRightClose size={15} />
            </button>
          </div>
        ) : (
          <>
            <div className="ambra-cabin-header">
              <div className="ambra-cabin-header-actions">
                <div className="ambra-cabin-identity">
                  <div className="ambra-orb is-size-md" aria-hidden="true">
                    <span className="ambra-orb-core" />
                    <span className="ambra-orb-specular" />
                  </div>
                  <div className="ambra-cabin-identity-copy">
                    <span className="ambra-cabin-identity-title">数字分身舱</span>
                    <span className="ambra-cabin-identity-sub">本地记忆共生体</span>
                  </div>
                </div>
                <div className="ambra-cabin-controls">
                  <button
                    type="button"
                    className="ambra-icon-btn"
                    aria-label="收起为呼吸球"
                    title="收起为呼吸球"
                    onClick={() => setCabinMode("ribbon")}
                  >
                    <Sparkles size={15} />
                  </button>
                  <button
                    type="button"
                    className="ambra-icon-btn"
                    aria-label="折叠陪伴舱"
                    title="折叠陪伴舱"
                    onClick={() => setCabinMode("collapsed")}
                  >
                    <PanelRightClose size={15} />
                  </button>
                </div>
              </div>
            </div>
            <div
              className="ambra-cabin-body"
              data-testid={customCabin === null ? "default-right-cabin" : undefined}
            >
              {customCabin ?? (
                <ChatCabin
                  autoInit={autoBootstrap}
                  onNavigateToEditor={() => setActiveTab("editor")}
                />
              )}
            </div>
          </>
        )}
      </aside>

      <DesktopPetWidget
        theme={theme}
        autoSubscribe={autoBootstrap}
        onNavigateTab={(tab) => setActiveTab(tab)}
        onExpandCompanionCabin={() => setCabinMode("expanded")}
      />

      <QuickSwitcher
        open={quickSwitcherOpen}
        onClose={() => setQuickSwitcherOpen(false)}
        onOpenNote={() => setActiveTab("editor")}
      />
      <ToastContainer />
    </div>
  );
}

export default App;
