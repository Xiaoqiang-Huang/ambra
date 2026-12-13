import { expect, test, type Page } from "@playwright/test";

interface MockSetupOptions {
  onboardingCompleted?: boolean;
  vaultPath?: string | null;
}

async function installTauriMock(page: Page, options: MockSetupOptions = {}) {
  await page.addInitScript((opts: MockSetupOptions) => {
    const callbacks = new Map<number, (data: unknown) => void>();
    const listeners = new Map<string, number[]>();
    let nextCbId = 1;

    function registerCallback(
      cb: (data: unknown) => void,
      once = false,
    ): number {
      const id = nextCbId++;
      callbacks.set(id, (data: unknown) => {
        if (once) callbacks.delete(id);
        cb(data);
      });
      return id;
    }

    function unregisterCallback(id: number) {
      callbacks.delete(id);
    }

    function runCallback(id: number, data: unknown) {
      const fn = callbacks.get(id);
      if (fn) fn(data);
    }

    function emitMockEvent(eventName: string, payload: unknown) {
      const ids = listeners.get(eventName) ?? [];
      for (const id of [...ids]) {
        runCallback(id, { event: eventName, id, payload });
      }
    }

    const docs: Record<string, string> = {
      "Notes/Roadmap.md":
        "# Roadmap\n\nSee [[TargetNote]] for implementation details.\n",
      "Notes/TargetNote.md":
        "# TargetNote\n\nInitial target body.",
    };
    let customThemes: Array<{
      manifest: {
        schema: number;
        id: string;
        name: string;
        author: string;
        version: string;
        base: "light" | "dark";
        tokens: Record<string, string>;
        background?: { image: string; opacity: number; blur: number; fit: "cover" | "contain" } | null;
        css?: string | null;
      };
      dir: string;
      backgroundPath: string | null;
    }> = [];
    const customThemeCss: Record<string, string> = {};
    const customPets: unknown[] = [];

    let config = {
      vaultPath:
        opts.vaultPath !== undefined ? opts.vaultPath : "D:/AmbraE2EVault",
      recentVaults: ["D:/AmbraE2EVault"],
      theme: "light",
      customThemeId: null as string | null,
      petCharacterId: null as string | null,
      language: "zh-CN",
      onboardingCompleted: opts.onboardingCompleted ?? true,
      lifeInterviewCompleted: false,
      launchOnStartup: false,
      minimizeToTrayOnClose: true,
      globalCaptureShortcut: "Ctrl+Shift+Space",
      aiSlots: {
        chat: {
          provider: "openai",
          baseUrl: "https://api.openai.com/v1",
          model: "gpt-4o-mini",
          enabled: true,
        },
        background: {
          provider: "disabled",
          baseUrl: "",
          model: "",
          enabled: false,
        },
        vision: {
          provider: "ollama",
          baseUrl: "http://127.0.0.1:11434",
          model: "qwen2.5vl:7b",
          enabled: true,
        },
        embedding: {
          provider: "ollama",
          baseUrl: "http://127.0.0.1:11434",
          model: "nomic-embed-text",
          enabled: true,
        },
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
        consentVersion: null as number | null,
        storageMode: "burn-after-analysis",
        ringMaxMb: 300,
        retentionHours: 48,
        pollIntervalSec: 4,
        afkThresholdSec: 120,
        batchIntervalMin: 15,
        dailyVlmBudget: 40,
        processBlacklist: ["1password", "bitwarden"],
        titleBlacklistRegex: ["(?i)(InPrivate|密码)"],
      },
      budgets: {
        dailyProactiveLimit: 6,
        dailyRuminationLimit: 4,
        dailyEmbeddingLimit: 5000,
      },
      browserBridge: { enabled: true, port: 27183 },
      memory: {
        selfOverviewExportEnabled: false,
        selfOverviewPath: "Ambra/Self-Overview.md",
      },
      privacy: {
        enabled: true,
        redactSecrets: true,
        redactPersonal: true,
        imageOcrBlackout: true,
        shapePreserving: true,
        blockPrivateKeys: true,
        customWords: [],
        allowlist: [],
      },
    };

    let screenStatus = {
      enabled: false,
      pausedUntil: null as string | null,
      state: "off",
      activeApp: null as string | null,
      cacheStats: {
        bytesUsed: 0,
        fileCount: 0,
        maxBytes: 20 * 1024 * 1024,
      },
      budget: {
        date: "2026-12-12",
        bucket: "screen_vlm",
        callsUsed: 0,
        limit: 40,
        tokensIn: 0,
        tokensOut: 0,
      },
      storageMode: "burn-after-analysis",
    };

    const memories = [
      {
        id: "pmem_existing_1",
        dimension: "01-profile-relations",
        memoryRole: "self",
        title: "偏爱本地优先工具",
        content: "重视数据所有权，偏好纯本地 Markdown 知识库。",
        horizon: "long-term",
        status: "active",
        confidence: 0.94,
        weight: 0.85,
        salience: 0.78,
        recallCount: 3,
        lastRecalledAt: "2026-12-12T08:00:00Z",
        validAt: "2026-12-01T00:00:00Z",
        invalidAt: null,
        createdAt: "2026-12-01T00:00:00Z",
        expiredAt: null,
        evolutionPrevId: null,
        evolutionReason: null,
        sceneId: null,
        sourceRefs: ["Notes/Roadmap.md"],
        tags: ["local-first"],
        updatedAt: "2026-12-12T08:00:00Z",
      },
    ];

    const candidates = [
      {
        id: "cand_e2e_1",
        dimension: "03-principles-lessons",
        memoryRole: "self",
        title: "先写设计文档再编码",
        content: "复杂模块先梳理契约与边界，再进入并发实现。",
        horizon: "long-term",
        confidence: 0.78,
        salience: 0.82,
        sourceRefs: ["Notes/Roadmap.md"],
        status: "pending",
        promotedMemoryId: null as string | null,
        createdAt: "2026-12-12T09:00:00Z",
        updatedAt: "2026-12-12T09:00:00Z",
      },
    ];

    const sessions = [
      {
        id: "sess_e2e_1",
        title: "日常对话",
        mode: "companion",
        createdAt: "2026-12-12T08:00:00Z",
        updatedAt: "2026-12-12T08:00:00Z",
      },
    ];

    const messagesBySession: Record<string, unknown[]> = {
      sess_e2e_1: [],
    };

    const companionState = {
      relationMode: "twin",
      moodValence: 0.15,
      moodArousal: 0.25,
      moodLabel: "平静清醒",
      moodReason: "baseline",
      lastUserInteractionAt: "2026-12-12T08:00:00Z",
      lastProactiveAt: null,
      todayProactiveCount: 0,
      updatedAt: "2026-12-12T08:00:00Z",
    };

    const ipcCalls: Array<{ cmd: string; args: Record<string, unknown> }> = [];
    (window as unknown as { __AMBRA_IPC_CALLS__: typeof ipcCalls }).__AMBRA_IPC_CALLS__ =
      ipcCalls;

    function buildTree() {
      const rootChildren: Array<{
        name: string;
        path: string;
        isDir: boolean;
        children?: Array<{ name: string; path: string; isDir: boolean }>;
      }> = [];
      const folders = new Map<
        string,
        Array<{ name: string; path: string; isDir: boolean }>
      >();
      for (const path of Object.keys(docs).sort()) {
        const parts = path.split("/");
        if (parts.length === 1) {
          rootChildren.push({ name: parts[0], path, isDir: false });
        } else {
          const dir = parts[0];
          const arr = folders.get(dir) ?? [];
          arr.push({ name: parts.slice(1).join("/"), path, isDir: false });
          folders.set(dir, arr);
        }
      }
      for (const [dir, children] of folders.entries()) {
        rootChildren.push({ name: dir, path: dir, isDir: true, children });
      }
      return rootChildren;
    }

    function readDocDetail(path: string) {
      const content = docs[path] ?? "";
      const stem = (path.split("/").pop() ?? path).replace(/\.md$/i, "");
      const backlinks: Array<{
        sourcePath: string;
        sourceTitle: string;
        targetRaw: string;
        alias?: string | null;
      }> = [];
      for (const [otherPath, otherContent] of Object.entries(docs)) {
        if (otherPath !== path && otherContent.includes(`[[${stem}]]`)) {
          backlinks.push({
            sourcePath: otherPath,
            sourceTitle: (otherPath.split("/").pop() ?? otherPath).replace(
              /\.md$/i,
              "",
            ),
            targetRaw: stem,
          });
        }
      }
      return {
        path,
        title: stem,
        content,
        frontmatter: {},
        tags: [],
        aiExcluded: false,
        wordCount: content.length,
        mtimeMs: Date.now(),
        backlinks,
        outlinks: [],
      };
    }

    let chatTurnSeq = 0;

    async function invoke(cmd: string, args: Record<string, unknown> = {}) {
      ipcCalls.push({ cmd, args });

      if (cmd === "plugin:event|listen") {
        const eventName = String(args.event ?? "");
        const handlerId = Number(args.handler ?? 0);
        const arr = listeners.get(eventName) ?? [];
        arr.push(handlerId);
        listeners.set(eventName, arr);
        return handlerId;
      }
      if (cmd === "plugin:event|unlisten") {
        const eventName = String(args.event ?? "");
        const eventId = Number(args.eventId ?? 0);
        const arr = listeners.get(eventName) ?? [];
        listeners.set(
          eventName,
          arr.filter((id) => id !== eventId),
        );
        return null;
      }
      if (cmd === "plugin:event|emit") {
        emitMockEvent(String(args.event ?? ""), args.payload);
        return null;
      }

      switch (cmd) {
        case "settings_get":
          return config;
        case "settings_update": {
          const patch = (args.patch ?? {}) as Record<string, unknown>;
          if (
            patch.screenSense &&
            typeof patch.screenSense === "object" &&
            (patch.screenSense as Record<string, unknown>).enabled === true &&
            !config.screenSense.consentVersion
          ) {
            throw {
              code: "ScreenSenseConsentRequired",
              message: "Screen sense requires explicit user consent",
            };
          }
          config = {
            ...config,
            ...patch,
            companion: {
              ...config.companion,
              ...((patch.companion as object | undefined) ?? {}),
            },
            screenSense: {
              ...config.screenSense,
              ...((patch.screenSense as object | undefined) ?? {}),
            },
            browserBridge: {
              ...config.browserBridge,
              ...((patch.browserBridge as object | undefined) ?? {}),
            },
            privacy: {
              ...config.privacy,
              ...((patch.privacy as object | undefined) ?? {}),
            },
          };
          return config;
        }
        case "privacy_get_audit_log":
          return [
            {
              timestamp: "2026-12-13T03:10:00Z",
              slot: "chat",
              provider: "openai",
              maskedCount: 2,
              imageBlackoutBoxes: 1,
              blocked: false,
              kinds: { PHONE: 1, API_KEY: 1 },
              hints: ["PHONE(11)", "API_KEY(32)"],
            },
          ];
        case "privacy_clear_audit_log":
          return null;
        case "privacy_test_redaction": {
          const text = String(args.text ?? "");
          return {
            masked: text
              .replace(/13812345678/g, "{{PHONE_e2e00001}}")
              .replace(/sk-proj-[A-Za-z0-9]+/g, "{{API_KEY_e2e00002}}"),
            hits: [
              {
                kind: "PHONE",
                placeholder: "{{PHONE_e2e00001}}",
                action: "mask",
                hint: "PHONE(11)",
                charLen: 11,
              },
              {
                kind: "API_KEY",
                placeholder: "{{API_KEY_e2e00002}}",
                action: "mask",
                hint: "API_KEY(32)",
                charLen: 32,
              },
            ],
            blocked: false,
            blockReason: null,
          };
        }
        case "onboarding_save_life_interview": {
          const payload = (args.payload ?? {}) as Record<string, unknown>;
          const nickname = String(payload.nickname ?? "").trim();
          const goalDetail = String(payload.goalDetail ?? "").trim();
          const newId = `pmem_interview_${memories.length + 1}`;
          memories.unshift({
            id: newId,
            dimension: "01-profile-relations",
            memoryRole: "self",
            title: "个人身份与当下人生阶段",
            content: `希望被称呼为：${nickname || "朋友"}；近期主线：${goalDetail || "持续成长"}`,
            horizon: "long-term",
            status: "active",
            confidence: 0.98,
            weight: 0.95,
            salience: 0.9,
            recallCount: 0,
            lastRecalledAt: null,
            validAt: "2026-12-13T03:15:00Z",
            invalidAt: null,
            createdAt: "2026-12-13T03:15:00Z",
            expiredAt: null,
            evolutionPrevId: null,
            evolutionReason: null,
            sceneId: null,
            sourceRefs: ["onboarding:life-interview"],
            tags: ["life-interview"],
            updatedAt: "2026-12-13T03:15:00Z",
          });
          config = { ...config, lifeInterviewCompleted: true };
          return {
            savedMemories: 1,
            updatedCoreBlocks: 3,
            openLoopCreated: true,
            savedIds: [newId],
          };
        }
        case "ai_has_secret":
          return false;
        case "bridge_get_connection_info":
          return {
            running: config.browserBridge.enabled,
            endpoint: `http://127.0.0.1:${config.browserBridge.port}`,
            token: "ambra_e2e_bridge_token_1234567890",
          };
        case "bridge_regenerate_token":
          return {
            endpoint: `http://127.0.0.1:${config.browserBridge.port}`,
            token: "ambra_e2e_bridge_token_rotated999",
          };
        case "vault_open_or_create": {
          const path = String(args.path ?? "D:/AmbraE2EVault");
          config = { ...config, vaultPath: path };
          return {
            vaultId: "vault_e2e_1",
            rootPath: path,
            name: path.split(/[/\\]/).pop() || "AmbraE2EVault",
            docCount: Object.keys(docs).length,
          };
        }
        case "vault_get_tree":
          return buildTree();
        case "vault_read_doc":
          return readDocDetail(String(args.path ?? ""));
        case "vault_get_graph": {
          const nodes = Object.keys(docs)
            .sort()
            .map((p) => ({
              id: p,
              label: (p.split("/").pop() ?? p).replace(/\.md$/i, ""),
              degree: 1,
            }));
          const edges = [
            {
              source: "Notes/Roadmap.md",
              target: docs["Notes/RenamedTarget.md"]
                ? "Notes/RenamedTarget.md"
                : "Notes/TargetNote.md",
              resolved: true,
            },
          ];
          return { nodes, edges };
        }
        case "editor_set_active_doc":
          return null;
        case "vault_write_doc": {
          const path = String(args.path ?? "");
          const content = String(args.content ?? "");
          docs[path] = content;
          return {
            path,
            contentHash: `hash_${content.length}`,
            wordCount: content.length,
            mtimeMs: Date.now(),
          };
        }
        case "vault_create_doc": {
          const path = String(args.path ?? "");
          const content = String(args.initialContent ?? "");
          docs[path] = content;
          return {
            path,
            contentHash: `hash_${content.length}`,
            wordCount: content.length,
            mtimeMs: Date.now(),
          };
        }
        case "vault_rename_doc": {
          const oldPath = String(args.oldPath ?? "");
          const newPath = String(args.newPath ?? "");
          const updateBacklinks = Boolean(args.updateBacklinks ?? true);
          const content = docs[oldPath] ?? "";
          delete docs[oldPath];
          docs[newPath] = content;
          const oldStem = (oldPath.split("/").pop() ?? oldPath).replace(
            /\.md$/i,
            "",
          );
          const newStem = (newPath.split("/").pop() ?? newPath).replace(
            /\.md$/i,
            "",
          );
          const updatedFiles: string[] = [];
          let updatedLinkCount = 0;
          if (updateBacklinks) {
            for (const [p, body] of Object.entries(docs)) {
              if (body.includes(`[[${oldStem}]]`)) {
                docs[p] = body.replaceAll(`[[${oldStem}]]`, `[[${newStem}]]`);
                updatedFiles.push(p);
                updatedLinkCount += 1;
              }
            }
          }
          return {
            oldPath,
            newPath,
            updatedFiles,
            updatedLinkCount,
          };
        }
        case "memory_list":
          return memories;
        case "memory_list_candidates":
          return candidates.filter((c) => c.status === "pending");
        case "memory_promote_candidate": {
          const id = String(args.id ?? "");
          const edits = (args.edits ?? {}) as Record<string, unknown>;
          const cand = candidates.find((c) => c.id === id);
          if (!cand) throw { code: "Validation", message: "Not found" };
          cand.status = "promoted";
          const promoted = {
            id: `pmem_from_${id}`,
            dimension: String(edits.dimension ?? cand.dimension),
            memoryRole: String(edits.memoryRole ?? cand.memoryRole),
            title: String(edits.title ?? cand.title),
            content: String(edits.content ?? cand.content),
            horizon: String(edits.horizon ?? cand.horizon),
            status: "active",
            confidence: 0.9,
            weight: 0.88,
            salience: cand.salience,
            recallCount: 0,
            lastRecalledAt: null,
            validAt: "2026-12-12T09:05:00Z",
            invalidAt: null,
            createdAt: "2026-12-12T09:05:00Z",
            expiredAt: null,
            evolutionPrevId: null,
            evolutionReason: null,
            sceneId: null,
            sourceRefs: cand.sourceRefs,
            tags: [],
            updatedAt: "2026-12-12T09:05:00Z",
          };
          memories.unshift(promoted as (typeof memories)[number]);
          cand.promotedMemoryId = promoted.id;
          return promoted;
        }
        case "memory_get_mental_model":
          return {
            blocks: [],
            markdown: "# Mental Model",
            updatedAt: "2026-12-12T08:00:00Z",
          };
        case "chat_list_sessions":
          return sessions;
        case "chat_get_messages":
          return messagesBySession[String(args.sessionId ?? "")] ?? [];
        case "companion_get_state":
          return companionState;
        case "companion_list_open_loops":
          return [];
        case "chat_cancel_turn":
          return null;
        case "chat_send_message": {
          chatTurnSeq += 1;
          const turnId = `turn_e2e_${chatTurnSeq}`;
          const sessionId = String(args.sessionId ?? "sess_e2e_1");
          const currentSeq = chatTurnSeq;

          setTimeout(() => {
            if (currentSeq === 1) {
              emitMockEvent("chat:turn-complete", {
                turnId,
                sessionId,
                innerThought: "先分三段气泡输出，测试用户中途插话打断。",
                bubbles: [
                  "第一句气泡：我先帮你整理核心方向。",
                  "第二句未读气泡：这一句会在稍后发出。",
                  "第三句未读气泡：这一句也会保留进上下文。",
                ],
                moodLabel: "专注倾听",
                moodValence: 0.25,
                moodArousal: 0.4,
                citations: [],
                newOpenLoops: [],
                usedFastPath: true,
              });
            } else {
              const unread = Array.isArray(args.interruptedUnreadBubbles)
                ? (args.interruptedUnreadBubbles as string[])
                : [];
              emitMockEvent("chat:turn-complete", {
                turnId,
                sessionId,
                innerThought: null,
                bubbles: [
                  `收到你的补充，已衔接未读气泡（${unread.length} 条）。`,
                ],
                moodLabel: "敏锐回应",
                moodValence: 0.3,
                moodArousal: 0.45,
                citations: [],
                newOpenLoops: [],
                usedFastPath: true,
              });
            }
          }, 40);

          return { turnId };
        }
        case "screen_get_status":
          return screenStatus;
        case "screen_enable_with_consent": {
          const version = Number(args.consentVersion ?? 1);
          config = {
            ...config,
            screenSense: {
              ...config.screenSense,
              enabled: true,
              consentVersion: version,
            },
          };
          screenStatus = {
            ...screenStatus,
            enabled: true,
            state: "active",
            activeApp: "msedge.exe",
          };
          emitMockEvent("screen:status-changed", screenStatus);
          return screenStatus;
        }
        case "screen_disable": {
          config = {
            ...config,
            screenSense: { ...config.screenSense, enabled: false },
          };
          screenStatus = {
            ...screenStatus,
            enabled: false,
            state: "off",
            activeApp: null,
          };
          emitMockEvent("screen:status-changed", screenStatus);
          return screenStatus;
        }
        case "theme_list":
          return customThemes;
        case "theme_save": {
          const manifest = args.manifest as {
            schema: number;
            id: string;
            name: string;
            author: string;
            version: string;
            base: "light" | "dark";
            tokens: Record<string, string>;
            background?: { image: string; opacity: number; blur: number; fit: "cover" | "contain" } | null;
            css?: string | null;
          };
          const id = manifest.id || "my-custom-theme";
          const pack = {
            manifest: { ...manifest, id },
            dir: `D:/AmbraAppData/themes/${id}`,
            backgroundPath: null,
          };
          customThemes = [...customThemes.filter((t) => t.manifest.id !== id), pack];
          customThemeCss[id] = String(args.css ?? "");
          return pack;
        }
        case "theme_read_css":
          return customThemeCss[String(args.id ?? "")] ?? "";
        case "theme_delete": {
          const id = String(args.id ?? "");
          customThemes = customThemes.filter((t) => t.manifest.id !== id);
          return true;
        }
        case "pet_list":
          return customPets;
        case "pet_apply": {
          config = { ...config, petCharacterId: (args.id as string | null) ?? null };
          emitMockEvent("pet:character-changed", { id: config.petCharacterId });
          return config;
        }
        default:
          return null;
      }
    }

    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ =
      {
        invoke,
        transformCallback: registerCallback,
        unregisterCallback,
        runCallback,
        callbacks,
      };
    (
      window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }
    ).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, id: number) =>
        unregisterCallback(id),
    };
  }, options);
}

test.describe("Ambra Desktop UI E2E", () => {
  test("1. Onboarding -> Vault -> CM6 Live Preview & Wikilink Rename", async ({
    page,
  }) => {
    await installTauriMock(page, {
      onboardingCompleted: false,
      vaultPath: null,
    });

    await page.goto("/");

    // Step 1: Vault
    await expect(page.getByTestId("onboarding-wizard")).toBeVisible();
    await page.getByLabel("Vault 路径").fill("D:/AmbraE2EVault");
    await page.getByRole("button", { name: "打开并继续" }).click();

    // Step 2: AI Mode -> Skip
    await expect(page.getByTestId("onboarding-step-2")).toBeVisible();
    await page.getByText("暂不配置（仅本地笔记）").click();
    await page.getByRole("button", { name: "下一步" }).click();

    // Step 3: Companion & Privacy baseline (Cloud Redaction ON, Screen Sense OFF)
    await expect(page.getByTestId("cloud-redaction-default-notice")).toBeVisible();
    await expect(page.getByTestId("screen-sense-default-notice")).toBeVisible();
    await page.getByRole("button", { name: "进入 Ambra 工作台" }).click();

    await expect(page.getByTestId("ambra-workbench")).toBeVisible();

    // Open Notes/TargetNote.md from FileTree
    const targetRow = page.locator('button[title="Notes/TargetNote.md"]');
    await expect(targetRow).toBeVisible();
    await targetRow.click();

    const editor = page.getByTestId("ambra-markdown-editor");
    await expect(editor).toHaveAttribute(
      "data-doc-path",
      "Notes/TargetNote.md",
    );
    await expect(editor).toHaveAttribute("data-view-mode", "live-preview");

    // Verify Live Preview renders heading & body while keeping raw markdown intact
    const cmContent = page.locator(".cm-content");
    await expect(cmContent).toContainText("TargetNote");
    await expect(cmContent).toContainText("Initial target body.");

    // Move cursor to line 3 and append raw markdown bold syntax
    await page.locator(".cm-line").last().click();
    await page.keyboard.press("End");
    await page.keyboard.type(" **vivid**");

    // Switch to Source mode to verify raw Markdown text was never mutated by Live Preview
    await page.getByRole("button", { name: "源码" }).click();
    await expect(editor).toHaveAttribute("data-view-mode", "source");
    await expect(cmContent).toContainText("# TargetNote");
    await expect(cmContent).toContainText("Initial target body. **vivid**");

    // Switch back to Live Preview and save
    await page.getByRole("button", { name: "实时预览" }).click();
    await page.getByRole("button", { name: "保存", exact: true }).click();

    await expect
      .poll(async () => {
        return page.evaluate(() => {
          const calls = (
            window as unknown as {
              __AMBRA_IPC_CALLS__: Array<{
                cmd: string;
                args: Record<string, unknown>;
              }>;
            }
          ).__AMBRA_IPC_CALLS__;
          return calls.find((c) => c.cmd === "vault_write_doc")?.args?.content;
        });
      })
      .toBe("# TargetNote\n\nInitial target body. **vivid**");

    // Rename TargetNote.md -> RenamedTarget.md and verify UI & backlinks update
    await page.getByRole("button", { name: "重命名 TargetNote.md" }).click();
    await page.getByLabel("重命名新路径").fill("Notes/RenamedTarget.md");
    await page.getByRole("button", { name: "确认重命名" }).click();

    await expect(
      page.locator('button.ambra-tree-row[title="Notes/RenamedTarget.md"]'),
    ).toBeVisible();
    await expect(
      page.locator('button.ambra-doc-tab-btn[title="Notes/RenamedTarget.md"]'),
    ).toBeVisible();
    await expect(editor).toHaveAttribute(
      "data-doc-path",
      "Notes/RenamedTarget.md",
    );

    // Open Roadmap.md and verify [[TargetNote]] was rewritten to [[RenamedTarget]]
    await page.locator('button[title="Notes/Roadmap.md"]').click();
    await expect(cmContent).toContainText("RenamedTarget");
  });

  test("2. Memory Atlas & L2 Candidate Review", async ({ page }) => {
    await installTauriMock(page, { onboardingCompleted: true });
    await page.goto("/");

    // Left Wing pending badge should appear immediately on launch without clicking Memory tab
    await expect(page.getByTestId("memory-pending-badge")).toHaveText("1");

    await page.getByRole("button", { name: /五维记忆/ }).click();
    await expect(page.getByTestId("memory-atlas")).toBeVisible();
    await expect(page.getByTestId("memory-card-pmem_existing_1")).toBeVisible();

    // Switch to L2 Candidate Review tab and approve candidate
    const candidateTab = page.getByRole("tab", { name: /L2 候选审核 \(1\)/ });
    await expect(candidateTab).toBeVisible();
    await candidateTab.click();

    await expect(page.getByTestId("candidate-card-cand_e2e_1")).toBeVisible();
    await page.getByRole("button", { name: "确认沉淀" }).click();

    await expect(
      page.getByRole("tab", { name: /L2 候选审核 \(0\)/ }),
    ).toBeVisible();

    // Switch back to Memory Atlas and verify promoted item is present
    await page.getByRole("tab", { name: "五维记忆图谱" }).click();
    await expect(
      page.getByTestId("memory-card-pmem_from_cand_e2e_1"),
    ).toBeVisible();
    await expect(
      page.getByTestId("memory-card-pmem_from_cand_e2e_1"),
    ).toContainText("先写设计文档再编码");
  });

  test("3. Companion Bubble Cadence & Interruption captures interruptedUnreadBubbles", async ({
    page,
  }) => {
    await installTauriMock(page, { onboardingCompleted: true });
    await page.goto("/");

    const input = page.getByLabel("向 Ambra 发送消息");
    await input.fill("帮我梳理今天的工作重点");
    await page.getByRole("button", { name: "发送消息" }).click();

    // Wait for BubbleDispatcher to emit the 1st bubble while 2nd & 3rd are still pending
    const liveGroup = page.getByTestId("dispatching-turn-group");
    await expect(liveGroup).toContainText("第一句气泡：我先帮你整理核心方向。", {
      timeout: 5000,
    });

    // Interrupt mid-dispatch with a follow-up message
    await input.fill("等一下，先看最重要的那一项");
    await page.getByRole("button", { name: "发送消息" }).click();

    // Partial message shows interrupted badge
    await expect(
      page.getByText("已打断 · 未读气泡已转入下轮上下文"),
    ).toBeVisible();

    // Verify 2nd chat_send_message carried interruptedUnreadBubbles
    await expect
      .poll(async () => {
        return page.evaluate(() => {
          const calls = (
            window as unknown as {
              __AMBRA_IPC_CALLS__: Array<{
                cmd: string;
                args: Record<string, unknown>;
              }>;
            }
          ).__AMBRA_IPC_CALLS__;
          const sendCalls = calls.filter((c) => c.cmd === "chat_send_message");
          return sendCalls[1]?.args?.interruptedUnreadBubbles ?? null;
        });
      })
      .toEqual([
        "第二句未读气泡：这一句会在稍后发出。",
        "第三句未读气泡：这一句也会保留进上下文。",
      ]);

    await expect(page.getByTestId("bubble-stream")).toContainText(
      "收到你的补充，已衔接未读气泡（2 条）。",
      { timeout: 5000 },
    );
  });

  test("4. Screen Sense Default OFF, Consent Modal & BrowserBridgePanel in Settings", async ({
    page,
  }) => {
    await installTauriMock(page, { onboardingCompleted: true });
    await page.goto("/");

    await page.getByRole("button", { name: "系统设置" }).click();
    await expect(page.getByTestId("settings-workbench")).toBeVisible();

    const toggle = page.getByTestId("screen-sense-toggle");
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await expect(page.getByTestId("screen-sense-state-pill")).toHaveText(
      "已关闭",
    );

    // Toggle ON opens Consent Modal without enabling yet
    await toggle.click();
    await expect(page.getByTestId("screen-consent-modal")).toBeVisible();
    await expect(page.getByTestId("consent-vision-disclosure")).toContainText(
      "本地离线视觉模式 (Ollama)",
    );

    // Confirm Consent Modal
    await page.getByRole("button", { name: "我已了解并同意开启" }).click();
    await expect(page.getByTestId("screen-consent-modal")).toBeHidden();
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await expect(page.getByTestId("screen-sense-state-pill")).toContainText(
      "感知运行中",
    );

    // Verify BrowserBridgePanel is live in Settings
    await expect(page.getByTestId("browser-bridge-panel")).toBeVisible();
    await expect(page.getByTestId("bridge-status-badge")).toHaveText("运行中");
    await expect(page.getByTestId("bridge-endpoint-value")).toHaveText(
      "http://127.0.0.1:27183",
    );
  });

  test("5. Custom Theme Designer, Basketball Trainee Desktop Pet & Spacious Editor Format Ribbon", async ({
    page,
  }) => {
    await installTauriMock(page, { onboardingCompleted: true });
    await page.goto("/");

    const workbench = page.getByTestId("ambra-workbench");
    await expect(workbench).toHaveAttribute("data-theme", "light");

    // Open Appearance & Theme settings from the Left Wing palette button and create a custom dark theme
    await page.getByRole("button", { name: "外观与主题" }).click();
    await expect(page.getByTestId("appearance-theme-panel")).toBeVisible();
    await page.getByLabel("主题名称").fill("深海琥珀");
    await page.getByLabel("明暗基底").selectOption("dark");
    await page.getByRole("button", { name: "保存并应用" }).click();
    await expect(workbench).toHaveAttribute("data-theme", "dark");

    // Switch back to Editor and wake up the built-in basketball trainee desktop pet (练习生阿坤)
    await page.getByRole("button", { name: "工作台笔记" }).click();
    await page.getByRole("button", { name: "唤醒桌宠" }).click();
    const pet = page.getByTestId("desktop-pet-widget");
    await expect(pet).toBeVisible();
    await page.getByRole("button", { name: "摸头打气" }).click();
    await expect(page.getByTestId("ambra-builtin-avatar")).toHaveAttribute(
      "data-emotion",
      "happy",
    );
    await expect(page.getByTestId("mascot-basketball")).toHaveAttribute(
      "data-anim",
      "is-spin",
    );

    // Minimize pet back to badge, then open a note and verify spacious wide measure & format ribbon
    await page.getByRole("button", { name: "最小化桌宠" }).click();
    await expect(page.getByTestId("desktop-pet-minimized")).toBeVisible();

    await page.locator('button[title="Notes/TargetNote.md"]').click();
    const editor = page.getByTestId("ambra-markdown-editor");
    await expect(editor).toHaveAttribute("data-measure", "wide");
    await expect(page.getByTestId("markdown-format-ribbon")).toBeVisible();
  });

  test("6. Default-ON Cloud Privacy Shield & AskUserQuestion Life Interview -> 5D Memory", async ({
    page,
  }) => {
    await installTauriMock(page, {
      onboardingCompleted: false,
      vaultPath: null,
    });
    await page.goto("/");

    // Walk Step 1 -> Step 2 -> Step 3 -> Step 4 Life Interview
    await page.getByLabel("Vault 路径").fill("D:/AmbraE2EVault");
    await page.getByRole("button", { name: "打开并继续" }).click();
    await page.getByText("暂不配置（仅本地笔记）").click();
    await page.getByRole("button", { name: "下一步" }).click();
    await expect(page.getByTestId("cloud-redaction-default-notice")).toBeVisible();
    await page.getByRole("button", { name: /开始人生初遇深访/ }).click();

    await expect(page.getByTestId("life-interview-panel")).toBeVisible();
    await page.getByLabel("希望琥珀怎么称呼你").fill("小强");
    await page.getByRole("radio", { name: /独立开发/ }).click();
    // Jump directly to Q3 via pill and fill goal, then jump to Q8 and save
    await page.getByRole("tab", { name: "3", exact: true }).click();
    await page.getByLabel("具体目标说明").fill("打造高隐私桌面伴侣琥珀");
    await page.getByRole("tab", { name: "8", exact: true }).click();
    await page.getByRole("checkbox", { name: /敏感隐私绝不外泄/ }).click();
    await page.getByRole("button", { name: "保存并写入五维记忆" }).click();

    await expect(page.getByTestId("ambra-workbench")).toBeVisible();

    // Open 5D Memory tab and verify interview memory persisted
    await page.getByRole("button", { name: /五维记忆/ }).click();
    await expect(page.getByTestId("memory-atlas")).toContainText(
      "个人身份与当下人生阶段",
    );
    await expect(page.getByTestId("memory-atlas")).toContainText(
      "打造高隐私桌面伴侣琥珀",
    );

    // Open Settings -> Privacy Redaction & OCR Blackout panel (Default ON)
    await page.getByRole("button", { name: /系统设置/ }).click();
    await page.getByRole("tab", { name: "隐私脱敏与桥接" }).click();
    await expect(page.getByTestId("privacy-redaction-panel")).toBeVisible();
    await expect(page.getByTestId("privacy-shield-status-chip")).toContainText(
      "默认开启",
    );
    await expect(
      page.getByLabel("云端截图本地 OCR 像素涂黑"),
    ).toBeChecked();

    // Test live redaction tester
    await page.getByRole("button", { name: "填入示例" }).click();
    await page.getByRole("button", { name: "测试脱敏效果" }).click();
    await expect(page.getByTestId("privacy-test-output")).toContainText(
      "{{PHONE_e2e00001}}",
    );
    await expect(page.getByTestId("privacy-test-output")).toContainText(
      "{{API_KEY_e2e00002}}",
    );
  });
});
