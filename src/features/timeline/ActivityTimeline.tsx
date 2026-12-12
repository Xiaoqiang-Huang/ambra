import React, { useEffect } from "react";
import {
  Activity,
  AlertCircle,
  Calendar,
  ChevronLeft,
  ChevronRight,
  Clock,
  FileText,
  Layers,
  PauseCircle,
  Settings,
  Shield,
  Sparkles,
  Trash2,
} from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import type { ScreenActivityBlockDto, ScreenSenseState } from "../../lib/types";
import { useEditorStore } from "../../stores/editorStore";
import { useScreenSenseStore } from "../../stores/screenSenseStore";
import { DailyDraftGenerator } from "./DailyDraftGenerator";

export interface ActivityTimelineProps {
  onOpenNote?: (path: string) => void;
  onOpenSettings?: () => void;
}

const STATE_TEXT: Record<ScreenSenseState, string> = {
  off: "屏幕感知已关闭",
  active: "屏幕感知运行中",
  paused: "屏幕感知已暂停",
  afk: "离开空闲 (AFK)",
  privacy_blocked: "隐私过滤已阻断",
};

function formatTimeHm(isoOrRaw: string): string {
  const date = new Date(isoOrRaw);
  if (!Number.isNaN(date.getTime())) {
    const h = String(date.getHours()).padStart(2, "0");
    const m = String(date.getMinutes()).padStart(2, "0");
    return `${h}:${m}`;
  }
  const match = isoOrRaw.match(/(\d{2}:\d{2})/);
  return match ? match[1] : isoOrRaw;
}

function formatDuration(durationSec: number): string {
  if (durationSec < 60) {
    return `${Math.max(1, durationSec)} 秒`;
  }
  const mins = Math.round(durationSec / 60);
  if (mins < 60) {
    return `${mins} 分钟`;
  }
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  return rem > 0 ? `${hrs} 小时 ${rem} 分钟` : `${hrs} 小时`;
}

function clampScore(score: number): number {
  if (!Number.isFinite(score)) return 0;
  return Math.min(100, Math.max(0, Math.round(score)));
}

function analysisModeLabel(mode: ScreenActivityBlockDto["analysisMode"]): string {
  if (mode === "vlm-grid") return "VLM 2×2 拼图";
  if (mode === "l0-text-fallback") return "L0 文本降级";
  return mode;
}

function shiftIsoDate(isoDate: string, deltaDays: number): string {
  const parts = isoDate.split("-").map(Number);
  if (parts.length !== 3 || parts.some(Number.isNaN)) {
    return new Date().toISOString().slice(0, 10);
  }
  const utc = new Date(Date.UTC(parts[0], parts[1] - 1, parts[2] + deltaDays));
  return utc.toISOString().slice(0, 10);
}

function todayIsoDate(): string {
  const now = new Date();
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, "0");
  const d = String(now.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export const ActivityTimeline: React.FC<ActivityTimelineProps> = ({
  onOpenNote,
  onOpenSettings,
}) => {
  const status = useScreenSenseStore((s) => s.status);
  const timelineDate = useScreenSenseStore((s) => s.timelineDate);
  const blocks = useScreenSenseStore((s) => s.blocks);
  const loading = useScreenSenseStore((s) => s.loading);
  const error = useScreenSenseStore((s) => s.error);

  const loadStatus = useScreenSenseStore((s) => s.loadStatus);
  const loadTimeline = useScreenSenseStore((s) => s.loadTimeline);
  const deleteBlock = useScreenSenseStore((s) => s.deleteBlock);
  const pauseScreenSense = useScreenSenseStore((s) => s.pauseScreenSense);
  const subscribeScreenEvents = useScreenSenseStore(
    (s) => s.subscribeScreenEvents,
  );
  const clearError = useScreenSenseStore((s) => s.clearError);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    if (!status) {
      void loadStatus();
    }
    void loadTimeline(timelineDate);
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

  const runState: ScreenSenseState = status?.state ?? "off";

  const handleDateChange = (nextDate: string) => {
    if (!nextDate) return;
    void loadTimeline(nextDate);
  };

  const handleDeleteBlock = async (block: ScreenActivityBlockDto) => {
    const ok = await deleteBlock(block.id);
    if (ok) {
      toast.info(`已删除活动记录：${block.topic}`);
    }
  };

  const handleOpenMatchedDoc = async (docPath: string) => {
    await useEditorStore.getState().openDoc(docPath);
    onOpenNote?.(docPath);
  };

  const handleQuickPause = async () => {
    const res = await pauseScreenSense(30);
    if (res) {
      toast.info("屏幕感知已暂停 30 分钟");
    }
  };

  return (
    <article
      className="ambra-gallery-paper ambra-activity-timeline"
      data-testid="activity-timeline"
    >
      {/* Header & Date Picker */}
      <header className="ambra-timeline-head">
        <div>
          <div className="ambra-chip is-purple">
            <Activity size={12} />
            <span>Ambra 屏幕感知时间轴 · M4</span>
          </div>
          <h1 className="ambra-paper-title">今日数字足迹与专注时间轴</h1>
          <p className="ambra-muted-copy">
            按 15 分钟语义聚类记录专注节奏、卡顿信号与关联 Vault 笔记，支持随时逐条删除。
          </p>
        </div>

        <div className="ambra-timeline-date-bar">
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="前一天"
            title="前一天"
            onClick={() => handleDateChange(shiftIsoDate(timelineDate, -1))}
          >
            <ChevronLeft size={15} />
          </button>
          <label className="ambra-timeline-date-picker">
            <Calendar size={14} />
            <input
              type="date"
              className="ambra-input ambra-input--sm"
              aria-label="选择日期"
              value={timelineDate}
              onChange={(e) => handleDateChange(e.target.value)}
            />
          </label>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="后一天"
            title="后一天"
            onClick={() => handleDateChange(shiftIsoDate(timelineDate, 1))}
          >
            <ChevronRight size={15} />
          </button>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => handleDateChange(todayIsoDate())}
          >
            今天
          </Button>
        </div>
      </header>

      {/* Quick Privacy Status Bar */}
      <div
        className="ambra-timeline-privacy-bar"
        data-testid="timeline-privacy-bar"
      >
        <div className="ambra-timeline-privacy-info">
          <span className={`ambra-status-dot is-${runState}`} />
          <Shield size={14} />
          <strong>{STATE_TEXT[runState]}</strong>
          {status?.activeApp && (
            <span className="ambra-muted-copy">· 当前窗口：{status.activeApp}</span>
          )}
          {status?.storageMode && (
            <span className="ambra-chip">{status.storageMode}</span>
          )}
        </div>
        <div className="ambra-timeline-privacy-actions">
          {status?.enabled && runState !== "paused" && (
            <Button
              size="sm"
              variant="ghost"
              icon={<PauseCircle size={13} />}
              onClick={() => void handleQuickPause()}
            >
              暂停 30 分钟
            </Button>
          )}
          {onOpenSettings && (
            <Button
              size="sm"
              variant="ghost"
              icon={<Settings size={13} />}
              onClick={onOpenSettings}
            >
              隐私与预算设置
            </Button>
          )}
        </div>
      </div>

      {error && (
        <div className="ambra-inline-error ambra-memory-error" role="alert">
          <span>{error}</span>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="关闭错误提示"
            onClick={clearError}
          >
            ×
          </button>
        </div>
      )}

      {/* Activity Blocks List */}
      <section className="ambra-timeline-list" aria-label="活动时间块列表">
        {loading && blocks.length === 0 ? (
          <GlassCard padding="md">
            <p className="ambra-muted-copy">正在加载 {timelineDate} 的活动时间轴...</p>
          </GlassCard>
        ) : blocks.length === 0 ? (
          <GlassCard padding="md" className="ambra-timeline-empty" data-testid="timeline-empty">
            <p className="ambra-muted-copy">
              {timelineDate} 暂无屏幕活动记录。开启屏幕感知并持续专注后，每 15 分钟会自动聚合成一条活动块。
            </p>
          </GlassCard>
        ) : (
          blocks.map((block) => {
            const score = clampScore(block.focusScore);
            const isVlm = block.analysisMode === "vlm-grid";
            return (
              <GlassCard
                key={block.id}
                padding="md"
                className="ambra-timeline-card"
                data-testid={`timeline-block-${block.id}`}
              >
                <div className="ambra-timeline-card-top">
                  <div className="ambra-timeline-badges">
                    <span className="ambra-timeline-time">
                      <Clock size={13} />
                      <span>
                        {formatTimeHm(block.startAt)} - {formatTimeHm(block.endAt)}
                      </span>
                      <span className="ambra-muted-copy">
                        （{formatDuration(block.durationSec)}）
                      </span>
                    </span>
                    <span className="ambra-chip">{block.category}</span>
                    <span
                      className={`ambra-mode-badge ${isVlm ? "is-vlm" : "is-l0"}`}
                      data-testid={`analysis-mode-${block.id}`}
                    >
                      <Sparkles size={11} />
                      <span>{analysisModeLabel(block.analysisMode)}</span>
                    </span>
                    {block.mergedBatches > 1 && (
                      <span
                        className="ambra-merged-badge"
                        data-testid={`merged-batches-${block.id}`}
                      >
                        <Layers size={11} />
                        <span>合并 {block.mergedBatches} 批</span>
                      </span>
                    )}
                  </div>

                  <button
                    type="button"
                    className="ambra-icon-btn"
                    aria-label={`删除活动块 ${block.topic}`}
                    onClick={() => void handleDeleteBlock(block)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>

                <h3 className="ambra-timeline-topic">{block.topic}</h3>
                <p className="ambra-timeline-summary">{block.summary}</p>

                {/* Focus Score Meter */}
                <div className="ambra-focus-meter-row">
                  <span className="ambra-focus-label">专注度 {score}</span>
                  <div
                    className="ambra-focus-meter-track"
                    role="progressbar"
                    aria-label={`专注度 ${block.topic}`}
                    aria-valuenow={score}
                    aria-valuemin={0}
                    aria-valuemax={100}
                  >
                    <div
                      className={`ambra-focus-meter-fill${score >= 75 ? " is-high" : score < 45 ? " is-low" : ""}`}
                      style={{ width: `${score}%` }}
                    />
                  </div>
                </div>

                {/* Stuck Signal Hint Banner */}
                {block.stuckSignal && (
                  <div
                    className="ambra-stuck-banner"
                    data-testid={`stuck-hint-${block.id}`}
                  >
                    <AlertCircle size={14} />
                    <span>
                      {block.stuckHint ||
                        "检测到连续上下文切换或长时间停滞，建议拆解下一步微任务或短暂休息。"}
                    </span>
                  </div>
                )}

                {/* Apps, Keywords & Matched Vault Doc */}
                <div className="ambra-timeline-card-foot">
                  <div className="ambra-timeline-chips">
                    {block.apps.map((app) => (
                      <span key={app} className="ambra-actr-pill">
                        {app}
                      </span>
                    ))}
                    {block.keywords.map((kw) => (
                      <span key={kw} className="ambra-actr-pill is-evolution">
                        #{kw}
                      </span>
                    ))}
                  </div>

                  {block.matchedDocPath && (
                    <button
                      type="button"
                      className="ambra-citation-pill"
                      onClick={() =>
                        void handleOpenMatchedDoc(block.matchedDocPath!)
                      }
                    >
                      <FileText size={12} />
                      <span>{block.matchedDocPath}</span>
                    </button>
                  )}
                </div>
              </GlassCard>
            );
          })
        )}
      </section>

      {/* Daily Evening Diary Draft Generator */}
      <DailyDraftGenerator onOpenNote={onOpenNote} />
    </article>
  );
};
