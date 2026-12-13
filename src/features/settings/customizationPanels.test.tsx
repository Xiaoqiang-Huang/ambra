import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockInvoke = vi.fn();
const mockOpenDialog = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
  convertFileSrc: (path: string) => `asset://localhost/${encodeURIComponent(path)}`,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => mockOpenDialog(...args),
}));

import type { PetPackDto, ThemePackDto } from "../../lib/types";
import { usePetStore } from "../../stores/petStore";
import { useThemeStore } from "../../stores/themeStore";
import { SpritePet } from "../pet/SpritePet";
import { SpriteSheetPet } from "../pet/SpriteSheetPet";
import { AppearanceThemePanel } from "./AppearanceThemePanel";
import { PetCharacterPanel } from "./PetCharacterPanel";

const SAMPLE_THEME: ThemePackDto = {
  manifest: {
    schema: 1,
    id: "aurora-night",
    name: "极光暗夜",
    author: "Ambra User",
    version: "1.0.0",
    base: "dark",
    tokens: {
      "--lg-canvas": "#0B1020",
      "--lg-paper": "#121A2E",
      "--lg-accent": "#38BDF8",
      "--lg-ink": "#F8FAFC",
    },
    background: { image: "bg.png", opacity: 0.4, blur: 6, fit: "cover" },
    css: "theme.css",
  },
  dir: "D:/AppData/Ambra/themes/aurora-night",
  backgroundPath: "D:/AppData/Ambra/themes/aurora-night/bg.png",
};

const SAMPLE_PET: PetPackDto = {
  manifest: {
    schema: 1,
    id: "my-mascot",
    name: "小恐龙",
    author: "Tester",
    version: "1.0.0",
    renderer: "sprite",
    sprite: { states: { idle: "idle.gif", happy: "happy.gif" }, width: 180, height: 180 },
    effects: { hologram: true, float: true },
    lines: { greeting: ["你好呀！"] },
  },
  dir: "D:/AppData/Ambra/pets/my-mascot",
  statePaths: {
    idle: "D:/AppData/Ambra/pets/my-mascot/idle.gif",
    happy: "D:/AppData/Ambra/pets/my-mascot/happy.gif",
  },
  modelPath: null,
};

const SAMPLE_SHEET_PET: PetPackDto = {
  manifest: {
    schema: 1,
    id: "tieshan-kun",
    name: "TieShan Kun",
    author: "Codex Community",
    version: "1.0.0",
    renderer: "spritesheet",
    spritesheet: {
      image: "spritesheet.webp",
      cols: 8,
      rows: 9,
      frameWidth: 192,
      frameHeight: 208,
      fps: 10,
      states: {
        idle: { row: 0, frames: 6 },
        happy: { row: 4, frames: 5 },
        working: { row: 7, frames: 6 },
      },
      sound: "sound.mp3",
      pixelated: true,
    },
    effects: { hologram: false, float: true },
  },
  dir: "D:/AppData/Ambra/pets/tieshan-kun",
  statePaths: {},
  spritesheetPath: "D:/AppData/Ambra/pets/tieshan-kun/spritesheet.webp",
  soundPath: "D:/AppData/Ambra/pets/tieshan-kun/sound.mp3",
  modelPath: null,
};

describe("AppearanceThemePanel, PetCharacterPanel & SpritePet", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockOpenDialog.mockReset();
    useThemeStore.getState().reset();
    usePetStore.getState().reset();
  });

  it("manages themes, edits, deletes, imports, templates, and runs theme designer with live preview", async () => {
    let themes: ThemePackDto[] = [SAMPLE_THEME];
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "theme_list") return themes;
      if (cmd === "theme_read_css") return ".ambra-workbench { letter-spacing: 0.01em; }";
      if (cmd === "settings_update") return { theme: "custom", customThemeId: "my-theme" };
      if (cmd === "theme_install_from_dir") {
        const installed: ThemePackDto = {
          ...SAMPLE_THEME,
          manifest: { ...SAMPLE_THEME.manifest, id: "imported-pack", name: "导入主题" },
        };
        themes = [...themes, installed];
        return installed;
      }
      if (cmd === "theme_write_template") return "D:/AppData/Ambra/themes/sample-amber-dusk";
      if (cmd === "theme_save") {
        const saved: ThemePackDto = {
          ...SAMPLE_THEME,
          manifest: {
            ...(args?.manifest as ThemePackDto["manifest"]),
            id: "my-theme",
          },
        };
        themes = [...themes.filter((t) => t.manifest.id !== "my-theme"), saved];
        return saved;
      }
      if (cmd === "theme_delete") {
        themes = themes.filter((t) => t.manifest.id !== args?.id);
        return true;
      }
      if (cmd === "customization_open_dir") return true;
      return null;
    });

    render(<AppearanceThemePanel />);
    await waitFor(() =>
      expect(screen.getByTestId("theme-card-aurora-night")).toBeInTheDocument(),
    );

    // Apply builtin dark and custom theme
    fireEvent.click(screen.getByTestId("theme-card-dark").querySelector("button")!);
    await waitFor(() => expect(useThemeStore.getState().mode).toBe("dark"));

    fireEvent.click(screen.getByTestId("theme-card-aurora-night").querySelector("button")!);
    await waitFor(() => expect(useThemeStore.getState().customThemeId).toBe("aurora-night"));

    // Edit existing custom theme, then reset to new design
    fireEvent.click(screen.getByLabelText("编辑主题 极光暗夜"));
    expect(screen.getByLabelText("主题名称")).toHaveValue("极光暗夜");
    expect(screen.getByTestId("theme-bg-name")).toHaveTextContent("bg.png");
    fireEvent.click(screen.getByText("新建主题"));
    expect(screen.getByLabelText("主题名称")).toHaveValue("我的主题");

    // Import theme directory, open dir, generate template
    mockOpenDialog.mockResolvedValueOnce("D:/External/imported-pack");
    fireEvent.click(screen.getByText("导入主题文件夹"));
    await waitFor(() =>
      expect(screen.getByTestId("theme-card-imported-pack")).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByText("打开主题目录"));
    fireEvent.click(screen.getByText("生成示例模板"));
    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith("theme_write_template"),
    );

    // Two-step delete
    fireEvent.click(screen.getByLabelText("删除主题 导入主题"));
    expect(screen.getByText("确认删除")).toBeInTheDocument();
    fireEvent.click(screen.getByText("确认删除"));
    await waitFor(() =>
      expect(screen.queryByTestId("theme-card-imported-pack")).toBeNull(),
    );

    // Designer: base change, color change, background image + sliders + remove, CSS, live preview, save
    fireEvent.change(screen.getByLabelText("主题名称"), { target: { value: "深蓝夜航" } });
    fireEvent.change(screen.getByLabelText("明暗基底"), { target: { value: "dark" } });
    fireEvent.change(screen.getByLabelText("颜色 强调色"), { target: { value: "#38bdf8" } });

    mockOpenDialog.mockResolvedValueOnce("D:/Pictures/space.png");
    fireEvent.click(screen.getByText("选择背景图"));
    await waitFor(() => expect(screen.getByTestId("theme-bg-name")).toHaveTextContent("space.png"));
    fireEvent.change(screen.getByLabelText("背景不透明度"), { target: { value: "0.5" } });
    fireEvent.change(screen.getByLabelText("背景模糊"), { target: { value: "8" } });
    fireEvent.change(screen.getByLabelText("背景填充方式"), { target: { value: "contain" } });

    fireEvent.change(screen.getByLabelText("额外 CSS"), {
      target: { value: ".ambra-brand-mark { border-radius: 50%; }" },
    });
    fireEvent.click(screen.getByLabelText("实时预览到整个界面"));
    expect(useThemeStore.getState().preview).not.toBeNull();
    fireEvent.click(screen.getByLabelText("实时预览到整个界面"));
    expect(useThemeStore.getState().preview).toBeNull();

    fireEvent.click(screen.getByText("移除"));
    expect(screen.queryByTestId("theme-bg-name")).toBeNull();

    // Validation when name is empty
    fireEvent.change(screen.getByLabelText("主题名称"), { target: { value: "   " } });
    fireEvent.click(screen.getByText("保存并应用"));
    expect(mockInvoke).not.toHaveBeenCalledWith("theme_save", expect.anything());

    // Valid save
    fireEvent.change(screen.getByLabelText("主题名称"), { target: { value: "深蓝夜航" } });
    fireEvent.click(screen.getByText("保存并应用"));
    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith(
        "theme_save",
        expect.objectContaining({
          css: ".ambra-brand-mark { border-radius: 50%; }",
        }),
      ),
    );
  });

  it("manages custom pet characters, validates/creates sprite packs, and renders SpritePet interactions", async () => {
    let characters: PetPackDto[] = [SAMPLE_PET];
    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "pet_list") return characters;
      if (cmd === "pet_apply") return { petCharacterId: args?.id ?? null };
      if (cmd === "pet_install_from_dir") {
        const added: PetPackDto = {
          ...SAMPLE_PET,
          manifest: { ...SAMPLE_PET.manifest, id: "live2d-pack", name: "Live2D 角色", renderer: "live2d" },
          statePaths: {},
          modelPath: "D:/AppData/Ambra/pets/live2d-pack/model.model3.json",
        };
        characters = [...characters, added];
        return added;
      }
      if (cmd === "pet_create_from_images") {
        const created: PetPackDto = {
          ...SAMPLE_PET,
          manifest: { ...SAMPLE_PET.manifest, id: "maker-pet", name: "自定义精灵" },
        };
        characters = [...characters, created];
        return created;
      }
      if (cmd === "pet_delete") {
        characters = characters.filter((c) => c.manifest.id !== args?.id);
        return true;
      }
      if (cmd === "pet_write_template") return "D:/AppData/Ambra/pets/sample-sprite-pet";
      if (cmd === "customization_open_dir") return true;
      return null;
    });

    render(<PetCharacterPanel />);
    await waitFor(() =>
      expect(screen.getByTestId("pet-card-my-mascot")).toBeInTheDocument(),
    );

    // Apply custom character and switch back to built-in
    fireEvent.click(screen.getByTestId("pet-card-my-mascot").querySelector("button")!);
    await waitFor(() => expect(usePetStore.getState().characterId).toBe("my-mascot"));
    fireEvent.click(screen.getByTestId("pet-card-builtin").querySelector("button")!);
    await waitFor(() => expect(usePetStore.getState().characterId).toBeNull());

    // Import, open dir, write template, two-step delete
    mockOpenDialog.mockResolvedValueOnce("D:/External/live2d-pack");
    fireEvent.click(screen.getByText("导入角色文件夹"));
    await waitFor(() =>
      expect(screen.getByTestId("pet-card-live2d-pack")).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByText("打开角色目录"));
    fireEvent.click(screen.getByText("生成示例模板"));
    await waitFor(() => expect(mockInvoke).toHaveBeenCalledWith("pet_write_template"));

    fireEvent.click(screen.getByLabelText("删除角色 Live2D 角色"));
    fireEvent.click(screen.getByText("确认删除"));
    await waitFor(() => expect(screen.queryByTestId("pet-card-live2d-pack")).toBeNull());

    // Character maker validation + image selection/removal + toggles + creation
    fireEvent.click(screen.getByText("生成并使用角色"));
    expect(mockInvoke).not.toHaveBeenCalledWith("pet_create_from_images", expect.anything());

    fireEvent.change(screen.getByLabelText("角色名称"), { target: { value: "自定义精灵" } });
    fireEvent.change(screen.getByLabelText("打招呼台词"), { target: { value: "你好呀主人！" } });
    fireEvent.click(screen.getByText("生成并使用角色"));
    expect(mockInvoke).not.toHaveBeenCalledWith("pet_create_from_images", expect.anything());

    mockOpenDialog.mockResolvedValueOnce("D:/Sprites/idle.gif");
    fireEvent.click(screen.getByLabelText("选择 待机（必需） 图片"));
    await waitFor(() => expect(screen.getByText("idle.gif")).toBeInTheDocument());

    mockOpenDialog.mockResolvedValueOnce("D:/Sprites/happy.gif");
    fireEvent.click(screen.getByLabelText("选择 开心 图片"));
    await waitFor(() => expect(screen.getByText("happy.gif")).toBeInTheDocument());
    fireEvent.click(screen.getByLabelText("移除 开心 图片"));
    expect(screen.queryByText("happy.gif")).toBeNull();

    fireEvent.click(screen.getByLabelText("全息效果"));
    fireEvent.click(screen.getByLabelText("悬浮动画"));
    fireEvent.click(screen.getByText("生成并使用角色"));
    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith(
        "pet_create_from_images",
        expect.objectContaining({
          request: expect.objectContaining({
            name: "自定义精灵",
            effects: { hologram: true, float: false },
          }),
        }),
      ),
    );

    // Direct SpritePet coverage (hologram + fallback to idle + keyboard + top/bottom clicks)
    const onPat = vi.fn();
    const onPoke = vi.fn();
    render(
      <SpritePet
        character={SAMPLE_PET}
        emotion="thinking"
        motion="bounce"
        onPatHead={onPat}
        onPokeCheek={onPoke}
      />,
    );
    const sprite = screen.getByTestId("sprite-pet");
    expect(sprite).toHaveAttribute("data-hologram", "true");
    expect(sprite.querySelector("img")).toHaveAttribute(
      "src",
      expect.stringContaining("idle.gif"),
    );
    vi.spyOn(sprite, "getBoundingClientRect").mockReturnValue({
      top: 0,
      left: 0,
      bottom: 180,
      right: 180,
      width: 180,
      height: 180,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
    fireEvent.click(sprite, { clientY: 20 });
    expect(onPat).toHaveBeenCalledTimes(1);
    fireEvent.click(sprite, { clientY: 140 });
    expect(onPoke).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(sprite, { key: "Enter" });
    expect(onPat).toHaveBeenCalledTimes(2);
  });

  it("renders spritesheet character cards and SpriteSheetPet frame stepping + sound toggle", async () => {
    vi.useFakeTimers();
    try {
      const onPat = vi.fn();
      const onPoke = vi.fn();
      const { rerender } = render(
        <SpriteSheetPet
          character={SAMPLE_SHEET_PET}
          emotion="working"
          motion="bounce"
          onPatHead={onPat}
          onPokeCheek={onPoke}
        />,
      );

      const sheetEl = screen.getByTestId("spritesheet-pet");
      expect(sheetEl).toHaveAttribute("data-row", "7");
      expect(sheetEl).toHaveAttribute("data-frame", "0");

      act(() => {
        vi.advanceTimersByTime(110);
      });
      expect(sheetEl).toHaveAttribute("data-frame", "1");

      // Fallback to idle row for unmapped emotion
      rerender(
        <SpriteSheetPet
          character={SAMPLE_SHEET_PET}
          emotion="sleepy"
          motion="none"
          onPatHead={onPat}
          onPokeCheek={onPoke}
        />,
      );
      expect(sheetEl).toHaveAttribute("data-row", "0");

      // Transitioning from working -> happy triggers completion audio hook safely
      rerender(
        <SpriteSheetPet
          character={SAMPLE_SHEET_PET}
          emotion="working"
          motion="none"
          onPatHead={onPat}
          onPokeCheek={onPoke}
        />,
      );
      rerender(
        <SpriteSheetPet
          character={SAMPLE_SHEET_PET}
          emotion="happy"
          motion="sparkle"
          onPatHead={onPat}
          onPokeCheek={onPoke}
        />,
      );
      expect(sheetEl).toHaveAttribute("data-row", "4");

      vi.spyOn(sheetEl, "getBoundingClientRect").mockReturnValue({
        top: 0,
        left: 0,
        bottom: 180,
        right: 180,
        width: 180,
        height: 180,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      });
      fireEvent.click(sheetEl, { clientY: 20 });
      expect(onPat).toHaveBeenCalledTimes(1);
      fireEvent.click(sheetEl, { clientY: 140 });
      expect(onPoke).toHaveBeenCalledTimes(1);
      fireEvent.keyDown(sheetEl, { key: " " });
      expect(onPat).toHaveBeenCalledTimes(2);

      // Mute / unmute button stops propagation
      const soundBtn = screen.getByTestId("spritesheet-sound-btn");
      fireEvent.click(soundBtn);
      expect(soundBtn).toHaveAttribute("aria-label", "开启桌宠提示音");
      fireEvent.click(soundBtn);
      expect(soundBtn).toHaveAttribute("aria-label", "静音桌宠提示音");
      expect(onPat).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "pet_list") return [SAMPLE_SHEET_PET];
      return null;
    });
    render(<PetCharacterPanel />);
    await waitFor(() =>
      expect(screen.getByTestId("pet-card-tieshan-kun")).toBeInTheDocument(),
    );
    expect(screen.getByText("精灵图动画 · 含音效")).toBeInTheDocument();
  });

  it("imports pet from ZIP, installs from GitHub URL, and browses/installs from community catalog", async () => {
    const catalog = Array.from({ length: 14 }, (_, idx) => ({
      slug: idx === 0 ? "firefly--lingxiaotian" : `pet-${idx}--dev`,
      name: idx === 0 ? "Firefly" : `Pet ${idx}`,
      zhName: idx === 0 ? "流萤" : `角色 ${idx}`,
      author: idx === 0 ? "legeling" : "dev",
      category: idx === 0 ? "Game Characters" : "Memes",
      license: "CC BY-NC 4.0",
      description: `Demo pet ${idx}`,
      previewUrl: `https://cdn.jsdelivr.net/gh/legeling/awesome-codex-pet@main/pets/${idx}/spritesheet.webp`,
      fallbackPreviewUrl: `https://raw.githubusercontent.com/legeling/awesome-codex-pet/main/pets/${idx}/spritesheet.webp`,
    }));
    let installedList: PetPackDto[] = [];

    mockInvoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "pet_list") return installedList;
      if (cmd === "pet_apply") return { petCharacterId: args?.characterId ?? null };
      if (cmd === "pet_install_from_zip") {
        const added: PetPackDto = {
          ...SAMPLE_SHEET_PET,
          manifest: { ...SAMPLE_SHEET_PET.manifest, id: "zip-pet", name: "ZIP 桌宠" },
        };
        installedList = [...installedList, added];
        return added;
      }
      if (cmd === "pet_install_from_url") {
        const added: PetPackDto = {
          ...SAMPLE_SHEET_PET,
          manifest: { ...SAMPLE_SHEET_PET.manifest, id: "url-pet", name: "URL 桌宠" },
        };
        installedList = [...installedList, added];
        return added;
      }
      if (cmd === "pet_fetch_community_catalog") return catalog;
      if (cmd === "pet_install_community_pet") {
        const added: PetPackDto = {
          ...SAMPLE_SHEET_PET,
          manifest: { ...SAMPLE_SHEET_PET.manifest, id: "firefly-lingxiaotian", name: "流萤" },
        };
        installedList = [...installedList, added];
        return added;
      }
      return null;
    });

    render(<PetCharacterPanel />);
    await waitFor(() => expect(screen.getByTestId("pet-community-hub")).toBeInTheDocument());

    // 1. Import from ZIP
    mockOpenDialog.mockResolvedValueOnce("D:/Downloads/cxk-codex-pet-main.zip");
    fireEvent.click(screen.getByText("导入 ZIP 压缩包"));
    await waitFor(() => expect(screen.getByTestId("pet-card-zip-pet")).toBeInTheDocument());

    // 2. URL install validation + submit
    fireEvent.click(screen.getByText("下载并安装"));
    expect(mockInvoke).not.toHaveBeenCalledWith("pet_install_from_url", expect.anything());
    fireEvent.change(screen.getByLabelText("开源桌宠仓库或 ZIP 链接"), {
      target: { value: "chen0416ccc-cpu/cxk-codex-pet" },
    });
    fireEvent.click(screen.getByText("下载并安装"));
    await waitFor(() => expect(screen.getByTestId("pet-card-url-pet")).toBeInTheDocument());

    // 3. Load community catalog, paginate, filter by category & search, fallback preview, install & re-apply
    fireEvent.click(screen.getByText("加载社区开源目录"));
    await waitFor(() => expect(screen.getByTestId("pet-community-browser")).toBeInTheDocument());
    expect(screen.getByText(/第 1 \/ 2 页/)).toBeInTheDocument();

    fireEvent.click(screen.getByText("下一页"));
    expect(screen.getByText(/第 2 \/ 2 页/)).toBeInTheDocument();
    fireEvent.click(screen.getByText("上一页"));

    // Filter by category and search
    fireEvent.click(screen.getByRole("tab", { name: "游戏角色" }));
    expect(screen.getByTestId("community-pet-firefly--lingxiaotian")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("搜索社区桌宠"), { target: { value: "流萤" } });
    const card = screen.getByTestId("community-pet-firefly--lingxiaotian");
    const img = card.querySelector("img")!;
    fireEvent.error(img);
    expect(img.src).toContain("raw.githubusercontent.com");

    // 1-click install -> turns into 已安装 · 应用
    fireEvent.click(card.querySelector("button")!);
    await waitFor(() => expect(screen.getByTestId("pet-card-firefly-lingxiaotian")).toBeInTheDocument());
    expect(card.querySelector("button")).toHaveTextContent("已安装 · 应用");
    fireEvent.click(card.querySelector("button")!);
    await waitFor(() => expect(usePetStore.getState().characterId).toBe("firefly-lingxiaotian"));
  });
});
