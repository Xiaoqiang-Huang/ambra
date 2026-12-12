import React, { useMemo, useState } from "react";
import { Check, FileText, ShieldBan, Sparkles } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import type {
  CandidateEdits,
  MemoryCandidateDto,
  MemoryRole,
  PersonaDimension,
} from "../../lib/types";
import { useEditorStore } from "../../stores/editorStore";
import { useMemoryStore } from "../../stores/memoryStore";
import {
  HORIZON_LABEL_MAP,
  MEMORY_ROLES,
  PERSONA_DIMENSIONS,
} from "./constants";

interface CandidateDraft {
  title: string;
  content: string;
  dimension: PersonaDimension;
  memoryRole: MemoryRole;
}

export interface CandidateReviewQueueProps {
  onOpenSourceNote?: (docPath: string) => void;
}

export const CandidateReviewQueue: React.FC<CandidateReviewQueueProps> = ({
  onOpenSourceNote,
}) => {
  const candidates = useMemoryStore((s) => s.candidates);
  const promoteCandidate = useMemoryStore((s) => s.promoteCandidate);
  const rejectCandidate = useMemoryStore((s) => s.rejectCandidate);

  const [draftsById, setDraftsById] = useState<Record<string, CandidateDraft>>(
    {},
  );
  const [busyId, setBusyId] = useState<string | null>(null);

  const pendingCandidates = useMemo(
    () => candidates.filter((c) => c.status === "pending"),
    [candidates],
  );

  const getDraft = (candidate: MemoryCandidateDto): CandidateDraft => {
    return (
      draftsById[candidate.id] ?? {
        title: candidate.title,
        content: candidate.content,
        dimension: candidate.dimension,
        memoryRole: candidate.memoryRole,
      }
    );
  };

  const updateDraft = (
    candidate: MemoryCandidateDto,
    patch: Partial<CandidateDraft>,
  ) => {
    setDraftsById((prev) => ({
      ...prev,
      [candidate.id]: {
        ...getDraft(candidate),
        ...patch,
      },
    }));
  };

  const handlePromote = async (candidate: MemoryCandidateDto) => {
    const draft = getDraft(candidate);
    const edits: CandidateEdits = {};
    if (draft.title !== candidate.title) edits.title = draft.title;
    if (draft.content !== candidate.content) edits.content = draft.content;
    if (draft.dimension !== candidate.dimension) {
      edits.dimension = draft.dimension;
    }
    if (draft.memoryRole !== candidate.memoryRole) {
      edits.memoryRole = draft.memoryRole;
    }

    const hasEdits = Object.keys(edits).length > 0;
    setBusyId(candidate.id);
    try {
      const promoted = await promoteCandidate(
        candidate.id,
        hasEdits ? edits : undefined,
      );
      if (promoted) {
        setDraftsById((prev) => {
          const next = { ...prev };
          delete next[candidate.id];
          return next;
        });
        toast.success(`已沉淀为长期记忆「${promoted.title}」`);
      }
    } finally {
      setBusyId(null);
    }
  };

  const handleReject = async (candidate: MemoryCandidateDto) => {
    setBusyId(candidate.id);
    try {
      const ok = await rejectCandidate(candidate.id);
      if (ok) {
        setDraftsById((prev) => {
          const next = { ...prev };
          delete next[candidate.id];
          return next;
        });
        toast.info(`已拒绝「${candidate.title}」并加入防重复拦截墓碑`);
      }
    } finally {
      setBusyId(null);
    }
  };

  if (pendingCandidates.length === 0) {
    return (
      <GlassCard
        padding="md"
        className="ambra-memory-empty"
        data-testid="candidate-review-empty"
      >
        <p className="ambra-muted-copy">
          当前没有待审核的 L2 候选记忆。系统在夜间反刍、对话沉淀或导入旧版笔记时会将低置信度或心理模式条目暂存于此。
        </p>
      </GlassCard>
    );
  }

  return (
    <section
      className="ambra-candidate-queue"
      data-testid="candidate-review-queue"
    >
      <div className="ambra-candidate-queue-intro">
        <span className="ambra-chip is-purple">
          <Sparkles size={12} />
          <span>L2 人工审校池（共 {pendingCandidates.length} 条待处理）</span>
        </span>
        <p className="ambra-muted-copy">
          心理模式（05）或置信度低于 85% 的候选默认先进入此队列。你可以直接修改标题、内容、维度与角色后再确认沉淀，或拒绝并写入永久拦截墓碑。
        </p>
      </div>

      <div className="ambra-candidate-list">
        {pendingCandidates.map((candidate) => {
          const draft = getDraft(candidate);
          const isBusy = busyId === candidate.id;
          return (
            <GlassCard
              key={candidate.id}
              padding="md"
              className="ambra-candidate-card"
              data-testid={`candidate-card-${candidate.id}`}
            >
              <div className="ambra-candidate-meta-row">
                <span className="ambra-actr-pill">
                  置信度 {Math.round(candidate.confidence * 100)}%
                </span>
                <span className="ambra-actr-pill">
                  显著性 {candidate.salience.toFixed(2)}
                </span>
                <span className="ambra-horizon-pill">
                  {HORIZON_LABEL_MAP[candidate.horizon]}
                </span>
                {candidate.sourceRefs.map((src) =>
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

              <div className="ambra-candidate-edit-grid">
                <label className="ambra-field">
                  <span className="ambra-field-label">标题</span>
                  <input
                    type="text"
                    className="ambra-input ambra-input--sm"
                    aria-label={`候选标题 ${candidate.id}`}
                    value={draft.title}
                    onChange={(e) =>
                      updateDraft(candidate, { title: e.target.value })
                    }
                  />
                </label>

                <label className="ambra-field">
                  <span className="ambra-field-label">所属维度</span>
                  <select
                    className="ambra-input ambra-input--sm"
                    aria-label={`候选维度 ${candidate.id}`}
                    value={draft.dimension}
                    onChange={(e) =>
                      updateDraft(candidate, {
                        dimension: e.target.value as PersonaDimension,
                      })
                    }
                  >
                    {PERSONA_DIMENSIONS.map((d) => (
                      <option key={d.id} value={d.id}>
                        {d.label}
                      </option>
                    ))}
                  </select>
                </label>

                <label className="ambra-field">
                  <span className="ambra-field-label">记忆角色</span>
                  <select
                    className="ambra-input ambra-input--sm"
                    aria-label={`候选角色 ${candidate.id}`}
                    value={draft.memoryRole}
                    onChange={(e) =>
                      updateDraft(candidate, {
                        memoryRole: e.target.value as MemoryRole,
                      })
                    }
                  >
                    {MEMORY_ROLES.map((r) => (
                      <option key={r.id} value={r.id}>
                        {r.label}
                      </option>
                    ))}
                  </select>
                </label>
              </div>

              <label className="ambra-field">
                <span className="ambra-field-label">记忆内容</span>
                <textarea
                  className="ambra-candidate-textarea"
                  aria-label={`候选内容 ${candidate.id}`}
                  rows={3}
                  value={draft.content}
                  onChange={(e) =>
                    updateDraft(candidate, { content: e.target.value })
                  }
                />
              </label>

              <div className="ambra-candidate-actions">
                <Button
                  size="sm"
                  variant="danger"
                  icon={<ShieldBan size={13} />}
                  disabled={isBusy}
                  onClick={() => void handleReject(candidate)}
                >
                  拒绝并拦截
                </Button>
                <Button
                  size="sm"
                  variant="primary"
                  icon={<Check size={13} />}
                  loading={isBusy}
                  disabled={
                    draft.title.trim().length === 0 ||
                    draft.content.trim().length === 0
                  }
                  onClick={() => void handlePromote(candidate)}
                >
                  确认沉淀
                </Button>
              </div>
            </GlassCard>
          );
        })}
      </div>
    </section>
  );
};
