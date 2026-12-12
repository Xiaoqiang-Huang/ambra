import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  MemoryCandidateDto,
  MemoryCandidatesUpdatedEvent,
  MentalModelDto,
  PersonaMemoryDto,
} from "../../lib/types";

const mockInvoke = vi.fn();
const mockListen = vi.fn();
const mockDialogOpen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => mockListen(...args),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => mockDialogOpen(...args),
}));

import { App } from "../../App";
import { ToastContainer, useToastStore } from "../../components";
import { useMemoryStore } from "../../stores/memoryStore";
import { useVaultStore } from "../../stores/vaultStore";
import {
  CandidateReviewQueue,
  EvolutionTimeline,
  LegacyImportModal,
  MemoryAtlas,
  MentalModelPanel,
} from "./index";

function makeMemory(
  id: string,
  overrides: Partial<PersonaMemoryDto> = {},
): PersonaMemoryDto {
  return {
    id,
    dimension: "01-profile-relations",
    memoryRole: "self",
    title: `记忆标题 ${id}`,
    content: `记忆正文内容 ${id}`,
    horizon: "long-term",
    status: "active",
    confidence: 0.92,
    weight: 0.85,
    salience: 0.78,
    recallCount: 4,
    lastRecalledAt: "2026-12-12T04:00:00Z",
    validAt: "2026-12-01T00:00:00Z",
    invalidAt: null,
    createdAt: "2026-12-01T00:00:00Z",
    expiredAt: null,
    evolutionPrevId: null,
    evolutionReason: null,
    sceneId: null,
    sourceRefs: ["日记/2026-12-01.md"],
    tags: ["习惯"],
    fingerprint: `fp-${id}`,
    embeddingStatus: "ready",
    updatedAt: "2026-12-12T04:00:00Z",
    ...overrides,
  };
}

function makeCandidate(
  id: string,
  overrides: Partial<MemoryCandidateDto> = {},
): MemoryCandidateDto {
  return {
    id,
    dimension: "05-psychology-patterns",
    memoryRole: "self",
    title: `候选标题 ${id}`,
    content: `候选内容 ${id}`,
    horizon: "phase",
    confidence: 0.76,
    salience: 0.68,
    sourceRefs: ["日记/2026-12-11.md"],
    suppressionHash: `supp-${id}`,
    status: "pending",
    promotedMemoryId: null,
    createdAt: "2026-12-11T10:00:00Z",
    updatedAt: "2026-12-11T10:00:00Z",
    ...overrides,
  };
}

function makeMentalModel(): MentalModelDto {
  return {
    blocks: [
      {
        slot: "persona_identity",
        content: "坦诚、清醒的数字分身",
        maxChars: 600,
        updatedAt: "2026-12-12T03:00:00Z",
      },
      {
        slot: "user_profile",
        content: "偏好本地优先工具与 Rust/TS 工程化",
        maxChars: 800,
        updatedAt: "2026-12-12T03:00:00Z",
      },
      {
        slot: "active_boundaries",
        content: "绝不替用户做未经确认的不可逆决定",
        maxChars: 600,
        updatedAt: "2026-12-12T03:00:00Z",
      },
      {
        slot: "mental_model_digest",
        content: "本周专注 M2 向量记忆闭环",
        maxChars: 1000,
        updatedAt: "2026-12-12T03:00:00Z",
      },
    ],
    markdown: "# Self-Overview\n\n## Core Blocks\n- 坦诚、清醒的数字分身",
    updatedAt: "2026-12-12T03:00:00Z",
  };
}

describe("useMemoryStore", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockDialogOpen.mockReset();
    useMemoryStore.getState().reset();
    useVaultStore.getState().reset();
    useToastStore.getState().clearToasts();
  });

  it("loads memories with filters, manages candidates, evolution chain, mental model, export, legacy import, and events", async () => {
    const m1 = makeMemory("pmem_1");
    const m2 = makeMemory("pmem_2", {
      dimension: "03-principles-lessons",
      memoryRole: "boundary",
      title: "绝不自动删除 Vault 笔记",
    });
    const c1 = makeCandidate("cand_1");
    const c2 = makeCandidate("cand_2", { status: "promoted" });
    const model = makeMentalModel();
    let candidateListener:
      | ((e: { payload: MemoryCandidatesUpdatedEvent }) => void)
      | null = null;
    const unlistenFn = vi.fn();

    mockListen.mockImplementation(
      async (
        _event: string,
        cb: (e: { payload: MemoryCandidatesUpdatedEvent }) => void,
      ) => {
        candidateListener = cb;
        return unlistenFn;
      },
    );

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "memory_list") return [m1, m2];
      if (cmd === "memory_list_candidates") return [c1, c2];
      if (cmd === "memory_promote_candidate") {
        return makeMemory("pmem_promoted", { title: "编辑后标题" });
      }
      if (cmd === "memory_reject_candidate") return undefined;
      if (cmd === "memory_forget") return undefined;
      if (cmd === "memory_get_evolution_chain") return [m1, m2];
      if (cmd === "memory_get_mental_model") return model;
      if (cmd === "memory_export_overview_md") {
        return { exportedPath: "Ambra/Self-Overview.md" };
      }
      if (cmd === "vault_import_legacy") {
        return { importedDocs: 12, extractedCandidates: 5, skippedCount: 2 };
      }
      if (cmd === "vault_get_tree") return [];
      return null;
    });

    useMemoryStore.getState().setSelectedDimension("03-principles-lessons");
    useMemoryStore.getState().setSelectedStatus("active");
    useMemoryStore.getState().setSelectedRole("boundary");
    useMemoryStore.getState().setSearchQuery("Vault");

    const loaded = await useMemoryStore.getState().loadMemories();
    expect(loaded).toHaveLength(2);
    expect(mockInvoke).toHaveBeenCalledWith("memory_list", {
      dimension: "03-principles-lessons",
      status: "active",
      role: "boundary",
      query: "Vault",
    });

    const candidates = await useMemoryStore.getState().loadCandidates("pending");
    expect(candidates).toHaveLength(2);
    expect(useMemoryStore.getState().pendingCount).toBe(1);

    const promoted = await useMemoryStore
      .getState()
      .promoteCandidate("cand_1", { title: "编辑后标题" });
    expect(promoted?.id).toBe("pmem_promoted");
    expect(mockInvoke).toHaveBeenCalledWith("memory_promote_candidate", {
      id: "cand_1",
      edits: { title: "编辑后标题" },
    });

    // Reject candidate removes it and updates pendingCount
    useMemoryStore.setState({ candidates: [c1], pendingCount: 1 });
    expect(await useMemoryStore.getState().rejectCandidate("cand_1")).toBe(true);
    expect(useMemoryStore.getState().pendingCount).toBe(0);

    // Forget memory updates active list and forgotten list
    useMemoryStore.setState({
      memories: [m1, m2],
      selectedStatus: "all",
    });
    expect(await useMemoryStore.getState().forgetMemory("pmem_1")).toBe(true);
    expect(useMemoryStore.getState().memories.map((m) => m.id)).toEqual([
      "pmem_2",
    ]);

    useMemoryStore.setState({
      memories: [m2],
      selectedStatus: "forgotten",
    });
    expect(await useMemoryStore.getState().forgetMemory("pmem_2")).toBe(true);
    expect(useMemoryStore.getState().memories[0].status).toBe("forgotten");

    const chain = await useMemoryStore.getState().loadEvolutionChain("pmem_2");
    expect(chain).toHaveLength(2);
    useMemoryStore.getState().clearEvolutionChain();
    expect(useMemoryStore.getState().evolutionChain).toEqual([]);

    const mm = await useMemoryStore.getState().loadMentalModel();
    expect(mm?.blocks).toHaveLength(4);

    const exported = await useMemoryStore.getState().exportOverviewMd();
    expect(exported?.exportedPath).toBe("Ambra/Self-Overview.md");

    const imported = await useMemoryStore
      .getState()
      .importLegacyVault("D:/OldLifeOS");
    expect(imported).toEqual({
      importedDocs: 12,
      extractedCandidates: 5,
      skippedCount: 2,
    });

    const stop = await useMemoryStore.getState().subscribeCandidateEvents();
    expect(candidateListener).not.toBeNull();
    candidateListener!({ payload: { pendingCount: 7 } });
    expect(useMemoryStore.getState().pendingCount).toBe(7);
    stop();
    expect(unlistenFn).toHaveBeenCalledTimes(1);
  });

  it("handles IPC errors gracefully across all actions", async () => {
    mockInvoke.mockRejectedValue(new Error("Memory IPC failed"));
    mockListen.mockRejectedValue(new Error("Event bus down"));

    expect(await useMemoryStore.getState().loadMemories()).toEqual([]);
    expect(await useMemoryStore.getState().loadCandidates()).toEqual([]);
    expect(await useMemoryStore.getState().promoteCandidate("x")).toBeNull();
    expect(await useMemoryStore.getState().rejectCandidate("x")).toBe(false);
    expect(await useMemoryStore.getState().forgetMemory("x")).toBe(false);
    expect(await useMemoryStore.getState().loadEvolutionChain("x")).toEqual([]);
    expect(await useMemoryStore.getState().loadMentalModel()).toBeNull();
    expect(await useMemoryStore.getState().exportOverviewMd()).toBeNull();
    expect(await useMemoryStore.getState().importLegacyVault("D:/Bad")).toBeNull();
    expect(useMemoryStore.getState().error).toBe("Memory IPC failed");

    const noop = await useMemoryStore.getState().subscribeCandidateEvents();
    expect(typeof noop).toBe("function");
    noop();

    useMemoryStore.getState().clearError();
    expect(useMemoryStore.getState().error).toBeNull();
  });
});

describe("Memory M2 UI components", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockListen.mockReset();
    mockDialogOpen.mockReset();
    useMemoryStore.getState().reset();
    useVaultStore.getState().reset();
    useToastStore.getState().clearToasts();
  });

  it("MemoryAtlas filters by 5 dimensions, role, status, search, displays boundary pin & ACT-R indicators, and forgets with confirmation", async () => {
    const boundaryMem = makeMemory("mem_boundary", {
      dimension: "03-principles-lessons",
      memoryRole: "boundary",
      title: "不公开隐私日志",
      content: "带有 #绝密 标签的内容绝不上传云端",
      weight: 0.95,
      salience: 0.91,
      recallCount: 12,
      evolutionReason: "从历史教训强化",
    });
    const bondMem = makeMemory("mem_bond", {
      dimension: "01-profile-relations",
      memoryRole: "shared-bond",
      title: "周末复盘约定",
      content: "每周日晚一起做项目总结",
      weight: 0.72,
      salience: 0.66,
      recallCount: 3,
      tags: ["复盘"],
    });
    const promiseMem = makeMemory("mem_promise", {
      dimension: "02-life-episodes",
      memoryRole: "promise",
      title: "年底前完成 Ambra",
      status: "superseded",
    });

    useMemoryStore.setState({
      memories: [bondMem, boundaryMem, promiseMem],
    });
    mockInvoke.mockResolvedValue([bondMem, boundaryMem, promiseMem]);

    const onInspect = vi.fn();
    render(
      <>
        <MemoryAtlas onInspectEvolution={onInspect} />
        <ToastContainer />
      </>,
    );

    // Boundary memory is pinned with role badge + 置顶 indicator + ACT-R metrics
    const boundaryCard = screen.getByTestId("memory-card-mem_boundary");
    expect(within(boundaryCard).getByText("底线红线")).toBeInTheDocument();
    expect(within(boundaryCard).getByText("置顶")).toBeInTheDocument();
    expect(within(boundaryCard).getByText("权重 0.95")).toBeInTheDocument();
    expect(within(boundaryCard).getByText("显著性 0.91")).toBeInTheDocument();
    expect(within(boundaryCard).getByText("召回 12 次")).toBeInTheDocument();
    expect(
      within(boundaryCard).getByText("演化：从历史教训强化"),
    ).toBeInTheDocument();

    // Filter by dimension tab 01
    fireEvent.click(screen.getByRole("tab", { name: "01 档案关系" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_list", {
        dimension: "01-profile-relations",
      });
    });
    expect(screen.getByTestId("memory-card-mem_bond")).toBeInTheDocument();
    expect(
      screen.queryByTestId("memory-card-mem_boundary"),
    ).not.toBeInTheDocument();

    // Back to all dimensions, filter by role and status
    fireEvent.click(screen.getByRole("tab", { name: "全部维度" }));
    fireEvent.change(screen.getByLabelText("按角色筛选"), {
      target: { value: "boundary" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_list", {
        role: "boundary",
      });
    });
    expect(screen.getByTestId("memory-card-mem_boundary")).toBeInTheDocument();
    expect(
      screen.queryByTestId("memory-card-mem_bond"),
    ).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("按角色筛选"), {
      target: { value: "all" },
    });
    fireEvent.change(screen.getByLabelText("按状态筛选"), {
      target: { value: "superseded" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_list", {
        status: "superseded",
      });
    });
    expect(screen.getByTestId("memory-card-mem_promise")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("按状态筛选"), {
      target: { value: "all" },
    });
    fireEvent.change(screen.getByLabelText("搜索人格记忆"), {
      target: { value: "复盘" },
    });
    fireEvent.submit(
      screen.getByLabelText("搜索人格记忆").closest("form")!,
    );
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_list", {
        query: "复盘",
      });
    });
    expect(screen.getByTestId("memory-card-mem_bond")).toBeInTheDocument();
    expect(
      screen.queryByTestId("memory-card-mem_boundary"),
    ).not.toBeInTheDocument();

    // Clear search and inspect evolution chain
    fireEvent.change(screen.getByLabelText("搜索人格记忆"), {
      target: { value: "" },
    });
    fireEvent.click(
      within(screen.getByTestId("memory-card-mem_boundary")).getByRole(
        "button",
        { name: "查看演化链" },
      ),
    );
    expect(onInspect).toHaveBeenCalledWith(boundaryMem);

    // Forget flow: open confirm -> cancel -> reopen -> confirm
    const card = screen.getByTestId("memory-card-mem_boundary");
    fireEvent.click(within(card).getByRole("button", { name: "遗忘" }));
    expect(
      screen.getByTestId("forget-confirm-mem_boundary"),
    ).toBeInTheDocument();
    fireEvent.click(within(card).getByRole("button", { name: "取消" }));
    expect(
      screen.queryByTestId("forget-confirm-mem_boundary"),
    ).not.toBeInTheDocument();

    mockInvoke.mockResolvedValueOnce(undefined);
    fireEvent.click(within(card).getByRole("button", { name: "遗忘" }));
    fireEvent.click(within(card).getByRole("button", { name: "确认遗忘" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_forget", {
        id: "mem_boundary",
      });
    });
    await waitFor(() => {
      expect(
        screen.queryByTestId("memory-card-mem_boundary"),
      ).not.toBeInTheDocument();
    });
  });

  it("CandidateReviewQueue supports inline edits before promote and reject tombstone flow", async () => {
    const c1 = makeCandidate("c1", {
      title: "容易在深夜过度反思",
      content: "连续工作到凌晨容易自我怀疑",
    });
    const c2 = makeCandidate("c2", {
      title: "噪音候选",
      content: "无意义片段",
    });
    const ignoredPromoted = makeCandidate("c3", { status: "promoted" });

    useMemoryStore.setState({
      candidates: [c1, c2, ignoredPromoted],
      pendingCount: 2,
    });

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "memory_promote_candidate") {
        return makeMemory("pmem_c1", { title: "深夜保持温和觉察" });
      }
      if (cmd === "memory_list") return [];
      if (cmd === "memory_list_candidates") return [c2];
      if (cmd === "memory_reject_candidate") return undefined;
      return null;
    });

    render(
      <>
        <CandidateReviewQueue />
        <ToastContainer />
      </>,
    );

    expect(screen.queryByTestId("candidate-card-c3")).not.toBeInTheDocument();

    // Edit c1 inline
    fireEvent.change(screen.getByLabelText("候选标题 c1"), {
      target: { value: "深夜保持温和觉察" },
    });
    fireEvent.change(screen.getByLabelText("候选内容 c1"), {
      target: { value: "23:30 后停止自我苛责，转为次日复盘" },
    });
    fireEvent.change(screen.getByLabelText("候选维度 c1"), {
      target: { value: "03-principles-lessons" },
    });
    fireEvent.change(screen.getByLabelText("候选角色 c1"), {
      target: { value: "boundary" },
    });

    const card1 = screen.getByTestId("candidate-card-c1");
    fireEvent.click(within(card1).getByRole("button", { name: "确认沉淀" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_promote_candidate", {
        id: "c1",
        edits: {
          title: "深夜保持温和觉察",
          content: "23:30 后停止自我苛责，转为次日复盘",
          dimension: "03-principles-lessons",
          memoryRole: "boundary",
        },
      });
    });

    // Reject c2
    const card2 = screen.getByTestId("candidate-card-c2");
    fireEvent.click(within(card2).getByRole("button", { name: "拒绝并拦截" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_reject_candidate", {
        id: "c2",
      });
    });
    await waitFor(() => {
      expect(screen.getByTestId("candidate-review-empty")).toBeInTheDocument();
    });
  });

  it("EvolutionTimeline displays bitemporal timestamps and evolution reasons", () => {
    const v1 = makeMemory("ev_1", {
      status: "superseded",
      title: "作息偏好 v1",
      validAt: "2026-10-01T08:00:00Z",
      invalidAt: "2026-12-01T08:00:00Z",
      expiredAt: "2026-12-01T08:00:00Z",
      evolutionReason: "初期夜猫子作息",
    });
    const v2 = makeMemory("ev_2", {
      status: "active",
      title: "作息偏好 v2",
      validAt: "2026-12-01T08:00:00Z",
      invalidAt: null,
      expiredAt: null,
      evolutionPrevId: "ev_1",
      evolutionReason: "调整为早起深潜",
    });
    useMemoryStore.setState({ evolutionChain: [v1, v2] });

    const onClose = vi.fn();
    render(
      <EvolutionTimeline
        open
        onClose={onClose}
        focusTitle="作息偏好"
      />,
    );

    expect(screen.getByText("演化链 · 作息偏好")).toBeInTheDocument();
    expect(screen.getByTestId("evolution-node-ev_1")).toBeInTheDocument();
    expect(screen.getByTestId("evolution-node-ev_2")).toBeInTheDocument();
    expect(screen.getByText("演化原因：调整为早起深潜")).toBeInTheDocument();
    expect(
      screen.getByText(/invalidAt: 2026-12-01 08:00:00 UTC/),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("MentalModelPanel displays 4 core blocks, markdown preview, refreshes and exports Self-Overview.md", async () => {
    const model = makeMentalModel();
    useMemoryStore.setState({ mentalModel: model });
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "memory_get_mental_model") return model;
      if (cmd === "memory_export_overview_md") {
        return { exportedPath: "Ambra/Self-Overview.md" };
      }
      return null;
    });

    render(
      <>
        <MentalModelPanel />
        <ToastContainer />
      </>,
    );

    expect(screen.getByTestId("core-block-persona_identity")).toBeInTheDocument();
    expect(screen.getByTestId("core-block-user_profile")).toBeInTheDocument();
    expect(
      screen.getByTestId("core-block-active_boundaries"),
    ).toBeInTheDocument();
    expect(
      screen.getByTestId("core-block-mental_model_digest"),
    ).toBeInTheDocument();
    expect(screen.getByTestId("mental-model-markdown")).toHaveTextContent(
      "Self-Overview",
    );

    fireEvent.click(screen.getByRole("button", { name: "刷新模型" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_get_mental_model");
    });

    fireEvent.click(
      screen.getByRole("button", { name: "导出只读 Self-Overview.md" }),
    );
    await waitFor(() => {
      expect(screen.getByTestId("mental-export-feedback")).toHaveTextContent(
        "Ambra/Self-Overview.md",
      );
    });
  });

  it("LegacyImportModal picks directory via dialog or manual fallback and shows import receipt", async () => {
    mockDialogOpen.mockResolvedValueOnce("D:/LegacyLifeOS");
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "vault_import_legacy") {
        return { importedDocs: 24, extractedCandidates: 9, skippedCount: 3 };
      }
      if (cmd === "memory_list_candidates") return [];
      if (cmd === "vault_get_tree") return [];
      return null;
    });

    const onClose = vi.fn();
    render(
      <>
        <LegacyImportModal open onClose={onClose} />
        <ToastContainer />
      </>,
    );

    fireEvent.click(screen.getByRole("button", { name: "选择目录" }));
    await waitFor(() => {
      expect(screen.getByLabelText("旧版笔记目录路径")).toHaveValue(
        "D:/LegacyLifeOS",
      );
    });

    fireEvent.click(screen.getByRole("button", { name: "开始导入" }));
    await waitFor(() => {
      expect(screen.getByTestId("legacy-import-receipt")).toHaveTextContent(
        "导入文档：24",
      );
    });
    expect(screen.getByTestId("legacy-import-receipt")).toHaveTextContent(
      "提取候选：9",
    );
    expect(screen.getByTestId("legacy-import-receipt")).toHaveTextContent(
      "跳过隐私/重复：3",
    );

    // Fallback when dialog throws
    mockDialogOpen.mockRejectedValueOnce(new Error("Dialog unavailable"));
    fireEvent.click(screen.getByRole("button", { name: "选择目录" }));
    fireEvent.change(screen.getByLabelText("旧版笔记目录路径"), {
      target: { value: "E:/ObsidianBackup" },
    });
    expect(screen.getByLabelText("旧版笔记目录路径")).toHaveValue(
      "E:/ObsidianBackup",
    );

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("MemoryWorkbench integrates sub-tabs, live candidate events, evolution modal, legacy import, and App badge", async () => {
    let candidateCb:
      | ((e: { payload: MemoryCandidatesUpdatedEvent }) => void)
      | null = null;
    const unlistenFn = vi.fn();

    mockListen.mockImplementation(
      async (
        event: string,
        cb: (e: { payload: MemoryCandidatesUpdatedEvent }) => void,
      ) => {
        if (event === "memory:candidates-updated") {
          candidateCb = cb;
        }
        return unlistenFn;
      },
    );

    const m1 = makeMemory("wb_m1", { title: "工作台记忆 1" });
    const cand1 = makeCandidate("wb_c1", { title: "工作台候选 1" });
    const model = makeMentalModel();

    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "memory_list") return [m1];
      if (cmd === "memory_list_candidates") return [cand1];
      if (cmd === "memory_get_mental_model") return model;
      if (cmd === "memory_get_evolution_chain") return [m1];
      if (cmd === "memory_export_overview_md") {
        return { exportedPath: "Ambra/Self-Overview.md" };
      }
      return null;
    });

    const { unmount } = render(<App initialTab="memory" />);

    await waitFor(() => {
      expect(screen.getByTestId("memory-workbench")).toBeInTheDocument();
    });

    // Nav badge shows pending count 1
    await waitFor(() => {
      expect(screen.getByTestId("memory-pending-badge")).toHaveTextContent("1");
    });

    // Event updates badge count live
    expect(candidateCb).not.toBeNull();
    act(() => {
      candidateCb!({ payload: { pendingCount: 4 } });
    });
    expect(screen.getByTestId("memory-pending-badge")).toHaveTextContent("4");
    expect(
      screen.getByRole("tab", { name: "L2 候选审核 (4)" }),
    ).toBeInTheDocument();

    // Open evolution modal from atlas
    fireEvent.click(screen.getByRole("button", { name: "查看演化链" }));
    await waitFor(() => {
      expect(screen.getByTestId("evolution-timeline")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));

    // Switch sub-tabs
    fireEvent.click(screen.getByRole("tab", { name: "L2 候选审核 (4)" }));
    expect(screen.getByTestId("candidate-review-queue")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "动态心智模型" }));
    expect(screen.getByTestId("mental-model-panel")).toBeInTheDocument();

    // Open LegacyImportModal & export from toolbar
    fireEvent.click(screen.getByRole("button", { name: "导入旧版笔记" }));
    expect(screen.getByTestId("legacy-import-modal")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));

    fireEvent.click(
      screen.getByRole("button", { name: "导出 Self-Overview.md" }),
    );
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("memory_export_overview_md");
    });

    // Wait for any pending state updates before testing error banner & unmount
    act(() => {
      useMemoryStore.setState({ error: "测试错误提示" });
    });
    expect(screen.getByRole("alert")).toHaveTextContent("测试错误提示");
    fireEvent.click(screen.getByRole("button", { name: "关闭错误提示" }));
    expect(useMemoryStore.getState().error).toBeNull();

    unmount();
    expect(unlistenFn).toHaveBeenCalled();
  });
});
