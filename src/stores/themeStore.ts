import { create } from "zustand";
import {
  customizationOpenDir,
  formatAmbraError,
  themeApply,
  themeDelete,
  themeInstallFromDir,
  themeList,
  themeReadCss,
  themeSave,
  themeWriteTemplate,
} from "../lib/ipc";
import { resolveThemeCssUrls, toAssetUrl } from "../lib/assets";
import type {
  AppConfig,
  CustomizationDirKind,
  ThemeBase,
  ThemeManifest,
  ThemeMode,
  ThemePackDto,
} from "../lib/types";

export type ResolvedTheme = ThemeBase;

/** Key design tokens exposed in the in-app theme designer (real names from luminous-glass.css). */
export const THEME_DESIGNER_TOKENS: {
  key: string;
  label: string;
  light: string;
  dark: string;
}[] = [
  { key: "--lg-canvas", label: "画布底色", light: "#F3EFE7", dark: "#0E0D0C" },
  { key: "--lg-paper", label: "纸面", light: "#FCFBF8", dark: "#161412" },
  { key: "--lg-paper-elevated", label: "浮起纸面", light: "#FFFFFF", dark: "#1D1A17" },
  { key: "--lg-wing-bg", label: "侧栏背景", light: "#F8F5EF", dark: "#12100E" },
  { key: "--lg-ink", label: "正文墨色", light: "#181614", dark: "#F2EDE4" },
  { key: "--lg-muted", label: "次要文字", light: "#6E675F", dark: "#9E958B" },
  { key: "--lg-accent", label: "强调色", light: "#B86A1E", dark: "#DF9642" },
  { key: "--lg-accent-bright", label: "高亮强调", light: "#C87728", dark: "#EAA657" },
  { key: "--lg-accent-ink", label: "强调文字", light: "#78400C", dark: "#F7CFA0" },
  { key: "--lg-user-bubble-bg", label: "用户气泡", light: "#231F1B", dark: "#2C231A" },
  { key: "--lg-user-bubble-ink", label: "用户气泡文字", light: "#FAF7F2", dark: "#FAF3E8" },
];

/** Selectors whose design tokens a custom theme overrides (all app windows). */
const THEMED_ROOTS = [
  ":root .ambra-workbench[data-theme]",
  ":root .ambra-quick-capture-shell[data-theme]",
  ":root .ambra-pet-dock[data-theme]",
  ":root .ambra-pet-mini-pill[data-theme]",
];

export const CUSTOM_THEME_STYLE_ID = "ambra-custom-theme";

export interface ThemeDraft {
  manifest: ThemeManifest;
  css: string;
  /** Preview URL of the (not yet saved) background image. */
  backgroundUrl: string | null;
}

interface RenderableTheme {
  id: string;
  tokens: Record<string, string>;
  css: string;
  backgroundUrl: string | null;
  opacity: number;
  blur: number;
  fit: "cover" | "contain";
}

const SAFE_TOKEN_KEY = /^--(lg|ambra)-[a-z0-9-]+$/;
const UNSAFE_TOKEN_VALUE = /[;{}<>\\]|url\(|@/i;

export function buildThemeStyleText(theme: RenderableTheme): string {
  const decls = Object.entries(theme.tokens)
    .filter(([k, v]) => SAFE_TOKEN_KEY.test(k) && v.trim() && !UNSAFE_TOKEN_VALUE.test(v))
    .map(([k, v]) => `  ${k}: ${v.trim()};`)
    .join("\n");
  const parts = [`${THEMED_ROOTS.join(",\n")} {\n${decls}\n}`];
  if (theme.backgroundUrl) {
    const safeUrl = theme.backgroundUrl.replace(/["\\\n]/g, "");
    parts.push(
      `:root .ambra-workbench[data-theme]::before {\n  content: "";\n  position: fixed;\n  inset: 0;\n  z-index: 0;\n  pointer-events: none;\n  background-image: url("${safeUrl}");\n  background-size: ${theme.fit};\n  background-position: center;\n  background-repeat: no-repeat;\n  opacity: ${Math.min(1, Math.max(0, theme.opacity))};\n  filter: blur(${Math.min(40, Math.max(0, theme.blur))}px);\n}`,
    );
  }
  if (theme.css.trim()) {
    parts.push(theme.css);
  }
  return parts.join("\n\n");
}

/** Injects (or removes when `null`) the active custom theme into the current document. */
export function renderThemeToDocument(theme: RenderableTheme | null): void {
  if (typeof document === "undefined") return;
  const existing = document.getElementById(CUSTOM_THEME_STYLE_ID);
  if (!theme) {
    existing?.remove();
    delete document.documentElement.dataset.ambraCustomTheme;
    return;
  }
  const el = existing ?? document.createElement("style");
  el.id = CUSTOM_THEME_STYLE_ID;
  el.textContent = buildThemeStyleText(theme);
  if (!existing) document.head.appendChild(el);
  document.documentElement.dataset.ambraCustomTheme = theme.id;
}

function packToRenderable(pack: ThemePackDto, css: string): RenderableTheme {
  const bg = pack.manifest.background;
  return {
    id: pack.manifest.id,
    tokens: pack.manifest.tokens ?? {},
    css: resolveThemeCssUrls(css, pack.dir),
    backgroundUrl: pack.backgroundPath ? toAssetUrl(pack.backgroundPath) : null,
    opacity: bg?.opacity ?? 1,
    blur: bg?.blur ?? 0,
    fit: bg?.fit ?? "cover",
  };
}

function draftToRenderable(draft: ThemeDraft): RenderableTheme {
  const bg = draft.manifest.background;
  return {
    id: draft.manifest.id || "preview",
    tokens: draft.manifest.tokens,
    // Designer CSS is previewed as plain text; the backend sanitizes it again on save/load.
    css: draft.css.replace(/@import[^;]*;?/gi, "").replace(/url\(\s*['"]?\s*(https?:|\/\/|javascript:)[^)]*\)/gi, "none"),
    backgroundUrl: draft.backgroundUrl,
    opacity: bg?.opacity ?? 1,
    blur: bg?.blur ?? 0,
    fit: bg?.fit ?? "cover",
  };
}

export function systemPrefersDark(): boolean {
  try {
    return window.matchMedia?.("(prefers-color-scheme: dark)")?.matches ?? false;
  } catch {
    return false;
  }
}

export function computeResolvedTheme(
  mode: ThemeMode,
  activeTheme: ThemePackDto | null,
  preview: ThemeDraft | null,
): ResolvedTheme {
  if (preview) return preview.manifest.base;
  if (mode === "custom" && activeTheme) return activeTheme.manifest.base;
  if (mode === "dark") return "dark";
  if (mode === "system") return systemPrefersDark() ? "dark" : "light";
  return "light";
}

export interface ThemeStoreState {
  mode: ThemeMode;
  customThemeId: string | null;
  themes: ThemePackDto[];
  activeTheme: ThemePackDto | null;
  activeCss: string;
  preview: ThemeDraft | null;
  resolved: ResolvedTheme;
  /** Bumped whenever the applied appearance changes so views can re-sync. */
  revision: number;
  loading: boolean;
  error: string | null;

  loadThemes: () => Promise<ThemePackDto[]>;
  syncFromConfig: (cfg: Pick<AppConfig, "theme"> & Partial<Pick<AppConfig, "customThemeId">>) => Promise<void>;
  applyMode: (mode: ThemeMode, customThemeId?: string | null) => Promise<boolean>;
  installFromDir: (path: string) => Promise<ThemePackDto | null>;
  saveTheme: (manifest: ThemeManifest, css: string, backgroundSrcPath?: string) => Promise<ThemePackDto | null>;
  deleteTheme: (id: string) => Promise<boolean>;
  writeTemplate: () => Promise<string | null>;
  openDir: (kind?: CustomizationDirKind) => Promise<void>;
  setPreview: (draft: ThemeDraft | null) => void;
  clearError: () => void;
  reset: () => void;
}

const INITIAL = {
  mode: "light" as ThemeMode,
  customThemeId: null as string | null,
  themes: [] as ThemePackDto[],
  activeTheme: null as ThemePackDto | null,
  activeCss: "",
  preview: null as ThemeDraft | null,
  resolved: "light" as ResolvedTheme,
  revision: 0,
  loading: false,
  error: null as string | null,
};

export const useThemeStore = create<ThemeStoreState>((set, get) => {
  const commit = (patch: Partial<ThemeStoreState>) => {
    const next = { ...get(), ...patch };
    const resolved = computeResolvedTheme(next.mode, next.activeTheme, next.preview);
    if (next.preview) {
      renderThemeToDocument(draftToRenderable(next.preview));
    } else if (next.mode === "custom" && next.activeTheme) {
      renderThemeToDocument(packToRenderable(next.activeTheme, next.activeCss));
    } else {
      renderThemeToDocument(null);
    }
    set({ ...patch, resolved, revision: get().revision + 1 });
  };

  const fail = (err: unknown) => {
    set({ error: formatAmbraError(err).message, loading: false });
  };

  return {
    ...INITIAL,

    loadThemes: async () => {
      set({ loading: true, error: null });
      try {
        const themes = (await themeList()) ?? [];
        set({ themes, loading: false });
        return themes;
      } catch (err) {
        fail(err);
        return get().themes;
      }
    },

    syncFromConfig: async (cfg) => {
      const mode: ThemeMode =
        cfg.theme === "dark" || cfg.theme === "system" || cfg.theme === "custom"
          ? cfg.theme
          : "light";
      const customThemeId = cfg.customThemeId ?? null;
      if (mode !== "custom" || !customThemeId) {
        commit({
          mode: mode === "custom" ? "light" : mode,
          customThemeId: null,
          activeTheme: null,
          activeCss: "",
        });
        return;
      }
      const themes = await get().loadThemes();
      const activeTheme = themes.find((t) => t.manifest.id === customThemeId) ?? null;
      let activeCss = "";
      if (activeTheme?.manifest.css) {
        try {
          activeCss = (await themeReadCss(customThemeId)) ?? "";
        } catch (err) {
          fail(err);
        }
      }
      commit({
        mode: activeTheme ? "custom" : "light",
        customThemeId: activeTheme ? customThemeId : null,
        activeTheme,
        activeCss,
      });
    },

    applyMode: async (mode, customThemeId = null) => {
      set({ error: null });
      try {
        await themeApply(mode, mode === "custom" ? customThemeId : null);
      } catch (err) {
        fail(err);
        if (mode === "custom") return false;
      }
      await get().syncFromConfig({ theme: mode, customThemeId });
      return true;
    },

    installFromDir: async (path) => {
      set({ loading: true, error: null });
      try {
        const pack = await themeInstallFromDir(path);
        await get().loadThemes();
        return pack;
      } catch (err) {
        fail(err);
        return null;
      }
    },

    saveTheme: async (manifest, css, backgroundSrcPath) => {
      set({ loading: true, error: null });
      try {
        const pack = await themeSave(manifest, css, backgroundSrcPath);
        await get().loadThemes();
        return pack;
      } catch (err) {
        fail(err);
        return null;
      }
    },

    deleteTheme: async (id) => {
      set({ error: null });
      try {
        const cfg = await themeDelete(id);
        await get().loadThemes();
        if (get().customThemeId === id) {
          await get().syncFromConfig(cfg ?? { theme: "light", customThemeId: null });
        }
        return true;
      } catch (err) {
        fail(err);
        return false;
      }
    },

    writeTemplate: async () => {
      try {
        const dir = await themeWriteTemplate();
        if (dir) await customizationOpenDir("templates").catch(() => undefined);
        return dir;
      } catch (err) {
        fail(err);
        return null;
      }
    },

    openDir: async (kind = "themes") => {
      try {
        await customizationOpenDir(kind);
      } catch (err) {
        fail(err);
      }
    },

    setPreview: (preview) => commit({ preview }),

    clearError: () => set({ error: null }),

    reset: () => {
      renderThemeToDocument(null);
      set({ ...INITIAL });
    },
  };
});
