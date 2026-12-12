import React from "react";
import { CloudAlert, HardDrive, Lock, ShieldCheck } from "lucide-react";
import { Button, Modal } from "../../components";
import type { ScreenStorageMode } from "../../lib/types";
import { useScreenSenseStore } from "../../stores/screenSenseStore";
import { useSettingsStore } from "../../stores/settingsStore";

const STORAGE_MODE_SUMMARY: Record<ScreenStorageMode, string> = {
  "burn-after-analysis":
    "burn-after-analysis（阅后即焚）：15 分钟批处理完成后立即删除所有临时帧与拼图，稳态缓存严格控制在 < 20 MB。",
  "ring-buffer":
    "ring-buffer（环形缓存）：保留有限配额内的 2×2 拼图，超出上限或过期后按时间顺序自动 FIFO 清理。",
  "metadata-only":
    "metadata-only（仅元数据）：完全不截取屏幕图像，仅记录前台窗口标题与专注时长并生成 L0 文本摘要。",
};

export interface ScreenConsentModalProps {
  consentVersion?: number;
}

export const ScreenConsentModal: React.FC<ScreenConsentModalProps> = ({
  consentVersion = 1,
}) => {
  const open = useScreenSenseStore((s) => s.consentModalOpen);
  const loading = useScreenSenseStore((s) => s.loading);
  const cancelConsent = useScreenSenseStore((s) => s.cancelConsent);
  const confirmConsent = useScreenSenseStore((s) => s.confirmConsent);
  const config = useSettingsStore((s) => s.config);

  const visionSlot = config?.aiSlots?.vision;
  const isLocalOllama =
    visionSlot?.provider === "ollama" && Boolean(visionSlot.enabled);
  const isCloudConfigured =
    Boolean(visionSlot?.enabled) &&
    visionSlot?.provider !== "ollama" &&
    visionSlot?.provider !== "disabled";

  const storageMode: ScreenStorageMode =
    config?.screenSense?.storageMode ?? "burn-after-analysis";

  return (
    <Modal
      open={open}
      onClose={cancelConsent}
      title="开启屏幕感知前，请确认隐私与数据流向"
      className="ambra-consent-modal"
      closeOnBackdrop={false}
      footer={
        <>
          <Button variant="ghost" onClick={cancelConsent} disabled={loading}>
            取消（保持关闭）
          </Button>
          <Button
            variant="primary"
            loading={loading}
            onClick={() => void confirmConsent(consentVersion)}
          >
            我已了解并同意开启
          </Button>
        </>
      }
    >
      <div className="ambra-consent-body" data-testid="screen-consent-modal">
        {isLocalOllama ? (
          <div
            className="ambra-consent-banner is-local"
            data-testid="consent-vision-disclosure"
          >
            <ShieldCheck size={18} />
            <div>
              <strong>
                本地离线视觉模式 (Ollama) — 截图仅在本机内存与局部缓存处理，零画面上传云端
              </strong>
              <p>
                当前视觉槽位：{visionSlot?.model || "本地 Ollama 模型"}（
                {visionSlot?.baseUrl || "http://127.0.0.1:11434"}）。
              </p>
            </div>
          </div>
        ) : (
          <div
            className="ambra-consent-banner is-cloud"
            data-testid="consent-vision-disclosure"
          >
            <CloudAlert size={18} />
            <div>
              <strong>
                云端视觉分析模式 — 15 分钟 2×2 压缩拼图将发送至已配置的云端 VLM API
              </strong>
              <p>
                {isCloudConfigured
                  ? `当前视觉槽位：${visionSlot?.provider} · ${visionSlot?.model || "未指定模型"}。若希望完全离线，请先在模型槽位中将 Vision 切换为本地 Ollama。`
                  : "提示：当前尚未配置可用的 Vision VLM 槽位，请前往模型槽位配置云端 VLM 或本地 Ollama；未配置或超出每日预算时将自动降级为纯文本 L0 摘要（零图像上传）。"}
              </p>
            </div>
          </div>
        )}

        <div className="ambra-consent-section">
          <div className="ambra-consent-section-title">
            <HardDrive size={15} />
            <span>缓存存储策略</span>
          </div>
          <p className="ambra-muted-copy" data-testid="consent-storage-summary">
            {STORAGE_MODE_SUMMARY[storageMode]}
          </p>
          <p className="ambra-muted-copy">
            所有屏幕缓存强制存放在系统隔离目录，绝不写入你的 Vault 笔记目录。
          </p>
        </div>

        <div className="ambra-consent-section">
          <div className="ambra-consent-section-title">
            <Lock size={15} />
            <span>三层前置隐私过滤（截图前硬阻断）</span>
          </div>
          <ul className="ambra-consent-list">
            <li>第一层：进程黑名单（如 1Password、Bitwarden、KeePass 等密码管理器与网银）直接跳过截图。</li>
            <li>第二层：窗口标题正则黑名单（无痕模式、InPrivate、密码、登录、.env、token 等）直接阻断。</li>
            <li>第三层：当 Ambra 前台打开标记了 <code>ai_excluded</code> 或 <code>#private</code> 的私密笔记时自动停止记录。</li>
          </ul>
        </div>
      </div>
    </Modal>
  );
};
