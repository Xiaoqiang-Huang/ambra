import type {
  CoreMemorySlot,
  MemoryHorizon,
  MemoryRole,
  MemoryStatus,
  PersonaDimension,
} from "../../lib/types";

export const PERSONA_DIMENSIONS: {
  id: PersonaDimension;
  shortLabel: string;
  label: string;
}[] = [
  { id: "01-profile-relations", shortLabel: "01 档案关系", label: "01 · 档案与关系" },
  { id: "02-life-episodes", shortLabel: "02 人生经历", label: "02 · 人生经历" },
  { id: "03-principles-lessons", shortLabel: "03 原则教训", label: "03 · 原则与教训" },
  { id: "04-ideas-questions", shortLabel: "04 想法问题", label: "04 · 想法与问题" },
  { id: "05-psychology-patterns", shortLabel: "05 心理模式", label: "05 · 心理与模式" },
];

export const DIMENSION_LABEL_MAP: Record<PersonaDimension, string> = {
  "01-profile-relations": "01 · 档案与关系",
  "02-life-episodes": "02 · 人生经历",
  "03-principles-lessons": "03 · 原则与教训",
  "04-ideas-questions": "04 · 想法与问题",
  "05-psychology-patterns": "05 · 心理与模式",
};

export const MEMORY_ROLES: { id: MemoryRole; label: string }[] = [
  { id: "self", label: "自我认知" },
  { id: "shared-bond", label: "共同纽带" },
  { id: "promise", label: "重要承诺" },
  { id: "boundary", label: "底线红线" },
];

export const ROLE_LABEL_MAP: Record<MemoryRole, string> = {
  self: "自我认知",
  "shared-bond": "共同纽带",
  promise: "重要承诺",
  boundary: "底线红线",
};

export const MEMORY_STATUSES: { id: MemoryStatus; label: string }[] = [
  { id: "active", label: "活跃" },
  { id: "superseded", label: "已演化" },
  { id: "expired", label: "已过期" },
  { id: "forgotten", label: "已遗忘" },
];

export const STATUS_LABEL_MAP: Record<MemoryStatus, string> = {
  active: "活跃",
  superseded: "已演化",
  expired: "已过期",
  forgotten: "已遗忘",
};

export const HORIZON_LABEL_MAP: Record<MemoryHorizon, string> = {
  session: "会话级",
  phase: "阶段性",
  "long-term": "长期",
};

export const CORE_SLOT_META: Record<
  CoreMemorySlot,
  { title: string; desc: string }
> = {
  persona_identity: {
    title: "persona_identity · 人格底色",
    desc: "数字分身的核心自我认同与对话风格基线",
  },
  user_profile: {
    title: "user_profile · 用户档案",
    desc: "长期沉淀的个人背景、重要关系与偏好摘要",
  },
  active_boundaries: {
    title: "active_boundaries · 活跃边界",
    desc: "高优先级置顶的底线原则与不可触碰约束",
  },
  mental_model_digest: {
    title: "mental_model_digest · 心智摘要",
    desc: "近期情绪轨迹、未闭环事项与心理模式蒸馏",
  },
};

export function formatIsoTimestamp(iso: string | null | undefined): string {
  if (!iso) return "—";
  return iso.replace("T", " ").replace("Z", " UTC");
}
