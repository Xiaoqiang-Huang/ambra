import React, { useState } from "react";
import { Globe, HeartHandshake, Layers, Shield, Sliders } from "lucide-react";
import { BrowserBridgePanel } from "./BrowserBridgePanel";
import { CompanionMemorySettingsPanel } from "./CompanionMemorySettingsPanel";
import { ModelSlotsPanel } from "./ModelSlotsPanel";
import { PrivacyBlacklistEditor } from "./PrivacyBlacklistEditor";
import { ScreenSenseConsole } from "./ScreenSenseConsole";

export type SettingsSectionFilter =
  | "all"
  | "models"
  | "companion-memory"
  | "screen-sense"
  | "privacy-bridge";

export interface SettingsWorkbenchProps {
  theme?: "light" | "dark" | "anime";
  onThemeChange?: (theme: "light" | "dark" | "anime") => void;
  initialSection?: SettingsSectionFilter;
}

export const SettingsWorkbench: React.FC<SettingsWorkbenchProps> = ({
  theme = "light",
  onThemeChange,
  initialSection = "all",
}) => {
  const [section, setSection] = useState<SettingsSectionFilter>(initialSection);

  const showModels = section === "all" || section === "models";
  const showCompanionMemory =
    section === "all" || section === "companion-memory";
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
          aria-selected={section === "companion-memory"}
          className={`ambra-memory-subtab${section === "companion-memory" ? " is-active" : ""}`}
          onClick={() => setSection("companion-memory")}
        >
          <HeartHandshake size={13} />
          <span>陪伴与记忆</span>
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

      {(showCompanionMemory || showScreenSense || showPrivacyBridge) && (
        <div className="ambra-gallery-paper ambra-settings-panel">
          {showCompanionMemory && <CompanionMemorySettingsPanel />}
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
