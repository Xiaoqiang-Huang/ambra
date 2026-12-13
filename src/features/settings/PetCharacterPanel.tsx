import React, { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { FolderOpen, FolderPlus, ImagePlus, Sparkles, Trash2, Wand2, X } from "lucide-react";
import tieshanKunSheet from "../../assets/pet/tieshan-kun-sheet.webp";
import { Button, GlassCard, toast } from "../../components";
import { toAssetUrl } from "../../lib/assets";
import type { PetPackDto } from "../../lib/types";
import { BUILTIN_PET_NAME, PET_EMOTIONS, type PetEmotion, usePetStore } from "../../stores/petStore";

const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg", "webp", "gif", "apng"];

export const PET_EMOTION_LABELS: Record<PetEmotion, string> = {
  idle: "待机（必需）",
  happy: "开心",
  thinking: "思考",
  working: "工作中",
  shy: "害羞",
  focus: "专注",
  sleepy: "犯困",
};

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

function characterThumb(pack: PetPackDto): string | null {
  if (pack.manifest.renderer === "spritesheet" && pack.spritesheetPath) {
    return toAssetUrl(pack.spritesheetPath);
  }
  const idle = pack.statePaths.idle;
  return idle ? toAssetUrl(idle) : null;
}

function rendererLabel(pack: PetPackDto): string {
  if (pack.manifest.renderer === "live2d") return "Live2D 模型";
  if (pack.manifest.renderer === "spritesheet") {
    return pack.soundPath ? "精灵图动画 · 含音效" : "精灵图动画";
  }
  return "图片角色";
}

/** Settings → 桌宠角色: character gallery, pack management and the image-based character maker. */
export const PetCharacterPanel: React.FC = () => {
  const characters = usePetStore((s) => s.characters);
  const characterId = usePetStore((s) => s.characterId);
  const error = usePetStore((s) => s.characterError);
  const loadCharacters = usePetStore((s) => s.loadCharacters);
  const applyCharacter = usePetStore((s) => s.applyCharacter);
  const installCharacterFromDir = usePetStore((s) => s.installCharacterFromDir);
  const createCharacter = usePetStore((s) => s.createCharacter);
  const deleteCharacter = usePetStore((s) => s.deleteCharacter);
  const writeCharacterTemplate = usePetStore((s) => s.writeCharacterTemplate);
  const openCharacterDir = usePetStore((s) => s.openCharacterDir);
  const setPetVisible = usePetStore((s) => s.setVisible);
  const setPetMinimized = usePetStore((s) => s.setMinimized);

  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [greeting, setGreeting] = useState("");
  const [states, setStates] = useState<Partial<Record<PetEmotion, string>>>({});
  const [hologram, setHologram] = useState(false);
  const [float, setFloat] = useState(true);
  const [creating, setCreating] = useState(false);

  useEffect(() => {
    void loadCharacters();
  }, [loadCharacters]);

  const showPet = () => {
    setPetVisible(true);
    setPetMinimized(false);
  };

  const handleApply = async (id: string | null, label: string) => {
    if (await applyCharacter(id)) {
      showPet();
      toast.success(`桌宠已切换为「${label}」`);
    }
  };

  const handleImport = async () => {
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: "选择角色文件夹（Ambra 角色包 / Codex 8×9 桌宠 / DSH 精灵图仓库）",
    });
    if (typeof selected !== "string") return;
    const pack = await installCharacterFromDir(selected);
    if (pack) toast.success(`已导入角色「${pack.manifest.name}」`);
  };

  const handleTemplate = async () => {
    const dir = await writeCharacterTemplate();
    if (dir) toast.success(`示例角色模板已生成：${dir}`);
  };

  const handleDelete = async (pack: PetPackDto) => {
    if (pendingDelete !== pack.manifest.id) {
      setPendingDelete(pack.manifest.id);
      return;
    }
    setPendingDelete(null);
    if (await deleteCharacter(pack.manifest.id)) toast.success(`已删除角色「${pack.manifest.name}」`);
  };

  const pickImage = async (emotion: PetEmotion) => {
    const selected = await openDialog({
      multiple: false,
      directory: false,
      title: `选择「${PET_EMOTION_LABELS[emotion]}」状态图片`,
      filters: [{ name: "Images", extensions: IMAGE_EXTENSIONS }],
    });
    if (typeof selected === "string") {
      setStates((prev) => ({ ...prev, [emotion]: selected }));
    }
  };

  const handleCreate = async () => {
    if (!name.trim()) {
      toast.error("请先填写角色名称");
      return;
    }
    if (!states.idle) {
      toast.error("至少需要一张「待机」图片");
      return;
    }
    setCreating(true);
    const pack = await createCharacter({
      name: name.trim(),
      states: Object.fromEntries(Object.entries(states).filter(([, v]) => Boolean(v))) as Record<string, string>,
      effects: { hologram, float },
      lines: greeting.trim() ? { greeting: [greeting.trim()] } : undefined,
    });
    setCreating(false);
    if (pack) {
      await handleApply(pack.manifest.id, pack.manifest.name);
      setName("");
      setGreeting("");
      setStates({});
    }
  };

  return (
    <div className="ambra-gallery-paper ambra-settings-panel" data-testid="pet-character-panel">
      <div className="ambra-settings-head">
        <div>
          <h1 className="ambra-paper-title">桌宠角色</h1>
          <p className="ambra-muted-copy">
            默认内置 GitHub MIT 二创「铁山坤」8×9 帧动画角色「{BUILTIN_PET_NAME}」，同时支持单图角色、Live2D 模型，以及一键导入更多社区 Codex / DSH 精灵图桌宠包。
          </p>
        </div>
      </div>

      <GlassCard padding="md" className="ambra-settings-section">
        <h2 className="ambra-section-title">角色画廊</h2>
        <div className="ambra-theme-gallery" role="list" aria-label="桌宠角色画廊">
          <div
            role="listitem"
            className={`ambra-theme-card${characterId === null ? " is-active" : ""}`}
            data-testid="pet-card-builtin"
          >
            <div className="ambra-pet-card-thumb is-builtin">
              <div
                className="ambra-pet-sheet-thumb"
                role="img"
                aria-label={BUILTIN_PET_NAME}
                style={{
                  aspectRatio: "192 / 208",
                  backgroundImage: `url("${tieshanKunSheet}")`,
                  backgroundSize: "800% 900%",
                  backgroundPosition: "0% 0%",
                }}
              />
            </div>
            <strong>{BUILTIN_PET_NAME}</strong>
            <span className="ambra-muted-copy">内置二创 · 铁山坤 8×9 帧动画 (MIT)</span>
            <Button
              size="sm"
              variant={characterId === null ? "primary" : "ghost"}
              onClick={() => void handleApply(null, BUILTIN_PET_NAME)}
            >
              {characterId === null ? "使用中" : "应用"}
            </Button>
          </div>
          {characters.map((pack) => {
            const active = characterId === pack.manifest.id;
            const thumb = characterThumb(pack);
            return (
              <div
                key={pack.manifest.id}
                role="listitem"
                className={`ambra-theme-card${active ? " is-active" : ""}`}
                data-testid={`pet-card-${pack.manifest.id}`}
              >
                <div className="ambra-pet-card-thumb">
                  {pack.manifest.renderer === "spritesheet" && thumb ? (
                    <div
                      className="ambra-pet-sheet-thumb"
                      role="img"
                      aria-label={pack.manifest.name}
                      style={{
                        aspectRatio: `${pack.manifest.spritesheet?.frameWidth ?? 192} / ${pack.manifest.spritesheet?.frameHeight ?? 208}`,
                        backgroundImage: `url("${thumb}")`,
                        backgroundSize: `${(pack.manifest.spritesheet?.cols ?? 8) * 100}% ${(pack.manifest.spritesheet?.rows ?? 9) * 100}%`,
                        backgroundPosition: "0% 0%",
                      }}
                    />
                  ) : thumb ? (
                    <img src={thumb} alt={pack.manifest.name} />
                  ) : (
                    <span>Live2D</span>
                  )}
                </div>
                <strong>{pack.manifest.name}</strong>
                <span className="ambra-muted-copy">
                  {rendererLabel(pack)}
                  {pack.manifest.effects?.hologram ? " · 全息" : ""}
                </span>
                <div className="ambra-theme-card-actions">
                  <Button
                    size="sm"
                    variant={active ? "primary" : "ghost"}
                    onClick={() => void handleApply(pack.manifest.id, pack.manifest.name)}
                  >
                    {active ? "使用中" : "应用"}
                  </Button>
                  <Button
                    size="sm"
                    variant="danger"
                    aria-label={`删除角色 ${pack.manifest.name}`}
                    onClick={() => void handleDelete(pack)}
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
            导入角色文件夹
          </Button>
          <Button size="sm" variant="ghost" icon={<FolderOpen size={13} />} onClick={() => void openCharacterDir()}>
            打开角色目录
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

      <GlassCard padding="md" className="ambra-settings-section" data-testid="pet-character-maker">
        <h2 className="ambra-section-title">
          <Sparkles size={14} /> 角色制作器
        </h2>
        <p className="ambra-muted-copy">
          每种情绪选一张图片（支持 PNG / JPG / WebP / GIF / APNG 动图），缺少的情绪会自动使用待机图。
        </p>
        <div className="ambra-form-grid">
          <label className="ambra-field">
            <span className="ambra-field-label">角色名称</span>
            <input
              className="ambra-input"
              aria-label="角色名称"
              maxLength={40}
              placeholder="例如：我的小伙伴"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
          </label>
          <label className="ambra-field">
            <span className="ambra-field-label">打招呼台词（可选）</span>
            <input
              className="ambra-input"
              aria-label="打招呼台词"
              maxLength={200}
              value={greeting}
              onChange={(e) => setGreeting(e.target.value)}
            />
          </label>
        </div>
        <div className="ambra-pet-emotion-grid">
          {PET_EMOTIONS.map((emotion) => {
            const path = states[emotion];
            return (
              <div key={emotion} className="ambra-pet-emotion-row" data-testid={`pet-maker-${emotion}`}>
                <span className="ambra-field-label">{PET_EMOTION_LABELS[emotion]}</span>
                {path ? (
                  <>
                    <img className="ambra-pet-emotion-thumb" src={toAssetUrl(path)} alt={emotion} />
                    <span className="ambra-muted-copy" title={path}>
                      {fileName(path)}
                    </span>
                    <button
                      type="button"
                      className="ambra-icon-btn"
                      aria-label={`移除 ${PET_EMOTION_LABELS[emotion]} 图片`}
                      onClick={() => setStates((prev) => ({ ...prev, [emotion]: undefined }))}
                    >
                      <X size={12} />
                    </button>
                  </>
                ) : (
                  <Button
                    size="sm"
                    variant="ghost"
                    icon={<ImagePlus size={12} />}
                    aria-label={`选择 ${PET_EMOTION_LABELS[emotion]} 图片`}
                    onClick={() => void pickImage(emotion)}
                  >
                    选择图片
                  </Button>
                )}
              </div>
            );
          })}
        </div>
        <div className="ambra-theme-toolbar">
          <label className="ambra-checkbox-row">
            <input type="checkbox" aria-label="全息效果" checked={hologram} onChange={(e) => setHologram(e.target.checked)} />
            <span>全息效果（半透明 + 扫描线 + 青色辉光）</span>
          </label>
          <label className="ambra-checkbox-row">
            <input type="checkbox" aria-label="悬浮动画" checked={float} onChange={(e) => setFloat(e.target.checked)} />
            <span>悬浮动画</span>
          </label>
          <Button size="sm" loading={creating} onClick={() => void handleCreate()}>
            生成并使用角色
          </Button>
        </div>
      </GlassCard>
    </div>
  );
};
