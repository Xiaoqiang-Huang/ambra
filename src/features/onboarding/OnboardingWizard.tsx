import React, { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  CheckCircle2,
  Cpu,
  FolderOpen,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
} from "lucide-react";
import { Button, GlassCard } from "../../components";
import type { AiProviderKind, CompanionRelationMode } from "../../lib/types";
import { useSettingsStore } from "../../stores/settingsStore";
import { useVaultStore } from "../../stores/vaultStore";
import { LifeInterviewPanel } from "./LifeInterviewPanel";

export interface OnboardingWizardProps {
  theme?: "light" | "dark";
  onComplete: () => void;
}

type AiSetupChoice = "cloud" | "ollama" | "skip";

const RELATION_MODES: {
  id: CompanionRelationMode;
  title: string;
  desc: string;
}[] = [
  {
    id: "twin",
    title: "数字分身（Twin · 默认）",
    desc: "坦诚直率、不谄媚，基于个人笔记与记忆做结构化分析与盲区提示。",
  },
  {
    id: "companion",
    title: "温暖伙伴（Companion）",
    desc: "先共情理解感受，再给出温和、可落地的建议与陪伴。",
  },
  {
    id: "intimate",
    title: "挚友 / 亲密（Intimate）",
    desc: "强调共同记忆与长期约定，保持健康边界下的深度情感连接。",
  },
];

export const OnboardingWizard: React.FC<OnboardingWizardProps> = ({
  theme = "light",
  onComplete,
}) => {
  const openOrCreateVault = useVaultStore((s) => s.openOrCreateVault);
  const vaultError = useVaultStore((s) => s.error);

  const updateSettings = useSettingsStore((s) => s.updateSettings);
  const saveSlotSecret = useSettingsStore((s) => s.saveSlotSecret);
  const detectOllama = useSettingsStore((s) => s.detectOllama);
  const ollamaRunning = useSettingsStore((s) => s.ollamaRunning);
  const ollamaModels = useSettingsStore((s) => s.ollamaModels);
  const settingsError = useSettingsStore((s) => s.error);

  const [step, setStep] = useState<1 | 2 | 3 | 4>(1);

  // Step 1: Vault
  const [vaultMode, setVaultMode] = useState<"create" | "existing">("create");
  const [vaultPath, setVaultPath] = useState("AmbraVault");
  const [step1Busy, setStep1Busy] = useState(false);

  // Step 2: AI Mode
  const [aiChoice, setAiChoice] = useState<AiSetupChoice>("cloud");
  const [cloudProvider, setCloudProvider] = useState<AiProviderKind>("openai");
  const [cloudBaseUrl, setCloudBaseUrl] = useState("https://api.openai.com/v1");
  const [cloudModel, setCloudModel] = useState("gpt-4o-mini");
  const [cloudApiKey, setCloudApiKey] = useState("");
  const [ollamaUrl, setOllamaUrl] = useState("http://127.0.0.1:11434");
  const [selectedOllamaModel, setSelectedOllamaModel] = useState("");
  const [step2Busy, setStep2Busy] = useState(false);

  // Step 3: Companion Mode
  const [relationMode, setRelationMode] =
    useState<CompanionRelationMode>("twin");
  const [step3Busy, setStep3Busy] = useState(false);

  const handleBrowseFolder = async () => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "选择 Vault 文件夹",
      });
      if (typeof selected === "string" && selected.trim()) {
        setVaultPath(selected.trim());
      }
    } catch {
      // Fallback: keep editable text input
    }
  };

  const handleStep1Next = async () => {
    const trimmed = vaultPath.trim();
    if (!trimmed) return;
    setStep1Busy(true);
    try {
      const info = await openOrCreateVault(trimmed, vaultMode === "create");
      if (info) {
        setStep(2);
      }
    } finally {
      setStep1Busy(false);
    }
  };

  const handleDetectOllama = async () => {
    await detectOllama(ollamaUrl.trim() || undefined);
    const models = useSettingsStore.getState().ollamaModels;
    if (models.length > 0 && !selectedOllamaModel) {
      setSelectedOllamaModel(models[0].name);
    }
  };

  const handleStep2Next = async () => {
    if (aiChoice === "skip") {
      setStep(3);
      return;
    }

    setStep2Busy(true);
    try {
      if (aiChoice === "cloud") {
        await updateSettings({
          aiSlots: {
            chat: {
              provider: cloudProvider,
              baseUrl: cloudBaseUrl.trim(),
              model: cloudModel.trim(),
              enabled: cloudProvider !== "disabled",
            },
          },
        });
        if (cloudApiKey.trim()) {
          await saveSlotSecret("chat", cloudApiKey.trim());
          setCloudApiKey("");
        }
      } else if (aiChoice === "ollama") {
        const chosen =
          selectedOllamaModel || ollamaModels[0]?.name || "qwen2.5:7b";
        await updateSettings({
          aiSlots: {
            chat: {
              provider: "ollama",
              baseUrl: ollamaUrl.trim() || "http://127.0.0.1:11434",
              model: chosen,
              enabled: true,
            },
          },
        });
      }
      setStep(3);
    } finally {
      setStep2Busy(false);
    }
  };

  const handleFinish = async () => {
    setStep3Busy(true);
    try {
      const updated = await updateSettings({
        onboardingCompleted: true,
        companion: {
          relationMode,
        },
      });
      if (updated || !useSettingsStore.getState().error) {
        onComplete();
      }
    } finally {
      setStep3Busy(false);
    }
  };

  return (
    <div
      className="ambra-onboarding-shell"
      data-theme={theme}
      data-testid="onboarding-wizard"
    >
      <GlassCard elevated padding="lg" className="ambra-onboarding-card">
        <div className="ambra-onboarding-header">
          <div className="ambra-chip is-purple">
            <Sparkles size={13} />
            <span>Ambra 琥珀 · 首次使用引导 ({step}/4)</span>
          </div>
          <h1 className="ambra-paper-title">
            {step === 1 && "第一步：选择你的本地知识库（Vault）"}
            {step === 2 && "第二步：配置 AI 能力模式"}
            {step === 3 && "第三步：选择陪伴关系与隐私基线"}
            {step === 4 && "第四步：人生初遇深访（写入五维记忆库）"}
          </h1>
        </div>

        <div className="ambra-onboarding-steps" aria-label="引导步骤">
          {[1, 2, 3, 4].map((idx) => (
            <span
              key={idx}
              className={`ambra-step-dot${step === idx ? " is-current" : ""}${step > idx ? " is-done" : ""}`}
            >
              {idx}
            </span>
          ))}
        </div>

        {step === 1 && (
          <div className="ambra-onboarding-body" data-testid="onboarding-step-1">
            <div className="ambra-choice-grid">
              <button
                type="button"
                className={`ambra-choice-card${vaultMode === "create" ? " is-selected" : ""}`}
                onClick={() => setVaultMode("create")}
              >
                <CheckCircle2 size={16} />
                <div>
                  <strong>创建默认 Vault</strong>
                  <p>在指定目录初始化全新的本地 Markdown 知识库。</p>
                </div>
              </button>
              <button
                type="button"
                className={`ambra-choice-card${vaultMode === "existing" ? " is-selected" : ""}`}
                onClick={() => setVaultMode("existing")}
              >
                <FolderOpen size={16} />
                <div>
                  <strong>打开现有 Obsidian Vault 文件夹</strong>
                  <p>直接挂载已有的 Markdown 文件夹，不破坏原有文件结构。</p>
                </div>
              </button>
            </div>

            <div className="ambra-field-row">
              <label className="ambra-field" style={{ flex: 1 }}>
                <span className="ambra-field-label">Vault 路径</span>
                <input
                  type="text"
                  className="ambra-input"
                  aria-label="Vault 路径"
                  value={vaultPath}
                  onChange={(e) => setVaultPath(e.target.value)}
                />
              </label>
              <Button variant="ghost" onClick={() => void handleBrowseFolder()}>
                选择文件夹
              </Button>
            </div>

            {vaultError && (
              <div className="ambra-inline-error" role="alert">
                {vaultError}
              </div>
            )}

            <div className="ambra-onboarding-footer">
              <Button
                variant="primary"
                loading={step1Busy}
                disabled={vaultPath.trim().length === 0}
                onClick={() => void handleStep1Next()}
              >
                打开并继续
              </Button>
            </div>
          </div>
        )}

        {step === 2 && (
          <div className="ambra-onboarding-body" data-testid="onboarding-step-2">
            <div className="ambra-choice-grid is-three">
              <button
                type="button"
                className={`ambra-choice-card${aiChoice === "cloud" ? " is-selected" : ""}`}
                onClick={() => setAiChoice("cloud")}
              >
                <Sparkles size={16} />
                <div>
                  <strong>云端 API (BYOK)</strong>
                  <p>使用你自己的 OpenAI 或 Anthropic 密钥，安全存于系统凭据库。</p>
                </div>
              </button>
              <button
                type="button"
                className={`ambra-choice-card${aiChoice === "ollama" ? " is-selected" : ""}`}
                onClick={() => setAiChoice("ollama")}
              >
                <Cpu size={16} />
                <div>
                  <strong>检测本地 Ollama</strong>
                  <p>100% 本地推理，数据不出设备。</p>
                </div>
              </button>
              <button
                type="button"
                className={`ambra-choice-card${aiChoice === "skip" ? " is-selected" : ""}`}
                onClick={() => setAiChoice("skip")}
              >
                <CheckCircle2 size={16} />
                <div>
                  <strong>暂不配置（仅本地笔记）</strong>
                  <p>纯本地编辑与 FTS5 全文检索开箱即用，随时可在设置中开启 AI。</p>
                </div>
              </button>
            </div>

            {aiChoice === "cloud" && (
              <div className="ambra-form-grid">
                <label className="ambra-field">
                  <span className="ambra-field-label">服务商</span>
                  <select
                    className="ambra-input"
                    aria-label="云端服务商"
                    value={cloudProvider}
                    onChange={(e) =>
                      setCloudProvider(e.target.value as AiProviderKind)
                    }
                  >
                    <option value="openai">OpenAI / 兼容接口</option>
                    <option value="anthropic">Anthropic</option>
                  </select>
                </label>
                <label className="ambra-field">
                  <span className="ambra-field-label">Base URL</span>
                  <input
                    type="text"
                    className="ambra-input"
                    value={cloudBaseUrl}
                    onChange={(e) => setCloudBaseUrl(e.target.value)}
                  />
                </label>
                <label className="ambra-field">
                  <span className="ambra-field-label">模型名称</span>
                  <input
                    type="text"
                    className="ambra-input"
                    value={cloudModel}
                    onChange={(e) => setCloudModel(e.target.value)}
                  />
                </label>
                <label className="ambra-field">
                  <span className="ambra-field-label">API Key（可选）</span>
                  <input
                    type="password"
                    className="ambra-input"
                    placeholder="仅保存在系统 Keyring，不会明文写入配置"
                    value={cloudApiKey}
                    onChange={(e) => setCloudApiKey(e.target.value)}
                  />
                </label>
              </div>
            )}

            {aiChoice === "ollama" && (
              <div className="ambra-ollama-setup">
                <div className="ambra-field-row">
                  <label className="ambra-field" style={{ flex: 1 }}>
                    <span className="ambra-field-label">Ollama 地址</span>
                    <input
                      type="text"
                      className="ambra-input"
                      value={ollamaUrl}
                      onChange={(e) => setOllamaUrl(e.target.value)}
                    />
                  </label>
                  <Button
                    variant="ghost"
                    onClick={() => void handleDetectOllama()}
                  >
                    检测本地 Ollama
                  </Button>
                </div>
                <div className="ambra-ollama-status" data-testid="onboarding-ollama-status">
                  {ollamaRunning
                    ? `已检测到本地 Ollama（${ollamaModels.length} 个模型）`
                    : "尚未检测到运行中的 Ollama，点击上方按钮检测。"}
                </div>
                {ollamaModels.length > 0 && (
                  <label className="ambra-field">
                    <span className="ambra-field-label">选择本地对话模型</span>
                    <select
                      className="ambra-input"
                      value={selectedOllamaModel}
                      onChange={(e) => setSelectedOllamaModel(e.target.value)}
                    >
                      {ollamaModels.map((m) => (
                        <option key={m.name} value={m.name}>
                          {m.name}
                        </option>
                      ))}
                    </select>
                  </label>
                )}
              </div>
            )}

            {settingsError && (
              <div className="ambra-inline-error" role="alert">
                {settingsError}
              </div>
            )}

            <div className="ambra-onboarding-footer">
              <Button variant="ghost" onClick={() => setStep(1)}>
                上一步
              </Button>
              <Button
                variant="primary"
                loading={step2Busy}
                onClick={() => void handleStep2Next()}
              >
                下一步
              </Button>
            </div>
          </div>
        )}

        {step === 3 && (
          <div className="ambra-onboarding-body" data-testid="onboarding-step-3">
            <div className="ambra-choice-grid is-three">
              {RELATION_MODES.map((mode) => (
                <button
                  key={mode.id}
                  type="button"
                  className={`ambra-choice-card${relationMode === mode.id ? " is-selected" : ""}`}
                  onClick={() => setRelationMode(mode.id)}
                >
                  <div>
                    <strong>{mode.title}</strong>
                    <p>{mode.desc}</p>
                  </div>
                </button>
              ))}
            </div>

            <div
              className="ambra-privacy-notice is-positive"
              data-testid="cloud-redaction-default-notice"
            >
              <ShieldCheck size={16} />
              <div>
                <strong>云端隐私防护默认开启（ON）：自动文本脱敏 + 本地 OCR 截图涂黑</strong>
                <p>
                  使用云端 LLM API 时，Ambra 默认在本地将手机号、身份证、银行卡、密钥、人名、路径用户名与公网 IP 替换为确定性占位符，并在发送视觉截图前通过 Windows 原生 OCR 涂黑敏感文字像素；本地 Ollama 接口自动跳过。
                </p>
              </div>
            </div>

            <div className="ambra-privacy-notice" data-testid="screen-sense-default-notice">
              <ShieldAlert size={16} />
              <div>
                <strong>隐私保护基线：桌面屏幕感知默认关闭（OFF）</strong>
                <p>
                  Ambra 不会在未征得你明确同意的情况下截取任何屏幕画面。日后如需开启屏幕时间轴与上下文感知，请在“系统设置”中阅读单独的授权说明并手动确认。
                </p>
              </div>
            </div>

            {settingsError && (
              <div className="ambra-inline-error" role="alert">
                {settingsError}
              </div>
            )}

            <div className="ambra-onboarding-footer">
              <Button variant="ghost" onClick={() => setStep(2)}>
                上一步
              </Button>
              <div className="ambra-field-row">
                <Button
                  variant="ghost"
                  loading={step3Busy}
                  onClick={() => void handleFinish()}
                >
                  进入 Ambra 工作台
                </Button>
                <Button
                  variant="primary"
                  icon={<Sparkles size={14} />}
                  onClick={() => setStep(4)}
                >
                  开始人生初遇深访（推荐）
                </Button>
              </div>
            </div>
          </div>
        )}

        {step === 4 && (
          <div className="ambra-onboarding-body" data-testid="onboarding-step-4">
            <LifeInterviewPanel
              mode="onboarding"
              onBack={() => setStep(3)}
              onSkip={() => void handleFinish()}
              onComplete={() => void handleFinish()}
            />
          </div>
        )}
      </GlassCard>
    </div>
  );
};
