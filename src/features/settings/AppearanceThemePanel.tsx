import React, { useEffect, useMemo, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { FolderOpen, FolderPlus, ImagePlus, Palette, Pencil, Trash2, Wand2 } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import { toAssetUrl } from "../../lib/assets";
import type { BackgroundFit, ThemeBase, ThemeManifest, ThemePackDto } from "../../lib/types";
import { THEME_DESIGNER_TOKENS, useThemeStore } from "../../stores/themeStore";

const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg", "webp", "gif", "svg"];

const BUILTIN_THEMES: {
  id: "light" | "dark" | "system";
  name: string;
  desc: string;
  swatches: string[];
}[] = [
  { id: "light", name: "暖羊皮纸", desc: "琥珀浅色 · Light", swatches: ["#F3EFE7", "#FCFBF8", "#B86A1E", "#181614"] },
  { id: "dark", name: "黑曜石", desc: "蜜珀深色 · Dark", swatches: ["#0E0D0C", "#161412", "#DF9642", "#F2EDE4"] },
  { id: "system", name: "跟随系统", desc: "自动匹配系统明暗", swatches: ["#F3EFE7", "#0E0D0C", "#B86A1E", "#DF9642"] },
];

export function defaultDesignerTokens(base: ThemeBase): Record<string, string> {
  return Object.fromEntries(THEME_DESIGNER_TOKENS.map((t) => [t.key, base === "dark" ? t.dark : t.light]));
}

function themeSwatches(pack: ThemePackDto): string[] {
  const t = pack.manifest.tokens ?? {};
  const base = pack.manifest.base === "dark" ? 1 : 0;
  const pick = (key: string, light: string, dark: string) => t[key] ?? (base ? dark : light);
  return [
    pick("--lg-canvas", "#F3EFE7", "#0E0D0C"),
    pick("--lg-paper", "#FCFBF8", "#161412"),
    pick("--lg-accent", "#B86A1E", "#DF9642"),
    pick("--lg-ink", "#181614", "#F2EDE4"),
  ];
}

function toColorInputValue(value: string | undefined, fallback: string): string {
  return value && /^#[0-9a-fA-F]{6}$/.test(value.trim()) ? value.trim() : fallback;
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** Settings → 外观与主题: theme gallery, pack management and the in-app theme designer. */
export const AppearanceThemePanel: React.FC = () => {
  const mode = useThemeStore((s) => s.mode);
  const customThemeId = useThemeStore((s) => s.customThemeId);
  const themes = useThemeStore((s) => s.themes);
  const error = useThemeStore((s) => s.error);
  const loadThemes = useThemeStore((s) => s.loadThemes);
  const applyMode = useThemeStore((s) => s.applyMode);
  const installFromDir = useThemeStore((s) => s.installFromDir);
  const deleteTheme = useThemeStore((s) => s.deleteTheme);
  const saveTheme = useThemeStore((s) => s.saveTheme);
  const writeTemplate = useThemeStore((s) => s.writeTemplate);
  const openDir = useThemeStore((s) => s.openDir);
  const setPreview = useThemeStore((s) => s.setPreview);

  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  const [editingId, setEditingId] = useState("");
  const [name, setName] = useState("我的主题");
  const [base, setBase] = useState<ThemeBase>("light");
  const [tokens, setTokens] = useState<Record<string, string>>(() => defaultDesignerTokens("light"));
  const [bgPath, setBgPath] = useState<string | null>(null);
  const [existingBg, setExistingBg] = useState<string | null>(null);
  const [bgOpacity, setBgOpacity] = useState(0.35);
  const [bgBlur, setBgBlur] = useState(0);
  const [bgFit, setBgFit] = useState<BackgroundFit>("cover");
  const [css, setCss] = useState("");
  const [livePreview, setLivePreview] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    void loadThemes();
  }, [loadThemes]);

  useEffect(() => () => setPreview(null), [setPreview]);

  const hasBackground = Boolean(bgPath || existingBg);
  const manifest: ThemeManifest = useMemo(
    () => ({
      schema: 1,
      id: editingId,
      name: name.trim(),
      author: "",
      version: "1.0.0",
      base,
      tokens,
      background: hasBackground
        ? { image: existingBg ?? "background.png", opacity: bgOpacity, blur: bgBlur, fit: bgFit }
        : null,
      css: null,
    }),
    [editingId, name, base, tokens, hasBackground, existingBg, bgOpacity, bgBlur, bgFit],
  );

  const previewBgUrl = bgPath
    ? toAssetUrl(bgPath)
    : existingBg
      ? toAssetUrl(themes.find((t) => t.manifest.id === editingId)?.backgroundPath)
      : null;

  useEffect(() => {
    if (livePreview) {
      setPreview({ manifest, css, backgroundUrl: previewBgUrl });
    }
  }, [livePreview, manifest, css, previewBgUrl, setPreview]);

  const activeKey = mode === "custom" ? `custom:${customThemeId}` : mode;

  const handleImport = async () => {
    const selected = await openDialog({ directory: true, multiple: false, title: "选择主题文件夹（包含 theme.json）" });
    if (typeof selected !== "string") return;
    const pack = await installFromDir(selected);
    if (pack) toast.success(`已导入主题「${pack.manifest.name}」`);
  };

  const handleTemplate = async () => {
    const dir = await writeTemplate();
    if (dir) toast.success(`示例主题模板已生成：${dir}`);
  };

  const handleDelete = async (id: string) => {
    if (pendingDelete !== id) {
      setPendingDelete(id);
      return;
    }
    setPendingDelete(null);
    if (await deleteTheme(id)) toast.success("主题已删除");
  };

  const handleEdit = (pack: ThemePackDto) => {
    const m = pack.manifest;
    setEditingId(m.id);
    setName(m.name);
    setBase(m.base);
    setTokens({ ...defaultDesignerTokens(m.base), ...m.tokens });
    setExistingBg(m.background?.image ?? null);
    setBgPath(null);
    setBgOpacity(m.background?.opacity ?? 0.35);
    setBgBlur(m.background?.blur ?? 0);
    setBgFit(m.background?.fit ?? "cover");
    setCss("");
    toast.info(`正在编辑「${m.name}」（额外 CSS 需重新填写）`);
  };

  const handleNewDesign = () => {
    setEditingId("");
    setName("我的主题");
    setBase("light");
    setTokens(defaultDesignerTokens("light"));
    setBgPath(null);
    setExistingBg(null);
    setCss("");
  };

  const handlePickBackground = async () => {
    const selected = await openDialog({
      multiple: false,
      directory: false,
      title: "选择背景图片",
      filters: [{ name: "Images", extensions: IMAGE_EXTENSIONS }],
    });
    if (typeof selected === "string") {
      setBgPath(selected);
    }
  };

  const handleSave = async () => {
    if (!name.trim()) {
      toast.error("请先为主题起个名字");
      return;
    }
    setSaving(true);
    const pack = await saveTheme(manifest, css, bgPath ?? undefined);
    if (pack) {
      setLivePreview(false);
      setPreview(null);
      await applyMode("custom", pack.manifest.id);
      setEditingId(pack.manifest.id);
      setExistingBg(pack.manifest.background?.image ?? null);
      setBgPath(null);
      toast.success(`主题「${pack.manifest.name}」已保存并应用`);
    }
    setSaving(false);
  };

  return (
    <div className="ambra-gallery-paper ambra-settings-panel" data-testid="appearance-theme-panel">
      <div className="ambra-settings-head">
        <div>
          <h1 className="ambra-paper-title">外观与主题</h1>
          <p className="ambra-muted-copy">
            内置浅色 / 深色，或导入、设计属于你自己的主题包（颜色变量 + 背景图 + 额外 CSS）。
          </p>
        </div>
      </div>

      <GlassCard padding="md" className="ambra-settings-section">
        <h2 className="ambra-section-title">主题画廊</h2>
        <div className="ambra-theme-gallery" role="list" aria-label="主题画廊">
          {BUILTIN_THEMES.map((t) => (
            <div
              key={t.id}
              role="listitem"
              className={`ambra-theme-card${activeKey === t.id ? " is-active" : ""}`}
              data-testid={`theme-card-${t.id}`}
            >
              <div className="ambra-theme-swatches" aria-hidden="true">
                {t.swatches.map((c) => (
                  <span key={c} style={{ background: c }} />
                ))}
              </div>
              <strong>{t.name}</strong>
              <span className="ambra-muted-copy">{t.desc}</span>
              <Button size="sm" variant={activeKey === t.id ? "primary" : "ghost"} onClick={() => void applyMode(t.id)}>
                {activeKey === t.id ? "使用中" : "应用"}
              </Button>
            </div>
          ))}
          {themes.map((pack) => {
            const key = `custom:${pack.manifest.id}`;
            return (
              <div
                key={pack.manifest.id}
                role="listitem"
                className={`ambra-theme-card${activeKey === key ? " is-active" : ""}`}
                data-testid={`theme-card-${pack.manifest.id}`}
              >
                <div className="ambra-theme-swatches" aria-hidden="true">
                  {themeSwatches(pack).map((c, i) => (
                    <span key={`${c}-${i}`} style={{ background: c }} />
                  ))}
                </div>
                <strong>{pack.manifest.name}</strong>
                <span className="ambra-muted-copy">
                  {pack.manifest.base === "dark" ? "深色基底" : "浅色基底"}
                  {pack.manifest.author ? ` · ${pack.manifest.author}` : ""}
                </span>
                <div className="ambra-theme-card-actions">
                  <Button
                    size="sm"
                    variant={activeKey === key ? "primary" : "ghost"}
                    onClick={() => void applyMode("custom", pack.manifest.id)}
                  >
                    {activeKey === key ? "使用中" : "应用"}
                  </Button>
                  <Button size="sm" variant="ghost" aria-label={`编辑主题 ${pack.manifest.name}`} onClick={() => handleEdit(pack)}>
                    <Pencil size={12} />
                  </Button>
                  <Button
                    size="sm"
                    variant="danger"
                    aria-label={`删除主题 ${pack.manifest.name}`}
                    onClick={() => void handleDelete(pack.manifest.id)}
                  >
                    {pendingDelete === pack.manifest.id ? "确认删除" : <Trash2 size={12} />}
                  </Button>
                </div>
              </div>
            );
          })}
        </div>
        <div className="ambra-theme-toolbar">
          <Button size="sm" variant="ghost" icon={<FolderPlus size={13} />} onClick={() => void handleImport()}>
            导入主题文件夹
          </Button>
          <Button size="sm" variant="ghost" icon={<FolderOpen size={13} />} onClick={() => void openDir("themes")}>
            打开主题目录
          </Button>
          <Button size="sm" variant="ghost" icon={<Wand2 size={13} />} onClick={() => void handleTemplate()}>
            生成示例模板
          </Button>
        </div>
        {error && (
          <p className="ambra-error-copy" role="alert">
            {error}
          </p>
        )}
      </GlassCard>

      <GlassCard padding="md" className="ambra-settings-section" data-testid="theme-designer">
        <div className="ambra-theme-designer-head">
          <h2 className="ambra-section-title">
            <Palette size={14} /> 主题设计器{editingId ? ` · 编辑 ${editingId}` : ""}
          </h2>
          {editingId && (
            <Button size="sm" variant="ghost" onClick={handleNewDesign}>
              新建主题
            </Button>
          )}
        </div>
        <div className="ambra-form-grid">
          <label className="ambra-field">
            <span className="ambra-field-label">主题名称</span>
            <input className="ambra-input" aria-label="主题名称" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
          </label>
          <label className="ambra-field">
            <span className="ambra-field-label">明暗基底</span>
            <select
              className="ambra-input"
              aria-label="明暗基底"
              value={base}
              onChange={(e) => {
                const next = e.target.value as ThemeBase;
                setBase(next);
                setTokens(defaultDesignerTokens(next));
              }}
            >
              <option value="light">浅色基底</option>
              <option value="dark">深色基底</option>
            </select>
          </label>
        </div>

        <div className="ambra-theme-color-grid">
          {THEME_DESIGNER_TOKENS.map((t) => (
            <label key={t.key} className="ambra-color-field" title={t.key}>
              <input
                type="color"
                aria-label={`颜色 ${t.label}`}
                value={toColorInputValue(tokens[t.key], base === "dark" ? t.dark : t.light)}
                onChange={(e) => setTokens((prev) => ({ ...prev, [t.key]: e.target.value }))}
              />
              <span>{t.label}</span>
            </label>
          ))}
        </div>

        <div className="ambra-theme-bg-row">
          <Button size="sm" variant="ghost" icon={<ImagePlus size={13} />} onClick={() => void handlePickBackground()}>
            {hasBackground ? "更换背景图" : "选择背景图"}
          </Button>
          {hasBackground && (
            <>
              <span className="ambra-muted-copy" data-testid="theme-bg-name">
                {bgPath ? fileName(bgPath) : existingBg}
              </span>
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  setBgPath(null);
                  setExistingBg(null);
                }}
              >
                移除
              </Button>
            </>
          )}
        </div>
        {hasBackground && (
          <div className="ambra-form-grid">
            <label className="ambra-field">
              <span className="ambra-field-label">背景不透明度 {Math.round(bgOpacity * 100)}%</span>
              <input
                type="range"
                aria-label="背景不透明度"
                min={0}
                max={1}
                step={0.05}
                value={bgOpacity}
                onChange={(e) => setBgOpacity(Number(e.target.value))}
              />
            </label>
            <label className="ambra-field">
              <span className="ambra-field-label">背景模糊 {bgBlur}px</span>
              <input
                type="range"
                aria-label="背景模糊"
                min={0}
                max={40}
                step={1}
                value={bgBlur}
                onChange={(e) => setBgBlur(Number(e.target.value))}
              />
            </label>
            <label className="ambra-field">
              <span className="ambra-field-label">填充方式</span>
              <select className="ambra-input" aria-label="背景填充方式" value={bgFit} onChange={(e) => setBgFit(e.target.value as BackgroundFit)}>
                <option value="cover">铺满 (cover)</option>
                <option value="contain">完整显示 (contain)</option>
              </select>
            </label>
          </div>
        )}

        <label className="ambra-field">
          <span className="ambra-field-label">额外 CSS（可选，远程 url() 与 @import 会被自动移除）</span>
          <textarea
            className="ambra-input ambra-theme-css-input"
            aria-label="额外 CSS"
            rows={4}
            spellCheck={false}
            placeholder=".ambra-workbench .ambra-brand-mark { border-radius: 50%; }"
            value={css}
            onChange={(e) => setCss(e.target.value)}
          />
        </label>

        <div
          className="ambra-theme-preview-card"
          data-testid="theme-preview-card"
          style={{
            background: tokens["--lg-paper"],
            color: tokens["--lg-ink"],
            borderColor: tokens["--lg-accent"],
          }}
        >
          <span style={{ color: tokens["--lg-muted"] }}>预览 · {name || "未命名主题"}</span>
          <span className="ambra-theme-preview-chip" style={{ background: tokens["--lg-accent"], color: tokens["--lg-paper"] }}>
            强调按钮
          </span>
          <span
            className="ambra-theme-preview-chip"
            style={{ background: tokens["--lg-user-bubble-bg"], color: tokens["--lg-user-bubble-ink"] }}
          >
            用户气泡
          </span>
        </div>

        <div className="ambra-theme-toolbar">
          <label className="ambra-checkbox-row">
            <input
              type="checkbox"
              aria-label="实时预览到整个界面"
              checked={livePreview}
              onChange={(e) => {
                setLivePreview(e.target.checked);
                if (!e.target.checked) setPreview(null);
              }}
            />
            <span>实时预览到整个界面</span>
          </label>
          <Button size="sm" loading={saving} onClick={() => void handleSave()}>
            保存并应用
          </Button>
        </div>
      </GlassCard>
    </div>
  );
};
