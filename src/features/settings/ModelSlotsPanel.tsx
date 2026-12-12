import React, { useEffect, useState } from "react";
import { CheckCircle2, Cpu, KeyRound, PlugZap, ShieldCheck } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import type {
  AiConnectionTestResult,
  AiProviderKind,
  AiSlotConfig,
  AiSlotName,
  LanguageCode,
  ThemeMode,
} from "../../lib/types";
import { useSettingsStore } from "../../stores/settingsStore";
import { useThemeStore } from "../../stores/themeStore";

export interface ModelSlotsPanelProps {
  theme?: "light" | "dark";
  onThemeChange?: (theme: "light" | "dark") => void;
}

const SLOT_META: { id: AiSlotName; title: string; desc: string }[] = [
  { id: "chat", title: "对话主槽位 (Chat)", desc: "用于日常对话、内在议会圆桌与笔记问答" },
  { id: "background", title: "后台精炼 (Background)", desc: "用于夜间反刍、记忆提炼与开放循环整理" },
  { id: "vision", title: "视觉理解 (Vision)", desc: "用于屏幕感知 2x2 拼图与图像解析" },
  { id: "embedding", title: "向量嵌入 (Embedding)", desc: "用于混合检索与五维记忆语义召回" },
];

const DEFAULT_SLOT: AiSlotConfig = {
  provider: "disabled",
  baseUrl: "",
  model: "",
  enabled: false,
};

export const ModelSlotsPanel: React.FC<ModelSlotsPanelProps> = ({
  theme = "light",
  onThemeChange,
}) => {
  const config = useSettingsStore((s) => s.config);
  const loading = useSettingsStore((s) => s.loading);
  const error = useSettingsStore((s) => s.error);
  const slotSecrets = useSettingsStore((s) => s.slotSecrets);
  const testingSlot = useSettingsStore((s) => s.testingSlot);
  const ollamaRunning = useSettingsStore((s) => s.ollamaRunning);
  const ollamaModels = useSettingsStore((s) => s.ollamaModels);

  const loadSettings = useSettingsStore((s) => s.loadSettings);
  const updateSettings = useSettingsStore((s) => s.updateSettings);
  const saveSlotSecret = useSettingsStore((s) => s.saveSlotSecret);
  const checkSlotSecret = useSettingsStore((s) => s.checkSlotSecret);
  const testSlotConnection = useSettingsStore((s) => s.testSlotConnection);
  const detectOllama = useSettingsStore((s) => s.detectOllama);

  const [slotDrafts, setSlotDrafts] = useState<Record<AiSlotName, AiSlotConfig>>({
    chat: DEFAULT_SLOT,
    background: DEFAULT_SLOT,
    vision: DEFAULT_SLOT,
    embedding: DEFAULT_SLOT,
  });
  const [secretInputs, setSecretInputs] = useState<Record<AiSlotName, string>>({
    chat: "",
    background: "",
    vision: "",
    embedding: "",
  });
  const [testResults, setTestResults] = useState<
    Partial<Record<AiSlotName, AiConnectionTestResult>>
  >({});
  const [ollamaUrl, setOllamaUrl] = useState("http://127.0.0.1:11434");
  const [shortcutDraft, setShortcutDraft] = useState("Ctrl+Shift+Space");

  useEffect(() => {
    if (!config) {
      void loadSettings();
    }
    for (const meta of SLOT_META) {
      void checkSlotSecret(meta.id);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!config) return;
    setSlotDrafts({
      chat: config.aiSlots?.chat ?? DEFAULT_SLOT,
      background: config.aiSlots?.background ?? DEFAULT_SLOT,
      vision: config.aiSlots?.vision ?? DEFAULT_SLOT,
      embedding: config.aiSlots?.embedding ?? DEFAULT_SLOT,
    });
    setShortcutDraft(config.globalCaptureShortcut ?? "Ctrl+Shift+Space");
  }, [config]);

  const updateDraftSlot = (
    slot: AiSlotName,
    patch: Partial<AiSlotConfig>,
  ) => {
    setSlotDrafts((prev) => ({
      ...prev,
      [slot]: { ...prev[slot], ...patch },
    }));
  };

  const handleSaveSlotConfig = async (slot: AiSlotName) => {
    const draft = slotDrafts[slot];
    const updated = await updateSettings({
      aiSlots: {
        [slot]: draft,
      },
    });
    if (updated) {
      toast.success(`已保存 ${slot} 槽位配置`);
    }
  };

  const handleSaveSecret = async (slot: AiSlotName) => {
    const rawKey = secretInputs[slot].trim();
    const ok = await saveSlotSecret(slot, rawKey);
    if (ok) {
      setSecretInputs((prev) => ({ ...prev, [slot]: "" }));
      toast.success(`已将 ${slot} API 密钥写入系统安全凭据库`);
    }
  };

  const handleTestSlot = async (slot: AiSlotName) => {
    await updateSettings({
      aiSlots: {
        [slot]: slotDrafts[slot],
      },
    });
    const res = await testSlotConnection(slot);
    setTestResults((prev) => ({ ...prev, [slot]: res }));
  };

  const handleThemeSelect = async (nextTheme: ThemeMode) => {
    if (nextTheme === "custom") return;
    await useThemeStore.getState().applyMode(nextTheme);
    await loadSettings();
    if (nextTheme === "light" || nextTheme === "dark") {
      onThemeChange?.(nextTheme);
    }
  };

  const handleLanguageSelect = async (language: LanguageCode) => {
    await updateSettings({ language });
  };

  const handleToggleLaunchOnStartup = async (checked: boolean) => {
    const updated = await updateSettings({ launchOnStartup: checked });
    if (updated) {
      toast.success(checked ? "已开启 Windows 开机自启" : "已关闭 Windows 开机自启");
    }
  };

  const handleToggleMinimizeToTray = async (checked: boolean) => {
    const updated = await updateSettings({ minimizeToTrayOnClose: checked });
    if (updated) {
      toast.success(checked ? "关闭窗口将最小化到系统托盘" : "关闭窗口将直接退出应用");
    }
  };

  const handleSaveGlobalShortcut = async () => {
    const trimmed = shortcutDraft.trim();
    const updated = await updateSettings({ globalCaptureShortcut: trimmed });
    if (updated) {
      toast.success(
        trimmed ? `全局快捷键已即时更新为 ${trimmed}` : "已清除全局闪念快捷键",
      );
    }
  };

  const activeTheme: ThemeMode = config?.theme ?? theme;
  const activeLanguage: LanguageCode = config?.language ?? "zh-CN";
  const launchOnStartup = config?.launchOnStartup ?? false;
  const minimizeToTrayOnClose = config?.minimizeToTrayOnClose ?? true;

  return (
    <div className="ambra-gallery-paper ambra-settings-panel" data-testid="model-slots-panel">
      <div className="ambra-settings-head">
        <div>
          <h1 className="ambra-paper-title">系统设置与 AI 模型槽位</h1>
          <p className="ambra-muted-copy">
            独立配置 4 个功能槽位的模型供应商；API 密钥仅保存在操作系统凭据管理器（Keyring），绝不写入配置文件。
          </p>
        </div>
      </div>

      {/* Appearance & Language */}
      <GlassCard padding="md" className="ambra-settings-section">
        <h2 className="ambra-section-title">外观与语言</h2>
        <div className="ambra-form-grid">
          <label className="ambra-field">
            <span className="ambra-field-label">主题外观</span>
            <select
              className="ambra-input"
              aria-label="主题外观"
              value={activeTheme}
              onChange={(e) => void handleThemeSelect(e.target.value as ThemeMode)}
            >
              <option value="light">暖羊皮纸 · 琥珀浅色 (Light)</option>
              <option value="dark">黑曜石树脂 · 蜜珀深色 (Dark)</option>
              <option value="system">跟随系统（System）</option>
              <option value="custom" disabled>
                自定义主题（在「外观与主题」中管理）
              </option>
            </select>
          </label>
          <label className="ambra-field">
            <span className="ambra-field-label">界面语言</span>
            <select
              className="ambra-input"
              aria-label="界面语言"
              value={activeLanguage}
              onChange={(e) =>
                void handleLanguageSelect(e.target.value as LanguageCode)
              }
            >
              <option value="zh-CN">简体中文 (zh-CN)</option>
              <option value="en-US">English (en-US)</option>
            </select>
          </label>
        </div>

        <div className="ambra-form-grid ambra-desktop-behavior-grid">
          <label className="ambra-checkbox-row">
            <input
              type="checkbox"
              aria-label="开机自动启动"
              checked={launchOnStartup}
              onChange={(e) => void handleToggleLaunchOnStartup(e.target.checked)}
            />
            <span>开机自动启动（写入当前用户启动项）</span>
          </label>

          <label className="ambra-checkbox-row">
            <input
              type="checkbox"
              aria-label="关闭窗口最小化到托盘"
              checked={minimizeToTrayOnClose}
              onChange={(e) => void handleToggleMinimizeToTray(e.target.checked)}
            />
            <span>关闭窗口时最小化到系统托盘</span>
          </label>

          <div className="ambra-field">
            <span className="ambra-field-label">闪念胶囊全局快捷键</span>
            <div className="ambra-field-row">
              <input
                type="text"
                className="ambra-input"
                aria-label="闪念胶囊全局快捷键"
                placeholder="例如 Ctrl+Shift+Space"
                value={shortcutDraft}
                onChange={(e) => setShortcutDraft(e.target.value)}
              />
              <Button
                size="sm"
                variant="ghost"
                loading={loading}
                onClick={() => void handleSaveGlobalShortcut()}
              >
                应用快捷键
              </Button>
            </div>
          </div>
        </div>
      </GlassCard>

      {/* Ollama Detector */}
      <GlassCard padding="md" className="ambra-settings-section">
        <div className="ambra-section-head-row">
          <div>
            <h2 className="ambra-section-title">
              <Cpu size={15} />
              <span>本地 Ollama 检测</span>
            </h2>
            <p className="ambra-muted-copy">
              {ollamaRunning
                ? `运行中 · 发现 ${ollamaModels.length} 个本地模型`
                : "检测本机运行的 Ollama 服务与已拉取模型"}
            </p>
          </div>
          <div className="ambra-field-row">
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="Ollama 服务地址"
              value={ollamaUrl}
              onChange={(e) => setOllamaUrl(e.target.value)}
            />
            <Button
              size="sm"
              variant="ghost"
              onClick={() => void detectOllama(ollamaUrl.trim() || undefined)}
            >
              检测本地 Ollama
            </Button>
          </div>
        </div>

        {ollamaModels.length > 0 && (
          <div className="ambra-ollama-model-list" data-testid="detected-ollama-models">
            {ollamaModels.map((m) => (
              <span key={m.name} className="ambra-chip">
                {m.name}
              </span>
            ))}
          </div>
        )}
      </GlassCard>

      {error && (
        <div className="ambra-inline-error" role="alert">
          {error}
        </div>
      )}

      {/* 4 AI Slots */}
      <div className="ambra-slots-grid">
        {SLOT_META.map((meta) => {
          const slotCfg = slotDrafts[meta.id] ?? DEFAULT_SLOT;
          const hasSecret = Boolean(slotSecrets[meta.id]);
          const testResult = testResults[meta.id];
          const isTesting = testingSlot === meta.id;

          return (
            <GlassCard
              key={meta.id}
              padding="md"
              className="ambra-slot-card"
              data-testid={`ai-slot-${meta.id}`}
            >
              <div className="ambra-slot-head">
                <div>
                  <h3 className="ambra-slot-title">{meta.title}</h3>
                  <p className="ambra-slot-desc">{meta.desc}</p>
                </div>
                <label className="ambra-checkbox-row">
                  <input
                    type="checkbox"
                    aria-label={`启用 ${meta.id} 槽位`}
                    checked={slotCfg.enabled}
                    onChange={(e) =>
                      updateDraftSlot(meta.id, { enabled: e.target.checked })
                    }
                  />
                  <span>启用</span>
                </label>
              </div>

              <div className="ambra-form-grid ambra-slot-form-grid">
                <label className="ambra-field">
                  <span className="ambra-field-label">供应商</span>
                  <select
                    className="ambra-input"
                    aria-label={`${meta.id} 供应商`}
                    value={slotCfg.provider}
                    onChange={(e) => {
                      const provider = e.target.value as AiProviderKind;
                      updateDraftSlot(meta.id, {
                        provider,
                        enabled: provider !== "disabled",
                        baseUrl:
                          provider === "ollama" && !slotCfg.baseUrl
                            ? ollamaUrl
                            : slotCfg.baseUrl,
                      });
                    }}
                  >
                    <option value="openai">OpenAI / 兼容</option>
                    <option value="anthropic">Anthropic</option>
                    <option value="ollama">Ollama (本地)</option>
                    <option value="disabled">已禁用</option>
                  </select>
                </label>

                <label className="ambra-field">
                  <span className="ambra-field-label">Base URL</span>
                  <input
                    type="text"
                    className="ambra-input"
                    aria-label={`${meta.id} Base URL`}
                    value={slotCfg.baseUrl}
                    onChange={(e) =>
                      updateDraftSlot(meta.id, { baseUrl: e.target.value })
                    }
                  />
                </label>

                <label className="ambra-field">
                  <span className="ambra-field-label">模型名称</span>
                  <input
                    type="text"
                    className="ambra-input"
                    aria-label={`${meta.id} 模型`}
                    value={slotCfg.model}
                    onChange={(e) =>
                      updateDraftSlot(meta.id, { model: e.target.value })
                    }
                  />
                </label>

                <div className="ambra-field">
                  <div className="ambra-secret-label-row">
                    <span className="ambra-field-label">API 密钥</span>
                    <span
                      className={`ambra-secret-badge${hasSecret ? " is-configured" : ""}`}
                      data-testid={`secret-badge-${meta.id}`}
                    >
                      <ShieldCheck size={12} />
                      <span>{hasSecret ? "已存储密钥" : "未存储密钥"}</span>
                    </span>
                  </div>
                  <div className="ambra-field-row">
                    <input
                      type="password"
                      className="ambra-input"
                      aria-label={`${meta.id} API 密钥`}
                      placeholder="输入新密钥以更新（从不回显）"
                      value={secretInputs[meta.id]}
                      onChange={(e) =>
                        setSecretInputs((prev) => ({
                          ...prev,
                          [meta.id]: e.target.value,
                        }))
                      }
                    />
                    <Button
                      size="sm"
                      variant="ghost"
                      icon={<KeyRound size={13} />}
                      onClick={() => void handleSaveSecret(meta.id)}
                    >
                      保存密钥
                    </Button>
                  </div>
                </div>
              </div>

              <div className="ambra-slot-actions">
                <Button
                  size="sm"
                  variant="ghost"
                  icon={<PlugZap size={13} />}
                  loading={isTesting}
                  onClick={() => void handleTestSlot(meta.id)}
                >
                  测试连接
                </Button>
                <Button
                  size="sm"
                  variant="primary"
                  loading={loading}
                  onClick={() => void handleSaveSlotConfig(meta.id)}
                >
                  保存配置
                </Button>
              </div>

              {testResult && (
                <div
                  className={`ambra-test-result${testResult.ok ? " is-ok" : " is-fail"}`}
                  data-testid={`test-result-${meta.id}`}
                >
                  <CheckCircle2 size={14} />
                  <span>
                    {testResult.ok
                      ? `连接成功（${testResult.latencyMs}ms）`
                      : `连接失败：${testResult.error ?? "未知错误"}`}
                  </span>
                </div>
              )}
            </GlassCard>
          );
        })}
      </div>
    </div>
  );
};
