import React, { useMemo, useState } from "react";
import { FileText, GitBranch, Pin, Search, ShieldAlert, Trash2 } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import type { PersonaMemoryDto } from "../../lib/types";
import { useEditorStore } from "../../stores/editorStore";
import {
  type DimensionFilter,
  type RoleFilter,
  type StatusFilter,
  useMemoryStore,
} from "../../stores/memoryStore";
import {
  DIMENSION_LABEL_MAP,
  HORIZON_LABEL_MAP,
  MEMORY_ROLES,
  MEMORY_STATUSES,
  PERSONA_DIMENSIONS,
  ROLE_LABEL_MAP,
  STATUS_LABEL_MAP,
} from "./constants";

export interface MemoryAtlasProps {
  onInspectEvolution: (memory: PersonaMemoryDto) => void;
  onOpenSourceNote?: (docPath: string) => void;
}

export const MemoryAtlas: React.FC<MemoryAtlasProps> = ({
  onInspectEvolution,
  onOpenSourceNote,
}) => {
  const memories = useMemoryStore((s) => s.memories);
  const selectedDimension = useMemoryStore((s) => s.selectedDimension);
  const selectedStatus = useMemoryStore((s) => s.selectedStatus);
  const selectedRole = useMemoryStore((s) => s.selectedRole);
  const searchQuery = useMemoryStore((s) => s.searchQuery);
  const loading = useMemoryStore((s) => s.loading);

  const setSelectedDimension = useMemoryStore((s) => s.setSelectedDimension);
  const setSelectedStatus = useMemoryStore((s) => s.setSelectedStatus);
  const setSelectedRole = useMemoryStore((s) => s.setSelectedRole);
  const setSearchQuery = useMemoryStore((s) => s.setSearchQuery);
  const loadMemories = useMemoryStore((s) => s.loadMemories);
  const forgetMemory = useMemoryStore((s) => s.forgetMemory);

  const [confirmForgetId, setConfirmForgetId] = useState<string | null>(null);
  const [forgettingId, setForgettingId] = useState<string | null>(null);

  const visibleMemories = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const filtered = memories.filter((item) => {
      if (selectedDimension !== "all" && item.dimension !== selectedDimension) {
        return false;
      }
      if (selectedStatus !== "all" && item.status !== selectedStatus) {
        return false;
      }
      if (selectedRole !== "all" && item.memoryRole !== selectedRole) {
        return false;
      }
      if (q) {
        const haystack = [
          item.title,
          item.content,
          ...item.tags,
          ...item.sourceRefs,
        ]
          .join(" ")
          .toLowerCase();
        if (!haystack.includes(q)) {
          return false;
        }
      }
      return true;
    });

    return [...filtered].sort((a, b) => {
      const aPinned = a.memoryRole === "boundary" && a.status === "active" ? 1 : 0;
      const bPinned = b.memoryRole === "boundary" && b.status === "active" ? 1 : 0;
      if (aPinned !== bPinned) return bPinned - aPinned;
      return b.weight - a.weight;
    });
  }, [
    memories,
    searchQuery,
    selectedDimension,
    selectedRole,
    selectedStatus,
  ]);

  const handleSelectDimension = (dim: DimensionFilter) => {
    setSelectedDimension(dim);
    void loadMemories({
      dimension: dim === "all" ? undefined : dim,
    });
  };

  const handleSelectStatus = (status: StatusFilter) => {
    setSelectedStatus(status);
    void loadMemories({
      status: status === "all" ? undefined : status,
    });
  };

  const handleSelectRole = (role: RoleFilter) => {
    setSelectedRole(role);
    void loadMemories({
      role: role === "all" ? undefined : role,
    });
  };

  const handleSearchSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    void loadMemories();
  };

  const handleConfirmForget = async (memory: PersonaMemoryDto) => {
    setForgettingId(memory.id);
    try {
      const ok = await forgetMemory(memory.id);
      if (ok) {
        setConfirmForgetId(null);
        toast.success(`已遗忘「${memory.title}」并写入防诈尸墓碑`);
      }
    } finally {
      setForgettingId(null);
    }
  };

  return (
    <section className="ambra-memory-atlas" data-testid="memory-atlas">
      {/* 5-Dimension Filter Tabs */}
      <div
        className="ambra-dimension-tabs"
        role="tablist"
        aria-label="五维记忆维度筛选"
      >
        <button
          type="button"
          role="tab"
          aria-selected={selectedDimension === "all"}
          className={`ambra-dimension-pill${selectedDimension === "all" ? " is-active" : ""}`}
          onClick={() => handleSelectDimension("all")}
        >
          全部维度
        </button>
        {PERSONA_DIMENSIONS.map((dim) => (
          <button
            key={dim.id}
            type="button"
            role="tab"
            aria-selected={selectedDimension === dim.id}
            className={`ambra-dimension-pill${selectedDimension === dim.id ? " is-active" : ""}`}
            onClick={() => handleSelectDimension(dim.id)}
          >
            {dim.shortLabel}
          </button>
        ))}
      </div>

      {/* Search + Status/Role Filters */}
      <form className="ambra-memory-filters" onSubmit={handleSearchSubmit}>
        <div className="ambra-search-input-wrap">
          <Search size={15} className="ambra-search-icon" />
          <input
            type="text"
            className="ambra-input ambra-input--sm"
            aria-label="搜索人格记忆"
            placeholder="搜索标题、正文、标签或来源..."
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
          />
        </div>

        <select
          className="ambra-input ambra-input--sm ambra-filter-select"
          aria-label="按状态筛选"
          value={selectedStatus}
          onChange={(e) => handleSelectStatus(e.target.value as StatusFilter)}
        >
          <option value="all">全部状态</option>
          {MEMORY_STATUSES.map((s) => (
            <option key={s.id} value={s.id}>
              {s.label}
            </option>
          ))}
        </select>

        <select
          className="ambra-input ambra-input--sm ambra-filter-select"
          aria-label="按角色筛选"
          value={selectedRole}
          onChange={(e) => handleSelectRole(e.target.value as RoleFilter)}
        >
          <option value="all">全部角色</option>
          {MEMORY_ROLES.map((r) => (
            <option key={r.id} value={r.id}>
              {r.label}
            </option>
          ))}
        </select>

        <Button type="submit" size="sm" variant="ghost" loading={loading}>
          检索
        </Button>
      </form>

      {/* Memory Cards */}
      {visibleMemories.length === 0 ? (
        <GlassCard padding="md" className="ambra-memory-empty">
          <p className="ambra-muted-copy">
            {loading
              ? "正在加载五维记忆图谱..."
              : "当前筛选条件下暂无记忆条目。你可以审核 L2 候选或导入旧版笔记来沉淀长期记忆。"}
          </p>
        </GlassCard>
      ) : (
        <div className="ambra-memory-grid">
          {visibleMemories.map((memory) => {
            const isBoundary = memory.memoryRole === "boundary";
            const isConfirming = confirmForgetId === memory.id;
            return (
              <GlassCard
                key={memory.id}
                padding="md"
                className={`ambra-memory-card${isBoundary ? " is-boundary-pinned" : ""}`}
                data-testid={`memory-card-${memory.id}`}
              >
                <div className="ambra-memory-card-head">
                  <div className="ambra-memory-badges">
                    <span className="ambra-chip">
                      {DIMENSION_LABEL_MAP[memory.dimension]}
                    </span>
                    <span
                      className={`ambra-role-badge is-${memory.memoryRole}${isBoundary ? " is-pinned" : ""}`}
                      data-testid={`role-badge-${memory.id}`}
                    >
                      {isBoundary && <Pin size={11} aria-hidden="true" />}
                      <span>{ROLE_LABEL_MAP[memory.memoryRole]}</span>
                      {isBoundary && <span className="ambra-pin-tag">置顶</span>}
                    </span>
                    <span className={`ambra-memory-status is-${memory.status}`}>
                      {STATUS_LABEL_MAP[memory.status]}
                    </span>
                    <span className="ambra-horizon-pill">
                      {HORIZON_LABEL_MAP[memory.horizon]}
                    </span>
                  </div>

                  <div className="ambra-memory-card-actions">
                    <Button
                      size="sm"
                      variant="ghost"
                      icon={<GitBranch size={13} />}
                      onClick={() => onInspectEvolution(memory)}
                    >
                      查看演化链
                    </Button>
                    {memory.status !== "forgotten" && !isConfirming && (
                      <Button
                        size="sm"
                        variant="danger"
                        icon={<Trash2 size={13} />}
                        onClick={() => setConfirmForgetId(memory.id)}
                      >
                        遗忘
                      </Button>
                    )}
                  </div>
                </div>

                <h3 className="ambra-memory-card-title">{memory.title}</h3>
                <p className="ambra-memory-card-content">{memory.content}</p>

                {/* ACT-R Metrics */}
                <div
                  className="ambra-actr-metrics"
                  aria-label="ACT-R 记忆激活指标"
                >
                  <span className="ambra-actr-pill">
                    权重 {memory.weight.toFixed(2)}
                  </span>
                  <span className="ambra-actr-pill">
                    显著性 {memory.salience.toFixed(2)}
                  </span>
                  <span className="ambra-actr-pill">
                    召回 {memory.recallCount} 次
                  </span>
                  <span className="ambra-actr-pill">
                    置信度 {Math.round(memory.confidence * 100)}%
                  </span>
                  {memory.evolutionReason && (
                    <span className="ambra-actr-pill is-evolution">
                      演化：{memory.evolutionReason}
                    </span>
                  )}
                </div>

                {(memory.tags.length > 0 || memory.sourceRefs.length > 0) && (
                  <div className="ambra-memory-card-meta">
                    {memory.tags.map((tag) => (
                      <span key={tag} className="ambra-memory-tag">
                        #{tag}
                      </span>
                    ))}
                    {memory.sourceRefs.map((src) =>
                      src.toLowerCase().endsWith(".md") ? (
                        <button
                          key={src}
                          type="button"
                          className="ambra-citation-pill"
                          title={`打开来源笔记：${src}`}
                          onClick={() => {
                            void useEditorStore.getState().openDoc(src);
                            onOpenSourceNote?.(src);
                          }}
                        >
                          <FileText size={11} />
                          <span>来源：{src}</span>
                        </button>
                      ) : (
                        <span key={src} className="ambra-memory-source">
                          来源：{src}
                        </span>
                      ),
                    )}
                  </div>
                )}

                {isConfirming && (
                  <div
                    className="ambra-forget-confirm"
                    data-testid={`forget-confirm-${memory.id}`}
                    role="alertdialog"
                    aria-label={`确认遗忘 ${memory.title}`}
                  >
                    <div className="ambra-forget-confirm-copy">
                      <ShieldAlert size={14} />
                      <span>
                        遗忘后将写入不可逆墓碑（Tombstone），AI 不会再次自动提取该记忆。
                      </span>
                    </div>
                    <div className="ambra-forget-confirm-actions">
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => setConfirmForgetId(null)}
                      >
                        取消
                      </Button>
                      <Button
                        size="sm"
                        variant="danger"
                        loading={forgettingId === memory.id}
                        onClick={() => void handleConfirmForget(memory)}
                      >
                        确认遗忘
                      </Button>
                    </div>
                  </div>
                )}
              </GlassCard>
            );
          })}
        </div>
      )}
    </section>
  );
};
