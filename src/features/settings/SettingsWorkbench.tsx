import React, { useState } from "react";
import { Globe, Layers, Shield, Sliders } from "lucide-react";
import { GlassCard } from "../../components";
import { useSettingsStore } from "../../stores/settingsStore";
import { ModelSlotsPanel } from "./ModelSlotsPanel";
import { PrivacyBlacklistEditor } from "./PrivacyBlacklistEditor";
import { ScreenSenseConsole } from "./ScreenSenseConsole";

export type SettingsSectionFilter =
  | "all"
  | "models"
  | "screen-sense"
  | "privacy-bridge";

export interface SettingsWorkbenchProps {
  theme?: "light" | "dark";
  onThemeChange?: (theme: "light" | "dark") => void;
  initialSection?: SettingsSectionFilter;
}

export const SettingsWorkbench: React.FC<SettingsWorkbenchProps> = ({
  theme = "light",
  onThemeChange,
  initialSection = "all",
}) => {
  const [section, setSection] = useState<SettingsSectionFilter>(initialSection);
  const config = useSettingsStore((s) => s.config);
  const bridgeEnabled = config?.browserBridge?.enabled ?? true;
  const bridgePort = config?.browserBridge?.port ?? 27183;

  const showModels = section === "all" || section === "models";
  const showScreenSense = section === "all" || section === "screen-sense";
  const showPrivacyBridge = section === "all" || section === "privacy-bridge";

  return (
    <div className="ambra-settings-workbench" data-testid="settings-workbench">
      <div
        className="ambra-settings-filter-bar"
        role="tablist"
        aria-label="设置分区筛选"
      >
        <button
          type="button"
          role="tab"
          aria-selected={section === "all"}
          className={`ambra-memory-subtab${section === "all" ? " is-active" : ""}`}
          onClick={() => setSection("all")}
        >
          <Layers size={13} />
          <span>全部设置</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={section === "models"}
          className={`ambra-memory-subtab${section === "models" ? " is-active" : ""}`}
          onClick={() => setSection("models")}
        >
          <Sliders size={13} />
          <span>模型与外观</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={section === "screen-sense"}
          className={`ambra-memory-subtab${section === "screen-sense" ? " is-active" : ""}`}
          onClick={() => setSection("screen-sense")}
        >
          <Shield size={13} />
          <span>屏幕感知与预算</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={section === "privacy-bridge"}
          className={`ambra-memory-subtab${section === "privacy-bridge" ? " is-active" : ""}`}
          onClick={() => setSection("privacy-bridge")}
        >
          <Globe size={13} />
          <span>隐私黑名单与桥接</span>
        </button>
      </div>

      {showModels && (
        <ModelSlotsPanel theme={theme} onThemeChange={onThemeChange} />
      )}

      {(showScreenSense || showPrivacyBridge) && (
        <div className="ambra-gallery-paper ambra-settings-panel">
          {showScreenSense && <ScreenSenseConsole />}
          {showPrivacyBridge && (
            <>
              <PrivacyBlacklistEditor />

              <GlassCard
                padding="md"
                className="ambra-settings-section ambra-bridge-placeholder"
                data-testid="browser-bridge-placeholder"
              >
                <div className="ambra-section-head-row">
                  <div>
                    <h2 className="ambra-section-title">
                      <Globe size={15} />
                      <span>浏览器扩展本地桥接（127.0.0.1 HTTP Bridge）</span>
                    </h2>
                    <p className="ambra-muted-copy">
                      兼容 Chrome / Edge 网页划词与 AI 对话采集扩展，仅绑定本机回环地址并通过 Keyring Token 鉴权。
                    </p>
                  </div>
                  <span className="ambra-chip">
                    {bridgeEnabled ? "已配置就绪" : "已禁用"} · 127.0.0.1:{bridgePort}
                  </span>
                </div>
                <div className="ambra-privacy-notice">
                  <Globe size={15} />
                  <div>
                    <strong>配对令牌与实时连接面板将在 M5（W8）接入运行态服务</strong>
                    <p>
                      当前配置端点：<code>http://127.0.0.1:{bridgePort}</code>。完成后可在此查看配对码、重置 Token 与验证扩展连接。
                    </p>
                  </div>
                </div>
              </GlassCard>
            </>
          )}
        </div>
      )}
    </div>
  );
};
