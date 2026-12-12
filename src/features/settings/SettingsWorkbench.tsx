import React, { useState } from "react";
import { Globe, Layers, Shield, Sliders } from "lucide-react";
import { BrowserBridgePanel } from "./BrowserBridgePanel";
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
              <BrowserBridgePanel />
            </>
          )}
        </div>
      )}
    </div>
  );
};
