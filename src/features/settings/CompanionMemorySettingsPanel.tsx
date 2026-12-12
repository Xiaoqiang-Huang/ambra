import React, { useEffect, useState } from "react";
import { Brain, Heart, HeartHandshake, Save } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import {
  companionGetRelationshipProfile,
  companionSaveRelationshipProfile,
} from "../../lib/ipc";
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
  const [userNickname, setUserNickname] = useState("");
  const [companionName, setCompanionName] = useState("");
  const [sharedInsideJokes, setSharedInsideJokes] = useState("");
  const [anniversaries, setAnniversaries] = useState("");
  const [intimateBoundaryAck, setIntimateBoundaryAck] = useState(false);

  useEffect(() => {
    if (!config) {
      void loadSettings();
    }
    void Promise.resolve(companionGetRelationshipProfile())
      .then((profile) => {
        if (!profile) return;
        setUserNickname(profile.userNickname ?? "");
        setCompanionName(profile.companionName ?? "");
        setSharedInsideJokes(profile.sharedInsideJokes ?? "");
        setAnniversaries(profile.anniversaries ?? "");
        setIntimateBoundaryAck(Boolean(profile.intimateBoundaryAck));
      })
      .catch(() => {});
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
      await Promise.resolve(
        companionSaveRelationshipProfile({
          userNickname: userNickname.trim(),
          companionName: companionName.trim(),
          sharedInsideJokes: sharedInsideJokes.trim(),
          anniversaries: anniversaries.trim(),
          intimateBoundaryAck,
        }),
      ).catch(() => {});
      toast.success("已保存陪伴节律、关系画像与记忆镜像设置");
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

        <div className="ambra-relationship-profile-box" data-testid="relationship-profile-fields">
          <div className="ambra-field-label" style={{ display: "flex", alignItems: "center", gap: 6, marginBottom: 8 }}>
            <Heart size={13} />
            <span>关系画像（陪伴 / 亲密模式会自然呼应这些称呼与共同约定）</span>
          </div>
          <div className="ambra-form-grid">
            <label className="ambra-field">
              <span className="ambra-field-label">TA 如何称呼你</span>
              <input
                type="text"
                className="ambra-input ambra-input--sm"
                aria-label="你的称呼"
                placeholder="例如：阿明 / 队长"
                maxLength={40}
                value={userNickname}
                onChange={(e) => setUserNickname(e.target.value)}
              />
            </label>
            <label className="ambra-field">
              <span className="ambra-field-label">TA 的昵称</span>
              <input
                type="text"
                className="ambra-input ambra-input--sm"
                aria-label="TA 的昵称"
                placeholder="例如：琥珀 / 阿珀"
                maxLength={40}
                value={companionName}
                onChange={(e) => setCompanionName(e.target.value)}
              />
            </label>
            <label className="ambra-field">
              <span className="ambra-field-label">共同梗与小习惯</span>
              <input
                type="text"
                className="ambra-input ambra-input--sm"
                aria-label="共同梗与小习惯"
                placeholder="例如：深夜不许偷偷续咖啡"
                maxLength={300}
                value={sharedInsideJokes}
                onChange={(e) => setSharedInsideJokes(e.target.value)}
              />
            </label>
            <label className="ambra-field">
              <span className="ambra-field-label">重要纪念日与约定</span>
              <input
                type="text"
                className="ambra-input ambra-input--sm"
                aria-label="重要纪念日与约定"
                placeholder="例如：12月12日项目启动日"
                maxLength={300}
                value={anniversaries}
                onChange={(e) => setAnniversaries(e.target.value)}
              />
            </label>
          </div>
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
