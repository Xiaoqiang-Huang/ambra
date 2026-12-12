import React, { useEffect, useState } from "react";
import { Brain, HeartHandshake, Save } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import { useSettingsStore } from "../../stores/settingsStore";

export const CompanionMemorySettingsPanel: React.FC = () => {
  const config = useSettingsStore((s) => s.config);
  const loading = useSettingsStore((s) => s.loading);
  const loadSettings = useSettingsStore((s) => s.loadSettings);
  const updateSettings = useSettingsStore((s) => s.updateSettings);

  const [inputDebounceMs, setInputDebounceMs] = useState(1500);
  const [quietHoursStart, setQuietHoursStart] = useState("23:30");
  const [quietHoursEnd, setQuietHoursEnd] = useState("08:00");
  const [proactiveDailyLimit, setProactiveDailyLimit] = useState(2);
  const [proactiveCooldownMinutes, setProactiveCooldownMinutes] = useState(240);
  const [proactiveNotificationsEnabled, setProactiveNotificationsEnabled] =
    useState(true);
  const [nightRuminationHour, setNightRuminationHour] = useState(23);
  const [selfOverviewExportEnabled, setSelfOverviewExportEnabled] =
    useState(false);
  const [selfOverviewPath, setSelfOverviewPath] = useState(
    "Ambra/Self-Overview.md",
  );

  useEffect(() => {
    if (!config) {
      void loadSettings();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!config) return;
    setInputDebounceMs(config.companion.inputDebounceMs);
    setQuietHoursStart(config.companion.quietHoursStart);
    setQuietHoursEnd(config.companion.quietHoursEnd);
    setProactiveDailyLimit(config.companion.proactiveDailyLimit);
    setProactiveCooldownMinutes(config.companion.proactiveCooldownMinutes);
    setProactiveNotificationsEnabled(
      config.companion.proactiveNotificationsEnabled,
    );
    setNightRuminationHour(config.companion.nightRuminationHour);
    setSelfOverviewExportEnabled(config.memory.selfOverviewExportEnabled);
    setSelfOverviewPath(config.memory.selfOverviewPath);
  }, [config]);

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    const clampedDebounce = Math.min(
      5000,
      Math.max(0, Math.round(inputDebounceMs)),
    );
    const clampedDaily = Math.min(
      12,
      Math.max(0, Math.round(proactiveDailyLimit)),
    );
    const clampedCooldown = Math.min(
      1440,
      Math.max(15, Math.round(proactiveCooldownMinutes)),
    );
    const clampedHour = Math.min(
      23,
      Math.max(0, Math.round(nightRuminationHour)),
    );
    const cleanPath =
      selfOverviewPath.trim() || "Ambra/Self-Overview.md";

    const updated = await updateSettings({
      companion: {
        inputDebounceMs: clampedDebounce,
        quietHoursStart: quietHoursStart.trim() || "23:30",
        quietHoursEnd: quietHoursEnd.trim() || "08:00",
        proactiveDailyLimit: clampedDaily,
        proactiveCooldownMinutes: clampedCooldown,
        proactiveNotificationsEnabled,
        nightRuminationHour: clampedHour,
      },
      memory: {
        selfOverviewExportEnabled,
        selfOverviewPath: cleanPath,
      },
    });

    if (updated) {
      toast.success("已保存陪伴节律与记忆镜像设置");
    }
  };

  return (
    <GlassCard
      padding="md"
      className="ambra-settings-section"
      data-testid="companion-memory-settings"
    >
      <div className="ambra-section-head-row">
        <div>
          <h2 className="ambra-section-title">
            <HeartHandshake size={15} />
            <span>陪伴对话节律与五维记忆镜像</span>
          </h2>
          <p className="ambra-muted-copy">
            控制连续短句合并防抖、主动关怀免打扰时段、夜间反刍时间与 Self-Overview.md 自动导出。
          </p>
        </div>
      </div>

      <form className="ambra-settings-section" onSubmit={(e) => void handleSave(e)}>
        <div className="ambra-form-grid">
          <label className="ambra-field">
            <span className="ambra-field-label">短句合并防抖 (ms，0 为即时发送)</span>
            <input
              type="number"
              className="ambra-input ambra-input--sm"
              aria-label="短句合并防抖毫秒"
              min={0}
              max={5000}
              step={100}
              value={inputDebounceMs}
              onChange={(e) => setInputDebounceMs(Number(e.target.value))}
            />
          </label>

          <label className="ambra-field">
            <span className="ambra-field-label">免打扰开始时间 (HH:MM)</span>
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="免打扰开始时间"
              placeholder="23:30"
              value={quietHoursStart}
              onChange={(e) => setQuietHoursStart(e.target.value)}
            />
          </label>

          <label className="ambra-field">
            <span className="ambra-field-label">免打扰结束时间 (HH:MM)</span>
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="免打扰结束时间"
              placeholder="08:00"
              value={quietHoursEnd}
              onChange={(e) => setQuietHoursEnd(e.target.value)}
            />
          </label>

          <label className="ambra-field">
            <span className="ambra-field-label">每日主动关怀上限（次）</span>
            <input
              type="number"
              className="ambra-input ambra-input--sm"
              aria-label="每日主动关怀上限"
              min={0}
              max={12}
              value={proactiveDailyLimit}
              onChange={(e) => setProactiveDailyLimit(Number(e.target.value))}
            />
          </label>

          <label className="ambra-field">
            <span className="ambra-field-label">主动关怀冷却间隔（分钟）</span>
            <input
              type="number"
              className="ambra-input ambra-input--sm"
              aria-label="主动关怀冷却间隔"
              min={15}
              max={1440}
              step={15}
              value={proactiveCooldownMinutes}
              onChange={(e) =>
                setProactiveCooldownMinutes(Number(e.target.value))
              }
            />
          </label>

          <label className="ambra-field">
            <span className="ambra-field-label">夜间反刍触发钟点 (0–23 时)</span>
            <input
              type="number"
              className="ambra-input ambra-input--sm"
              aria-label="夜间反刍触发钟点"
              min={0}
              max={23}
              value={nightRuminationHour}
              onChange={(e) => setNightRuminationHour(Number(e.target.value))}
            />
          </label>
        </div>

        <div className="ambra-form-grid ambra-desktop-behavior-grid">
          <label className="ambra-checkbox-row">
            <input
              type="checkbox"
              aria-label="启用系统桌面主动关怀通知"
              checked={proactiveNotificationsEnabled}
              onChange={(e) =>
                setProactiveNotificationsEnabled(e.target.checked)
              }
            />
            <span>允许主动关怀发送系统桌面轻量通知</span>
          </label>

          <label className="ambra-checkbox-row">
            <input
              type="checkbox"
              aria-label="夜间反刍后自动导出 Self-Overview.md"
              checked={selfOverviewExportEnabled}
              onChange={(e) => setSelfOverviewExportEnabled(e.target.checked)}
            />
            <span>
              <Brain size={13} style={{ verticalAlign: "-2px", marginRight: 4 }} />
              夜间反刍后自动刷新 Vault 只读镜像
            </span>
          </label>

          <label className="ambra-field">
            <span className="ambra-field-label">只读心智镜像相对路径</span>
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="只读心智镜像相对路径"
              value={selfOverviewPath}
              onChange={(e) => setSelfOverviewPath(e.target.value)}
            />
          </label>
        </div>

        <div className="ambra-slot-actions">
          <Button
            type="submit"
            size="sm"
            variant="primary"
            icon={<Save size={13} />}
            loading={loading}
          >
            保存陪伴与记忆设置
          </Button>
        </div>
      </form>
    </GlassCard>
  );
};
