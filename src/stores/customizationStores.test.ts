import { act } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { PetPackDto, ThemePackDto } from "../lib/types";

const mockInvoke = vi.fn();
let convertImpl: (p: string) => string = (p) => `asset://${p}`;

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
  convertFileSrc: (p: string) => convertImpl(p),
}));

import { joinPackPath, resolveThemeCssUrls, toAssetUrl } from "../lib/assets";
import { findActiveCharacter, BUILTIN_GREETING, usePetStore } from "./petStore";
import {
  buildThemeStyleText,
  computeResolvedTheme,
  CUSTOM_THEME_STYLE_ID,
  renderThemeToDocument,
  useThemeStore,
} from "./themeStore";

export const THEME: ThemePackDto = {
  manifest: {
    schema: 1,
    id: "ocean",
    name: "Ocean",
    author: "me",
    version: "1.0.0",
    base: "dark",
    tokens: { "--lg-accent": "#3366ff", "--lg-canvas": "#001122", "--evil": "red", "--lg-x": "a;b" },
    background: { image: "bg.png", opacity: 0.5, blur: 4, fit: "cover" },
    css: "theme.css",
  },
  dir: "C:/packs/themes/ocean",
  backgroundPath: "C:/packs/themes/ocean/bg.png",
};

export const PET: PetPackDto = {
  manifest: {
    schema: 1,
    id: "buddy",
    name: "Buddy",
    author: "",
    version: "1.0.0",
    renderer: "sprite",
    sprite: { states: { idle: "idle.png", happy: "happy.gif" }, width: 180, height: 180 },
    effects: { hologram: true, float: true },
    lines: { greeting: ["Hi from Buddy"], pat: ["pat line"], poke: ["poke line"], idle: ["idle line"] },
  },
  dir: "C:/packs/pets/buddy",
  statePaths: { idle: "C:/packs/pets/buddy/idle.png", happy: "C:/packs/pets/buddy/happy.gif" },
  modelPath: null,
};

function route(overrides: Record<string, unknown> = {}) {
  mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
    if (cmd in overrides) {
      const v = overrides[cmd];
      if (v instanceof Error) throw v;
      return typeof v === "function" ? (v as (a?: unknown) => unknown)(args) : v;
    }
    switch (cmd) {
      case "theme_list":
        return [THEME];
      case "theme_read_css":
        return '.x { background: url("img/a.png"); }';
      case "pet_list":
        return [PET];
      default:
        return null;
    }
  });
}

describe("asset helpers", () => {
  beforeEach(() => {
    convertImpl = (p) => `asset://${p}`;
  });

  it("converts, joins and rewrites pack urls", () => {
    expect(toAssetUrl(null)).toBe("");
    expect(toAssetUrl("C:/a.png")).toBe("asset://C:/a.png");
    convertImpl = () => {
      throw new Error("no tauri");
    };
    expect(toAssetUrl("C:/a.png")).toBe("C:/a.png");
    convertImpl = (p) => `asset://${p}`;
    expect(joinPackPath("C:\\packs\\x\\", "img/a.png")).toBe("C:\\packs\\x\\img\\a.png");
    expect(joinPackPath("/home/u/x", "a.png")).toBe("/home/u/x/a.png");
    const css = resolveThemeCssUrls('a{b:url("img/a.png")} c{d:url("data:image/png;base64,AA")} e{f:url("")}', "/p");
    expect(css).toContain('url("asset:///p/img/a.png")');
    expect(css).toContain("data:image/png;base64,AA");
    expect(css).toContain('url("")');
  });
});

describe("themeStore", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    route();
    useThemeStore.getState().reset();
  });

  it("builds safe style text and renders/removes it", () => {
    const text = buildThemeStyleText({
      id: "t",
      tokens: THEME.manifest.tokens,
      css: ".y{}",
      backgroundUrl: 'asset://bg".png',
      opacity: 2,
      blur: 99,
      fit: "contain",
    });
    expect(text).toContain("--lg-accent: #3366ff;");
    expect(text).not.toContain("--evil");
    expect(text).not.toContain("a;b");
    expect(text).toContain("opacity: 1;");
    expect(text).toContain("blur(40px)");
    expect(text).toContain("background-size: contain");
    expect(text).toContain(".y{}");

    renderThemeToDocument({ id: "t", tokens: {}, css: "", backgroundUrl: null, opacity: 1, blur: 0, fit: "cover" });
    expect(document.getElementById(CUSTOM_THEME_STYLE_ID)).not.toBeNull();
    expect(document.documentElement.dataset.ambraCustomTheme).toBe("t");
    renderThemeToDocument(null);
    expect(document.getElementById(CUSTOM_THEME_STYLE_ID)).toBeNull();
  });

  it("resolves light/dark/system/custom/preview modes", () => {
    expect(computeResolvedTheme("light", null, null)).toBe("light");
    expect(computeResolvedTheme("dark", null, null)).toBe("dark");
    expect(computeResolvedTheme("custom", THEME, null)).toBe("dark");
    expect(computeResolvedTheme("custom", null, null)).toBe("light");
    const original = window.matchMedia;
    window.matchMedia = vi.fn().mockReturnValue({ matches: true }) as unknown as typeof window.matchMedia;
    expect(computeResolvedTheme("system", null, null)).toBe("dark");
    window.matchMedia = (() => {
      throw new Error("x");
    }) as unknown as typeof window.matchMedia;
    expect(computeResolvedTheme("system", null, null)).toBe("light");
    window.matchMedia = original;
    expect(
      computeResolvedTheme("light", null, { manifest: { ...THEME.manifest, base: "dark" }, css: "", backgroundUrl: null }),
    ).toBe("dark");
  });

  it("syncs a custom theme from config and injects tokens + css", async () => {
    await act(async () => {
      await useThemeStore.getState().syncFromConfig({ theme: "custom", customThemeId: "ocean" });
    });
    const s = useThemeStore.getState();
    expect(s.mode).toBe("custom");
    expect(s.resolved).toBe("dark");
    const style = document.getElementById(CUSTOM_THEME_STYLE_ID)!;
    expect(style.textContent).toContain("--lg-accent: #3366ff");
    expect(style.textContent).toContain("asset://C:/packs/themes/ocean/img/a.png");
    expect(style.textContent).toContain("asset://C:/packs/themes/ocean/bg.png");

    await act(async () => {
      await useThemeStore.getState().syncFromConfig({ theme: "custom", customThemeId: "missing" });
    });
    expect(useThemeStore.getState().mode).toBe("light");
    expect(document.getElementById(CUSTOM_THEME_STYLE_ID)).toBeNull();

    route({ theme_read_css: new Error("css broken") });
    await act(async () => {
      await useThemeStore.getState().syncFromConfig({ theme: "custom", customThemeId: "ocean" });
    });
    expect(useThemeStore.getState().error).toContain("css broken");
    await useThemeStore.getState().syncFromConfig({ theme: "anime" as never });
    expect(useThemeStore.getState().mode).toBe("light");
  });

  it("applies modes, previews and manages packs", async () => {
    expect(await useThemeStore.getState().applyMode("dark")).toBe(true);
    expect(mockInvoke).toHaveBeenCalledWith("theme_apply", { theme: "dark", customThemeId: null });
    expect(useThemeStore.getState().resolved).toBe("dark");

    route({ theme_apply: new Error("not installed") });
    expect(await useThemeStore.getState().applyMode("custom", "ghost")).toBe(false);
    expect(useThemeStore.getState().error).toContain("not installed");
    expect(await useThemeStore.getState().applyMode("light")).toBe(true);
    useThemeStore.getState().clearError();

    route({ theme_install_from_dir: THEME, theme_save: THEME, theme_write_template: "C:/tpl" });
    expect(await useThemeStore.getState().installFromDir("C:/src")).toEqual(THEME);
    expect(await useThemeStore.getState().saveTheme(THEME.manifest, "", undefined)).toEqual(THEME);
    expect(await useThemeStore.getState().writeTemplate()).toBe("C:/tpl");
    expect(mockInvoke).toHaveBeenCalledWith("customization_open_dir", { kind: "templates" });
    await useThemeStore.getState().openDir();
    expect(mockInvoke).toHaveBeenCalledWith("customization_open_dir", { kind: "themes" });

    await useThemeStore.getState().syncFromConfig({ theme: "custom", customThemeId: "ocean" });
    expect(await useThemeStore.getState().deleteTheme("ocean")).toBe(true);
    expect(useThemeStore.getState().mode).toBe("light");

    route({
      theme_install_from_dir: new Error("bad pack"),
      theme_save: new Error("bad save"),
      theme_delete: new Error("bad delete"),
      theme_write_template: new Error("bad tpl"),
      customization_open_dir: new Error("bad dir"),
      theme_list: new Error("list failed"),
    });
    expect(await useThemeStore.getState().installFromDir("x")).toBeNull();
    expect(await useThemeStore.getState().saveTheme(THEME.manifest, "")).toBeNull();
    expect(await useThemeStore.getState().deleteTheme("ocean")).toBe(false);
    expect(await useThemeStore.getState().writeTemplate()).toBeNull();
    await useThemeStore.getState().openDir("pets");
    expect(useThemeStore.getState().error).toBe("bad dir");
    await useThemeStore.getState().loadThemes();
    expect(useThemeStore.getState().error).toBe("list failed");

    useThemeStore.getState().setPreview({
      manifest: { ...THEME.manifest, base: "dark" },
      css: '@import "x.css"; .a{background:url(https://evil/x.png)}',
      backgroundUrl: "blob:bg",
    });
    const style = document.getElementById(CUSTOM_THEME_STYLE_ID)!;
    expect(style.textContent).not.toContain("@import");
    expect(style.textContent).not.toContain("evil");
    expect(useThemeStore.getState().resolved).toBe("dark");
    useThemeStore.getState().setPreview(null);
    expect(document.getElementById(CUSTOM_THEME_STYLE_ID)).toBeNull();
  });
});

describe("petStore custom characters", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    route();
    usePetStore.getState().reset();
  });

  it("loads, applies and speaks with custom character lines", async () => {
    expect(findActiveCharacter(usePetStore.getState())).toBeNull();
    expect(await usePetStore.getState().applyCharacter("buddy")).toBe(true);
    expect(mockInvoke).toHaveBeenCalledWith("pet_apply", { characterId: "buddy" });
    const s = usePetStore.getState();
    expect(s.characterId).toBe("buddy");
    expect(s.bubbleText).toBe("Hi from Buddy");
    expect(findActiveCharacter(s)?.manifest.name).toBe("Buddy");

    usePetStore.getState().patHead();
    expect(usePetStore.getState().bubbleText).toBe("pat line");
    usePetStore.getState().pokeCheek();
    expect(usePetStore.getState().bubbleText).toBe("poke line");
    usePetStore.getState().passBall();
    expect(usePetStore.getState().bubbleText).toBe("idle line");
    expect(usePetStore.getState().emotion).toBe("happy");

    expect(await usePetStore.getState().applyCharacter(null)).toBe(true);
    expect(usePetStore.getState().characterId).toBeNull();
    expect(usePetStore.getState().bubbleText).toBe(BUILTIN_GREETING);
    usePetStore.getState().passBall();
    expect(usePetStore.getState().bubbleText).not.toBe(BUILTIN_GREETING);

    await usePetStore.getState().syncCharacterFromConfig({ petCharacterId: "ghost" });
    expect(usePetStore.getState().characterId).toBeNull();
    await usePetStore.getState().syncCharacterFromConfig({});
    expect(usePetStore.getState().characterId).toBeNull();
  });

  it("manages character packs and surfaces errors", async () => {
    route({ pet_install_from_dir: PET, pet_create_from_images: PET, pet_write_template: "C:/tpl" });
    expect(await usePetStore.getState().installCharacterFromDir("C:/src")).toEqual(PET);
    expect(
      await usePetStore.getState().createCharacter({ name: "Buddy", states: { idle: "a.png" }, effects: { hologram: false, float: true } }),
    ).toEqual(PET);
    expect(await usePetStore.getState().writeCharacterTemplate()).toBe("C:/tpl");
    await usePetStore.getState().openCharacterDir();
    expect(mockInvoke).toHaveBeenCalledWith("customization_open_dir", { kind: "pets" });
    await usePetStore.getState().applyCharacter("buddy");
    expect(await usePetStore.getState().deleteCharacter("buddy")).toBe(true);
    expect(usePetStore.getState().characterId).toBeNull();

    route({
      pet_apply: new Error("apply failed"),
      pet_install_from_dir: new Error("install failed"),
      pet_create_from_images: new Error("create failed"),
      pet_delete: new Error("delete failed"),
      pet_write_template: new Error("tpl failed"),
      customization_open_dir: new Error("dir failed"),
      pet_list: new Error("list failed"),
    });
    expect(await usePetStore.getState().applyCharacter("buddy")).toBe(false);
    expect(await usePetStore.getState().installCharacterFromDir("x")).toBeNull();
    expect(
      await usePetStore.getState().createCharacter({ name: "x", states: {}, effects: { hologram: false, float: false } }),
    ).toBeNull();
    expect(await usePetStore.getState().deleteCharacter("buddy")).toBe(false);
    expect(await usePetStore.getState().writeCharacterTemplate()).toBeNull();
    await usePetStore.getState().openCharacterDir();
    expect(usePetStore.getState().characterError).toBe("dir failed");
    await usePetStore.getState().loadCharacters();
    expect(usePetStore.getState().characterError).toBe("list failed");
  });

  it("installs from zip/url and loads/installs community catalog items with error handling", async () => {
    const sampleCatalog = [
      {
        slug: "firefly--lingxiaotian",
        name: "Firefly",
        zhName: "流萤",
        author: "legeling",
        category: "Game Characters",
        license: "CC BY-NC 4.0",
        description: "Firefly pet",
        previewUrl: "https://cdn.jsdelivr.net/gh/legeling/awesome-codex-pet@main/pets/firefly--lingxiaotian/spritesheet.webp",
        fallbackPreviewUrl: "https://raw.githubusercontent.com/legeling/awesome-codex-pet/main/pets/firefly--lingxiaotian/spritesheet.webp",
      },
    ];
    route({
      pet_install_from_zip: PET,
      pet_fetch_community_catalog: sampleCatalog,
      pet_install_community_pet: PET,
      pet_install_from_url: PET,
    });
    expect(await usePetStore.getState().installCharacterFromZip("C:/pet.zip")).toEqual(PET);
    expect(await usePetStore.getState().loadCommunityCatalog()).toEqual(sampleCatalog);
    expect(
      await usePetStore
        .getState()
        .installCommunityCharacter({ slug: "firefly--lingxiaotian", name: "流萤", author: "legeling" }),
    ).toEqual(PET);
    expect(await usePetStore.getState().installCharacterFromUrl("owner/repo")).toEqual(PET);

    route({
      pet_install_from_zip: new Error("bad zip"),
      pet_fetch_community_catalog: new Error("offline"),
      pet_install_community_pet: new Error("download failed"),
      pet_install_from_url: new Error("invalid url"),
    });
    expect(await usePetStore.getState().installCharacterFromZip("C:/bad.zip")).toBeNull();
    expect(usePetStore.getState().characterError).toBe("bad zip");
    await usePetStore.getState().loadCommunityCatalog();
    expect(usePetStore.getState().communityError).toBe("offline");
    expect(
      await usePetStore.getState().installCommunityCharacter({ slug: "bad", name: "Bad" }),
    ).toBeNull();
    expect(usePetStore.getState().communityError).toBe("download failed");
    expect(await usePetStore.getState().installCharacterFromUrl("http://evil")).toBeNull();
    expect(usePetStore.getState().communityError).toBe("invalid url");
  });
});
