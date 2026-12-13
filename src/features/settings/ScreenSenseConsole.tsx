import React, { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Flame,
  Gauge,
  HardDrive,
  PauseCircle,
  PlayCircle,
  ShieldAlert,
} from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import type { ScreenSenseState, ScreenStorageMode } from "../../lib/types";
import {
  getCacheBytesUsed,
  useScreenSenseStore,
} from "../../stores/screenSenseStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { ScreenConsentModal } from "./ScreenConsentModal";

const STATE_LABEL: Record<ScreenSenseState, string> = {
  off: "已关闭",
  active: "感知运行中",
  paused: "已暂停",
  afk: "离开空闲 (AFK)",
  privacy_blocked: "隐私规则阻断中",
};

function formatMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export const ScreenSenseConsole: React.FC = () => {
  const status = useScreenSenseStore((s) => s.status);
  const loading = useScreenSenseStore((s) => s.loading);
  const error = useScreenSenseStore((s) => s.error);
  const loadStatus = useScreenSenseStore((s) => s.loadStatus);
  const requestEnable = useScreenSenseStore((s) => s.requestEnable);
  const disableScreenSense = useScreenSenseStore((s) => s.disableScreenSense);
  const pauseScreenSense = useScreenSenseStore((s) => s.pauseScreenSense);
  const resumeScreenSense = useScreenSenseStore((s) => s.resumeScreenSense);
  const purgeToday = useScreenSenseStore((s) => s.purgeToday);
  const subscribeScreenEvents = useScreenSenseStore(
    (s) => s.subscribeScreenEvents,
  );

  const config = useSettingsStore((s) => s.config);
  const loadSettings = useSettingsStore((s) => s.loadSettings);
  const updateSettings = useSettingsStore((s) => s.updateSettings);

  const [confirmPurgeOpen, setConfirmPurgeOpen] = useState(false);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    if (!config) {
      void loadSettings();
    }
    if (!status) {
      void loadStatus();
    }
    void subscribeScreenEvents().then((stop) => {
      if (active) {
        unlisten = stop;
      } else {
        stop();
      }
    });

    return () => {
      active = false;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const enabled = status?.enabled ?? false;
  const runState: ScreenSenseState = status?.state ?? "off";
  const storageMode: ScreenStorageMode =
    status?.storageMode ??
    config?.screenSense?.storageMode ??
    "burn-after-analysis";
  const ringMaxMb = config?.screenSense?.ringMaxMb ?? 300;
  const dailyVlmBudget =
    config?.screenSense?.dailyVlmBudget ?? status?.budget?.limit ?? 40;

  const bytesUsed = getCacheBytesUsed(status?.cacheStats);
  const maxBytes = status?.cacheStats?.maxBytes ?? 20 * 1024 * 1024;
  const fileCount = status?.cacheStats?.fileCount ?? 0;
  const diskRatio =
    maxBytes > 0 ? Math.min(100, Math.round((bytesUsed / maxBytes) * 100)) : 0;

  const callsUsed = status?.budget?.callsUsed ?? 0;
  const callsLimit = status?.budget?.limit ?? dailyVlmBudget;
  const remainingCalls = Math.max(0, callsLimit - callsUsed);
  const budgetRatio =
    callsLimit > 0
      ? Math.min(100, Math.round((callsUsed / callsLimit) * 100))
      : 0;
  const budgetExhausted = callsLimit > 0 && callsUsed >= callsLimit;

  const handleToggleSwitch = () => {
    if (enabled) {
      void disableScreenSense().then((res) => {
        if (res && !res.enabled) {
          toast.info("屏幕感知已关闭");
        }
      });
    } else {
      // Consent Gate: never call screen_enable_with_consent directly!
      requestEnable();
    }
  };

  const handleStorageModeChange = async (nextMode: ScreenStorageMode) => {
    const updated = await updateSettings({
      screenSense: { storageMode: nextMode },
    });
    if (updated) {
      await loadStatus();
      toast.success(`存储策略已切换为 ${nextMode}`);
    }
  };

  const handleRingMaxChange = async (nextMb: number) => {
    const clamped = Math.min(2048, Math.max(100, Math.round(nextMb)));
    await updateSettings({
      screenSense: { ringMaxMb: clamped },
    });
  };

  const handleBudgetInputChange = async (nextBudget: number) => {
    if (!Number.isFinite(nextBudget)) return;
    const clamped = Math.max(0, Math.round(nextBudget));
    const updated = await updateSettings({
      screenSense: { dailyVlmBudget: clamped },
    });
    if (updated) {
      await loadStatus();
    }
  };

  const handlePause30m = async () => {
    const res = await pauseScreenSense(30);
    if (res) {
      toast.info("屏幕感知已暂停 30 分钟");
    }
  };

  const handlePauseToday = async () => {
    const res = await pauseScreenSense();
    if (res) {
      toast.info("屏幕感知已暂停至今日结束");
    }
  };

  const handleResume = async () => {
    const res = await resumeScreenSense();
    if (res) {
      toast.success("已恢复屏幕感知");
    }
  };

  const handleConfirmPurge = async () => {
    const ok = await purgeToday();
    setConfirmPurgeOpen(false);
    if (ok) {
      toast.success("已销毁今日全部屏幕缓存与活动记录");
    }
  };

  return (
    <GlassCard
      padding="md"
      className="ambra-settings-section ambra-screen-console"
      data-testid="screen-sense-console"
    >
      <div className="ambra-section-head-row">
        <div>
          <h2 className="ambra-section-title">
            <Activity size={15} />
            <span>屏幕感知控制台与成本治理</span>
          </h2>
          <p className="ambra-muted-copy">
            默认关闭、显式授权后才启用。支持阅后即焚缓存、每日 VLM 配额硬上限与一键销毁。
          </p>
        </div>

        <div className="ambra-console-toggle-wrap">
          <span
            className={`ambra-console-state-pill is-${runState}`}
            data-testid="screen-sense-state-pill"
          >
            <span className={`ambra-status-dot is-${runState}`} />
            <span>{STATE_LABEL[runState]}</span>
            {status?.activeApp && <span>· {status.activeApp}</span>}
          </span>
          <button
            type="button"
            role="switch"
            aria-checked={enabled}
            aria-label="启用屏幕感知"
            className={`ambra-switch${enabled ? " is-on" : ""}`}
            data-testid="screen-sense-toggle"
            disabled={loading}
            onClick={handleToggleSwitch}
          >
            <span className="ambra-switch-thumb" />
          </button>
        </div>
      </div>

      {status?.pausedUntil && runState === "paused" && (
        <div className="ambra-privacy-notice" data-testid="screen-paused-notice">
          <PauseCircle size={15} />
          <div>
            <strong>屏幕感知暂停中</strong>
            <p>预计恢复时间：{status.pausedUntil}</p>
          </div>
        </div>
      )}

      {error && (
        <div className="ambra-inline-error" role="alert">
          {error}
        </div>
      )}

      {/* Live Disk Usage & Daily VLM Budget Gauges */}
      <div className="ambra-gauge-grid">
        <div className="ambra-gauge-card" data-testid="disk-usage-gauge">
          <div className="ambra-gauge-head">
            <span className="ambra-gauge-title">
              <HardDrive size={14} />
              <span>实时磁盘缓存占用</span>
            </span>
            <span className="ambra-gauge-metric" data-testid="disk-usage-metric">
              {formatMb(bytesUsed)} / {formatMb(maxBytes)}
            </span>
          </div>
          <div
            className="ambra-gauge-track"
            role="progressbar"
            aria-label="磁盘缓存占用"
            aria-valuenow={diskRatio}
            aria-valuemin={0}
            aria-valuemax={100}
          >
            <div
              className={`ambra-gauge-fill${diskRatio >= 85 ? " is-warn" : ""}`}
              style={{ width: `${diskRatio}%` }}
            />
          </div>
          <div className="ambra-gauge-foot">
            <span>缓存文件数：{fileCount} 个</span>
            <span>使用率 {diskRatio}%</span>
          </div>

          <div className="ambra-gauge-controls">
            <label className="ambra-field">
              <span className="ambra-field-label">缓存存储模式</span>
              <select
                className="ambra-input ambra-input--sm"
                aria-label="缓存存储模式"
                value={storageMode}
                onChange={(e) =>
                  void handleStorageModeChange(e.target.value as ScreenStorageMode)
                }
              >
                <option value="burn-after-analysis">
                  burn-after-analysis（阅后即焚 &lt; 20 MB）
                </option>
                <option value="ring-buffer">ring-buffer（环形缓存）</option>
                <option value="metadata-only">metadata-only（仅窗口元数据）</option>
              </select>
            </label>

            {storageMode === "ring-buffer" && (
              <label className="ambra-field" data-testid="ring-max-slider-wrap">
                <span className="ambra-field-label">
                  环形缓存上限：{ringMaxMb} MB
                </span>
                <input
                  type="range"
                  aria-label="环形缓存上限 MB"
                  min={100}
                  max={2048}
                  step={50}
                  value={ringMaxMb}
                  onChange={(e) => void handleRingMaxChange(Number(e.target.value))}
                />
              </label>
            )}
          </div>
        </div>

        <div className="ambra-gauge-card" data-testid="vlm-budget-gauge">
          <div className="ambra-gauge-head">
            <span className="ambra-gauge-title">
              <Gauge size={14} />
              <span>今日 VLM 调用预算</span>
            </span>
            <span className="ambra-gauge-metric" data-testid="vlm-budget-metric">
              {callsUsed} / {callsLimit} 次
            </span>
          </div>
          <div
            className="ambra-gauge-track"
            role="progressbar"
            aria-label="每日 VLM 预算"
            aria-valuenow={budgetRatio}
            aria-valuemin={0}
            aria-valuemax={100}
          >
            <div
              className={`ambra-gauge-fill${budgetRatio >= 90 ? " is-warn" : ""}`}
              style={{ width: `${budgetRatio}%` }}
            />
          </div>
          <div className="ambra-gauge-foot">
            <span>今日剩余：{remainingCalls} 次</span>
            <span>占比 {budgetRatio}%</span>
          </div>

          <div className="ambra-gauge-controls">
            <label className="ambra-field">
              <span className="ambra-field-label">每日 VLM 上限（次）</span>
              <input
                type="number"
                className="ambra-input ambra-input--sm"
                aria-label="每日 VLM 上限"
                min={0}
                max={500}
                value={dailyVlmBudget}
                onChange={(e) =>
                  void handleBudgetInputChange(Number(e.target.value))
                }
              />
            </label>

            <div
              className={`ambra-budget-fallback-note${budgetExhausted ? " is-active" : ""}`}
              data-testid="l0-fallback-notice"
            >
              <ShieldAlert size={13} />
              <span>
                {budgetExhausted
                  ? "今日配额已耗尽：已自动切换为 l0-text-fallback（零图像上传）。"
                  : "超预算、离线或未配置 Vision VLM 时将自动降级为 l0-text-fallback 纯文本摘要。"}
              </span>
            </div>
          </div>
        </div>
      </div>

      {/* Quick Stop & Purge Controls */}
      <div className="ambra-console-actions">
        {enabled && status?.state === "paused" && (
          <Button
            size="sm"
            variant="primary"
            icon={<PlayCircle size={14} />}
            disabled={loading}
            onClick={() => void handleResume()}
          >
            恢复感知
          </Button>
        )}
        <Button
          size="sm"
          variant="ghost"
          icon={<PauseCircle size={14} />}
          disabled={loading}
          onClick={() => void handlePause30m()}
        >
          暂停 30 分钟
        </Button>
        <Button
          size="sm"
          variant="ghost"
          icon={<PauseCircle size={14} />}
          disabled={loading}
          onClick={() => void handlePauseToday()}
        >
          暂停今日
        </Button>
        <Button
          size="sm"
          variant="danger"
          icon={<Flame size={14} />}
          disabled={loading}
          onClick={() => setConfirmPurgeOpen(true)}
        >
          立即销毁今日缓存与记录
        </Button>
      </div>

      {confirmPurgeOpen && (
        <div
          className="ambra-forget-confirm"
          role="alertdialog"
          aria-label="确认销毁今日记录"
          data-testid="purge-today-confirm"
        >
          <span className="ambra-forget-confirm-copy">
            <AlertTriangle size={14} />
            <span>确认销毁今日所有屏幕缓存文件与活动块记录？此操作不可撤销。</span>
          </span>
          <div className="ambra-forget-confirm-actions">
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setConfirmPurgeOpen(false)}
            >
              取消
            </Button>
            <Button
              size="sm"
              variant="danger"
              loading={loading}
              onClick={() => void handleConfirmPurge()}
            >
              确认销毁
            </Button>
          </div>
        </div>
      )}

      <ScreenConsentModal />
    </GlassCard>
  );
};
