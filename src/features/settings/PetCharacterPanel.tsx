import React, { useEffect, useMemo, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Download,
  FileArchive,
  FolderOpen,
  FolderPlus,
  Globe,
  ImagePlus,
  RefreshCw,
  Search,
  Sparkles,
  Trash2,
  Wand2,
  X,
} from "lucide-react";
import tieshanKunSheet from "../../assets/pet/tieshan-kun-sheet.webp";
import { Button, GlassCard, toast } from "../../components";
import { toAssetUrl } from "../../lib/assets";
import type { CommunityPetItemDto, PetPackDto } from "../../lib/types";
import { BUILTIN_PET_NAME, PET_EMOTIONS, type PetEmotion, usePetStore } from "../../stores/petStore";

const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg", "webp", "gif", "apng"];
const COMMUNITY_PAGE_SIZE = 12;

const CATEGORY_ZH_LABELS: Record<string, string> = {
  all: "全部",
  "Game Characters": "游戏角色",
  "Anime Characters": "动漫角色",
  "Original Characters": "原创角色",
  Mascots: "吉祥物",
  Animals: "动物伙伴",
  "Fantasy Creatures": "幻想生物",
  Robots: "机器人",
  "Human Avatars": "人物头像",
  Memes: "网络梗图",
  "Objects & Props": "物件与道具",
};

function sanitizeSlugToPackId(slug: string): string {
  return slug
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, "-")
    .replace(/-{2,}/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 48)
    .replace(/-$/, "");
}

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
  const communityCatalog = usePetStore((s) => s.communityCatalog);
  const communityLoading = usePetStore((s) => s.communityLoading);
  const communityError = usePetStore((s) => s.communityError);
  const loadCharacters = usePetStore((s) => s.loadCharacters);
  const applyCharacter = usePetStore((s) => s.applyCharacter);
  const installCharacterFromDir = usePetStore((s) => s.installCharacterFromDir);
  const installCharacterFromZip = usePetStore((s) => s.installCharacterFromZip);
  const loadCommunityCatalog = usePetStore((s) => s.loadCommunityCatalog);
  const installCommunityCharacter = usePetStore((s) => s.installCommunityCharacter);
  const installCharacterFromUrl = usePetStore((s) => s.installCharacterFromUrl);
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
  const [remoteUrl, setRemoteUrl] = useState("");
  const [installingUrl, setInstallingUrl] = useState(false);
  const [installingSlug, setInstallingSlug] = useState<string | null>(null);
  const [communitySearch, setCommunitySearch] = useState("");
  const [communityCategory, setCommunityCategory] = useState("all");
  const [communityPage, setCommunityPage] = useState(1);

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

  const handleImportZip = async () => {
    const selected = await openDialog({
      directory: false,
      multiple: false,
      title: "选择桌宠 ZIP 压缩包（支持 GitHub Download ZIP / Codex / DSH / Ambra 包）",
      filters: [{ name: "ZIP Archives", extensions: ["zip"] }],
    });
    if (typeof selected !== "string") return;
    const pack = await installCharacterFromZip(selected);
    if (pack) {
      toast.success(`已从 ZIP 导入角色「${pack.manifest.name}」`);
    }
  };

  const handleInstallUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    const target = remoteUrl.trim();
    if (!target) {
      toast.error("请先输入 GitHub 仓库（如 owner/repo）或 HTTPS .zip 链接");
      return;
    }
    setInstallingUrl(true);
    const pack = await installCharacterFromUrl(target);
    setInstallingUrl(false);
    if (pack) {
      setRemoteUrl("");
      await handleApply(pack.manifest.id, pack.manifest.name);
    }
  };

  const handleInstallCommunity = async (item: CommunityPetItemDto) => {
    const displayName = item.zhName?.trim() || item.name;
    setInstallingSlug(item.slug);
    const pack = await installCommunityCharacter({
      slug: item.slug,
      name: displayName,
      author: item.author,
    });
    setInstallingSlug(null);
    if (pack) {
      await handleApply(pack.manifest.id, pack.manifest.name);
    }
  };

  const installedIds = useMemo(
    () => new Set(characters.map((c) => c.manifest.id)),
    [characters],
  );

  const communityCategories = useMemo(() => {
    const set = new Set<string>();
    for (const item of communityCatalog) {
      if (item.category) set.add(item.category);
    }
    return ["all", ...Array.from(set)];
  }, [communityCatalog]);

  const filteredCommunity = useMemo(() => {
    const q = communitySearch.trim().toLowerCase();
    return communityCatalog.filter((item) => {
      if (communityCategory !== "all" && item.category !== communityCategory) {
        return false;
      }
      if (!q) return true;
      return (
        item.name.toLowerCase().includes(q) ||
        (item.zhName ?? "").toLowerCase().includes(q) ||
        item.author.toLowerCase().includes(q) ||
        item.slug.toLowerCase().includes(q) ||
        item.description.toLowerCase().includes(q)
      );
    });
  }, [communityCatalog, communityCategory, communitySearch]);

  const totalCommunityPages = Math.max(
    1,
    Math.ceil(filteredCommunity.length / COMMUNITY_PAGE_SIZE),
  );
  const safeCommunityPage = Math.min(communityPage, totalCommunityPages);
  const pagedCommunity = useMemo(() => {
    const start = (safeCommunityPage - 1) * COMMUNITY_PAGE_SIZE;
    return filteredCommunity.slice(start, start + COMMUNITY_PAGE_SIZE);
  }, [filteredCommunity, safeCommunityPage]);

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
          <Button size="sm" variant="ghost" icon={<FileArchive size={13} />} onClick={() => void handleImportZip()}>
            导入 ZIP 压缩包
          </Button>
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

      <GlassCard padding="md" className="ambra-settings-section" data-testid="pet-community-hub">
        <div className="ambra-community-head">
          <div>
            <h2 className="ambra-section-title">
              <Globe size={14} /> 开源社区桌宠市场 & 链接一键安装
            </h2>
            <p className="ambra-muted-copy">
              粘贴任意 GitHub 开源桌宠仓库（如 <code>owner/repo</code>、仓库链接或 HTTPS <code>.zip</code>），或直接浏览安装 <code>awesome-codex-pet</code> 社区免费角色目录（仅在你的本机本地下载，自动拦截脚本与越权路径）。
            </p>
          </div>
          <Button
            size="sm"
            variant="ghost"
            loading={communityLoading}
            icon={<RefreshCw size={12} />}
            onClick={() => {
              setCommunityPage(1);
              void loadCommunityCatalog();
            }}
          >
            {communityCatalog.length > 0 ? "刷新社区目录" : "加载社区开源目录"}
          </Button>
        </div>

        <form className="ambra-community-url-form" onSubmit={(e) => void handleInstallUrl(e)}>
          <input
            className="ambra-input"
            aria-label="开源桌宠仓库或 ZIP 链接"
            placeholder="例如：chen0416ccc-cpu/cxk-codex-pet 或 https://github.com/timerring/codex-pet-naiwa"
            value={remoteUrl}
            onChange={(e) => setRemoteUrl(e.target.value)}
          />
          <Button
            type="submit"
            size="sm"
            loading={installingUrl}
            icon={<Download size={12} />}
          >
            下载并安装
          </Button>
        </form>

        {communityError && (
          <p className="ambra-error-copy" role="alert">
            {communityError}
          </p>
        )}

        {communityCatalog.length > 0 && (
          <div className="ambra-community-browser" data-testid="pet-community-browser">
            <div className="ambra-community-filters">
              <div className="ambra-community-search">
                <Search size={13} aria-hidden="true" />
                <input
                  className="ambra-input"
                  aria-label="搜索社区桌宠"
                  placeholder={`搜索 ${communityCatalog.length} 个开源社区角色（中英文名 / 作者）…`}
                  value={communitySearch}
                  onChange={(e) => {
                    setCommunitySearch(e.target.value);
                    setCommunityPage(1);
                  }}
                />
              </div>
              <div className="ambra-community-cats" role="tablist" aria-label="社区桌宠分类">
                {communityCategories.map((cat) => (
                  <button
                    key={cat}
                    type="button"
                    role="tab"
                    aria-selected={communityCategory === cat}
                    className={`ambra-community-cat-pill${communityCategory === cat ? " is-active" : ""}`}
                    onClick={() => {
                      setCommunityCategory(cat);
                      setCommunityPage(1);
                    }}
                  >
                    {CATEGORY_ZH_LABELS[cat] ?? cat}
                  </button>
                ))}
              </div>
            </div>

            {pagedCommunity.length === 0 ? (
              <p className="ambra-muted-copy">没有匹配当前关键词的社区桌宠，试试换个词或切换「全部」分类。</p>
            ) : (
              <>
                <div className="ambra-community-grid" role="list" aria-label="社区开源桌宠列表">
                  {pagedCommunity.map((item) => {
                    const display = item.zhName?.trim() || item.name;
                    const subName =
                      item.zhName && item.zhName.trim() !== item.name ? item.name : "";
                    const packId = sanitizeSlugToPackId(item.slug);
                    const isInstalled = installedIds.has(packId);
                    const isBusy = installingSlug === item.slug;
                    return (
                      <div
                        key={item.slug}
                        role="listitem"
                        className="ambra-theme-card ambra-community-card"
                        data-testid={`community-pet-${item.slug}`}
                      >
                        <div className="ambra-pet-card-thumb">
                          <div className="ambra-pet-sheet-crop">
                            <img
                              src={item.previewUrl}
                              alt={display}
                              loading="lazy"
                              onError={(e) => {
                                const img = e.currentTarget;
                                if (img.dataset.fallbackApplied !== "1") {
                                  img.dataset.fallbackApplied = "1";
                                  img.src = item.fallbackPreviewUrl;
                                }
                              }}
                            />
                          </div>
                        </div>
                        <strong title={display}>
                          {display}
                          {subName ? <small className="ambra-community-sub"> · {subName}</small> : null}
                        </strong>
                        <span className="ambra-muted-copy" title={item.license}>
                          {item.author ? `by ${item.author}` : "Community"}
                          {item.category ? ` · ${CATEGORY_ZH_LABELS[item.category] ?? item.category}` : ""}
                        </span>
                        <Button
                          size="sm"
                          variant={isInstalled ? "ghost" : "primary"}
                          loading={isBusy}
                          icon={!isInstalled ? <Download size={11} /> : undefined}
                          onClick={() =>
                            isInstalled
                              ? void handleApply(packId, display)
                              : void handleInstallCommunity(item)
                          }
                        >
                          {isInstalled ? "已安装 · 应用" : "一键安装"}
                        </Button>
                      </div>
                    );
                  })}
                </div>

                {totalCommunityPages > 1 && (
                  <div className="ambra-community-pager">
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={safeCommunityPage <= 1}
                      onClick={() => setCommunityPage((p) => Math.max(1, p - 1))}
                    >
                      上一页
                    </Button>
                    <span className="ambra-muted-copy">
                      第 {safeCommunityPage} / {totalCommunityPages} 页（共 {filteredCommunity.length} 个角色）
                    </span>
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={safeCommunityPage >= totalCommunityPages}
                      onClick={() => setCommunityPage((p) => Math.min(totalCommunityPages, p + 1))}
                    >
                      下一页
                    </Button>
                  </div>
                )}
              </>
            )}
          </div>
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
