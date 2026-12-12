import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockInvoke = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

import { computeBubbleDelayMs, useCompanionStore } from "../../stores/companionStore";
import { usePetStore } from "../../stores/petStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { CompanionMemorySettingsPanel } from "../settings/CompanionMemorySettingsPanel";
import { BubbleStream } from "./BubbleStream";
import { ModeSwitcher } from "./ModeSwitcher";
import { extractStreamingBubbles } from "./streamingBubbles";

describe("Companion P0-P2 upgrades: streamingBubbles, cadence, stage/guardrail, pet sync & profile", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    window.localStorage.clear();
    useCompanionStore.getState().reset();
    usePetStore.getState().reset();
    useSettingsStore.getState().reset();
  });

  it("extractStreamingBubbles hides raw JSON metadata and streams live bubbles cleanly", () => {
    expect(extractStreamingBubbles("")).toEqual({
      bubbles: [],
      isJsonPayload: false,
      hasStartedBubbles: false,
    });

    // While innerThought is streaming, raw JSON is hidden
    const partialThought = extractStreamingBubbles(
      '{"innerThought":"先看看用户状态","moodShift":{"deltaValence":0.1',
    );
    expect(partialThought.isJsonPayload).toBe(true);
    expect(partialThought.hasStartedBubbles).toBe(false);
    expect(partialThought.bubbles).toEqual([]);

    // Once bubbles array starts, extracts completed and in-progress bubbles with escapes
    const streaming = extractStreamingBubbles(
      '```json\n{"innerThought":"ok","bubbles":["第一句：\\n\\t\\"你好\\" \\u4f60","正在打字中的第二句',
    );
    expect(streaming.isJsonPayload).toBe(true);
    expect(streaming.hasStartedBubbles).toBe(true);
    expect(streaming.bubbles).toEqual(['第一句：\n\t"你好" 你', "正在打字中的第二句"]);

    // Plain text fallback passes through cleanly
    const plain = extractStreamingBubbles("这是一段普通流式回复");
    expect(plain.isJsonPayload).toBe(false);
    expect(plain.bubbles).toEqual(["这是一段普通流式回复"]);

    // BubbleStream renders extracted live bubbles instead of raw JSON
    render(
      <BubbleStream
        messages={[]}
        activeTurnId="t_stream"
        turnPhase="reply"
        streamingDeltas={[
          { text: '{"innerThought":"hidden","bubbles":["实时气泡内容' },
        ]}
      />,
    );
    expect(screen.getByTestId("streaming-live-bubbles")).toHaveTextContent(
      "实时气泡内容",
    );
    expect(screen.getByTestId("streaming-live-bubbles")).not.toHaveTextContent(
      "innerThought",
    );
  });

  it("scales bubble cadence by relation mode and valence", () => {
    const sample = "今天我们先把最核心的一个模块跑通，然后再考虑扩展。";
    const twinDelay = computeBubbleDelayMs(sample, "twin", 0.2);
    const compDelay = computeBubbleDelayMs(sample, "companion", 0.2);
    const intimateDelay = computeBubbleDelayMs(sample, "intimate", 0.2);
    const lowMoodDelay = computeBubbleDelayMs(sample, "companion", -0.5);

    expect(twinDelay).toBeLessThan(compDelay);
    expect(compDelay).toBeLessThan(intimateDelay);
    expect(lowMoodDelay).toBeGreaterThan(compDelay);
  });

  it("displays relationship stage badge and dismissible Intimate boundary notice in ModeSwitcher", () => {
    render(
      <ModeSwitcher
        companionState={{
          relationMode: "intimate",
          moodValence: 0.4,
          moodArousal: 0.3,
          moodLabel: "温柔亲近",
          moodReason: "聊天愉快",
          todayProactiveCount: 0,
          familiarityScore: 55,
          trustScore: 50,
          petAffinity: 28,
          relationshipStage: "默契",
          updatedAt: "2026-12-13T00:00:00Z",
        }}
      />,
    );

    expect(screen.getByTestId("relationship-stage-badge")).toHaveTextContent("默契");
    expect(screen.getByTestId("intimate-boundary-notice")).toBeVisible();
    fireEvent.click(screen.getByText("已知晓"));
    expect(screen.queryByTestId("intimate-boundary-notice")).toBeNull();
  });

  it("syncs pet interactions and backend affinity + edits relationship profile in settings", async () => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "companion_record_pet_interaction") {
        return { relationMode: "twin", moodValence: 0.2, moodArousal: 0.3, moodLabel: "calm", moodReason: "", todayProactiveCount: 0, petAffinity: 20, updatedAt: "2026-12-13T00:00:00Z" };
      }
      if (cmd === "companion_get_relationship_profile") {
        return {
          userNickname: "小黄",
          companionName: "阿珀",
          sharedInsideJokes: "不熬夜",
          anniversaries: "12月12日",
          intimateBoundaryAck: true,
        };
      }
      if (cmd === "settings_get" || cmd === "settings_update") {
        return {
          vaultPath: "D:/Vault",
          recentVaults: [],
          theme: "light",
          language: "zh-CN",
          onboardingCompleted: true,
          launchOnStartup: false,
          minimizeToTrayOnClose: true,
          globalCaptureShortcut: "Ctrl+Shift+Space",
          aiSlots: {
            chat: { provider: "disabled", baseUrl: "", model: "", enabled: false },
            background: { provider: "disabled", baseUrl: "", model: "", enabled: false },
            vision: { provider: "disabled", baseUrl: "", model: "", enabled: false },
            embedding: { provider: "disabled", baseUrl: "", model: "", enabled: false },
          },
          companion: {
            relationMode: "twin",
            inputDebounceMs: 1500,
            quietHoursStart: "23:30",
            quietHoursEnd: "08:00",
            proactiveCooldownMinutes: 240,
            proactiveDailyLimit: 2,
            proactiveNotificationsEnabled: true,
            nightRuminationHour: 23,
          },
          screenSense: {
            enabled: false,
            consentVersion: null,
            storageMode: "burn-after-analysis",
            ringMaxMb: 300,
            retentionHours: 48,
            pollIntervalSec: 4,
            afkThresholdSec: 120,
            batchIntervalMin: 15,
            dailyVlmBudget: 40,
            processBlacklist: [],
            titleBlacklistRegex: [],
          },
          budgets: { dailyProactiveLimit: 6, dailyRuminationLimit: 4, dailyEmbeddingLimit: 5000 },
          browserBridge: { enabled: true, port: 27183 },
          memory: { selfOverviewExportEnabled: false, selfOverviewPath: "Ambra/Self-Overview.md" },
        };
      }
      if (cmd === "companion_save_relationship_profile") {
        return {
          userNickname: "队长",
          companionName: "琥珀",
          sharedInsideJokes: "准点下班",
          anniversaries: "12月12日",
          intimateBoundaryAck: true,
        };
      }
      return null;
    });

    usePetStore.getState().syncAffinityFromBackend(32);
    expect(usePetStore.getState().affinity).toBe(32);
    usePetStore.getState().patHead();
    expect(mockInvoke).toHaveBeenCalledWith("companion_record_pet_interaction", { kind: "pat" });

    render(<CompanionMemorySettingsPanel />);
    await waitFor(() =>
      expect(screen.getByLabelText("你的称呼")).toHaveValue("小黄"),
    );

    fireEvent.change(screen.getByLabelText("你的称呼"), { target: { value: "队长" } });
    fireEvent.change(screen.getByLabelText("TA 的昵称"), { target: { value: "琥珀" } });
    fireEvent.change(screen.getByLabelText("共同梗与小习惯"), { target: { value: "准点下班" } });
    fireEvent.change(screen.getByLabelText("重要纪念日与约定"), { target: { value: "12月12日" } });
    fireEvent.click(screen.getByText("保存陪伴与记忆设置"));

    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith(
        "companion_save_relationship_profile",
        expect.objectContaining({
          profile: expect.objectContaining({
            userNickname: "队长",
            companionName: "琥珀",
          }),
        }),
      ),
    );
  });
});
