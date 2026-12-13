import React, { useState } from "react";
import { Cat, Globe, HeartHandshake, Layers, Palette, Shield, Sliders } from "lucide-react";
import { AppearanceThemePanel } from "./AppearanceThemePanel";
import { BrowserBridgePanel } from "./BrowserBridgePanel";
import { CompanionMemorySettingsPanel } from "./CompanionMemorySettingsPanel";
import { ModelSlotsPanel } from "./ModelSlotsPanel";
import { PetCharacterPanel } from "./PetCharacterPanel";
import { PrivacyBlacklistEditor } from "./PrivacyBlacklistEditor";
import { PrivacyRedactionPanel } from "./PrivacyRedactionPanel";
import { ScreenSenseConsole } from "./ScreenSenseConsole";

export type SettingsSectionFilter =
  | "all"
  | "models"
  | "appearance"
  | "pet"
  | "companion-memory"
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
  const showAppearance = section === "all" || section === "appearance";
  const showPet = section === "all" || section === "pet";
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
          aria-selected={section === "appearance"}
          className={`ambra-memory-subtab${section === "appearance" ? " is-active" : ""}`}
          onClick={() => setSection("appearance")}
        >
          <Palette size={13} />
          <span>外观与主题</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={section === "pet"}
          className={`ambra-memory-subtab${section === "pet" ? " is-active" : ""}`}
          onClick={() => setSection("pet")}
        >
          <Cat size={13} />
          <span>桌宠角色</span>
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
          <span>隐私脱敏与桥接</span>
        </button>
      </div>

      {showModels && (
        <ModelSlotsPanel theme={theme} onThemeChange={onThemeChange} />
      )}

      {showAppearance && <AppearanceThemePanel />}

      {showPet && <PetCharacterPanel />}

      {(showCompanionMemory || showScreenSense || showPrivacyBridge) && (
        <div className="ambra-gallery-paper ambra-settings-panel">
          {showCompanionMemory && <CompanionMemorySettingsPanel />}
          {showScreenSense && <ScreenSenseConsole />}
          {showPrivacyBridge && (
            <>
              <PrivacyRedactionPanel />
              <PrivacyBlacklistEditor />
              <BrowserBridgePanel />
            </>
          )}
        </div>
      )}
    </div>
  );
};
