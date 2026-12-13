import React, { useMemo, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CheckCircle2,
  HeartHandshake,
  Sparkles,
} from "lucide-react";
import { Button, toast } from "../../components";
import { formatAmbraError, onboardingSaveLifeInterview } from "../../lib/ipc";
import type {
  LifeInterviewPayload,
  LifeInterviewReceipt,
} from "../../lib/types";
import { useMemoryStore } from "../../stores/memoryStore";
import { useSettingsStore } from "../../stores/settingsStore";

export interface LifeInterviewPanelProps {
  mode?: "onboarding" | "modal";
  onBack?: () => void;
  onSkip?: () => void;
  onComplete: (receipt: LifeInterviewReceipt) => void;
}

interface InterviewQuestionDef {
  id: string;
  dimensionTag: string;
  title: string;
  prompt: string;
  hint: string;
}

const QUESTIONS: InterviewQuestionDef[] = [
  {
    id: "identity",
    dimensionTag: "01 · 画像与阶段",
    title: "初次深访：该怎么称呼你，你正处在人生的哪一段？",
    prompt: "选一个最贴近当下的状态，也可以顺手写一句自我介绍。",
    hint: "单选 + 可选补充 · 会写入你的长期个人画像与称呼偏好",
  },
  {
    id: "relations",
    dimensionTag: "01 · 重要关系",
    title: "现在的生活里，哪些人或陪伴对你最重要？",
    prompt: "可以多选，帮助琥珀理解你最常牵挂的人际圈。",
    hint: "可多选 + 可选补充 · 仅保存在本地 SQLite，绝不上传明文",
  },
  {
    id: "goals",
    dimensionTag: "02 · 近期主线",
    title: "未来半年到一年，你最想推进的人生主线是什么？",
    prompt: "选出最让你心动的几个方向，具体目标会沉淀为长期关注线索。",
    hint: "可多选 + 可选补充 · 将同时创建一条温柔跟进的主线线索",
  },
  {
    id: "stressors",
    dimensionTag: "02 · 现实卡点",
    title: "最近最消耗你精力、或者反复卡住你的事情是什么？",
    prompt: "不必修饰，把真实压力告诉我，之后提醒和建议会更懂你的处境。",
    hint: "可多选 + 可选补充 · 帮助琥珀在合适时机给出减负建议",
  },
  {
    id: "values",
    dimensionTag: "03 · 原则与价值",
    title: "做重要决定时，你内心最看重的价值观是什么？",
    prompt: "选出 1–3 个最能代表你底色的关键词，也可以写一句个人信条。",
    hint: "可多选 + 可选补充 · 会沉淀为你的长期原则记忆",
  },
  {
    id: "interests",
    dimensionTag: "04 · 热爱与构想",
    title: "脱离 KPI 和功利之后，什么事会让你眼睛发亮？",
    prompt: "选出你真正热爱的事，或者记下一个一直想做的疯狂点子。",
    hint: "可多选 + 可选补充 · 沉淀至灵感与长期问题库",
  },
  {
    id: "psychology",
    dimensionTag: "05 · 心理与节律",
    title: "低谷或焦虑时你希望怎么被回应？平时什么时段状态最好？",
    prompt: "帮琥珀校准陪伴语气与节奏，做到既懂你又不打扰。",
    hint: "双单选 · 写入动态心智模型，直接指导后续对话风格",
  },
  {
    id: "boundaries",
    dimensionTag: "03 · 相处边界",
    title: "最后一步：有哪些红线或禁忌，希望琥珀一直牢记？",
    prompt: "你的边界会被标记为最高优先级规则，始终受到尊重。",
    hint: "可多选 + 可选补充 · 写入 Active Boundaries 硬边界",
  },
];

const LIFE_STAGE_OPTIONS = [
  "在校学习 / 科研深造",
  "职场打拼 / 探索晋升",
  "独立开发 / 创业创造",
  "转型过渡 / 重新规划方向",
  "自由生活 / 兼顾家庭与热爱",
];

const PEOPLE_OPTIONS = [
  "父母与家人",
  "伴侣 / 正在升温的重要之人",
  "能说真话的挚友",
  "导师 / 并肩做事的伙伴",
  "宠物或毛孩子",
  "目前更享受独处与自我对话",
];

const GOAL_OPTIONS = [
  "做出自己的代表作品 / 开源项目",
  "职业跃迁或收入更上一层楼",
  "通过关键考试 / 毕业 / 学术突破",
  "养成运动、早睡与健康节律",
  "建立长期知识沉淀与个人系统",
  "修复或经营好某段重要关系",
];

const STRESSOR_OPTIONS = [
  "时间碎片化、难以深度专注",
  "目标太多但执行容易拖延",
  "对未来的不确定感与焦虑",
  "人际沟通或职场内耗",
  "作息紊乱、熬夜与精力透支",
  "追求完美导致迟迟不敢开始",
];

const VALUE_OPTIONS = [
  "真诚不装",
  "长期主义与复利",
  "自由与掌控感",
  "好奇心与持续创造",
  "靠谱与兑现承诺",
  "温柔对待自己与他人",
];

const INTEREST_OPTIONS = [
  "AI 与前沿科技折腾",
  "写作、读书与思想整理",
  "摄影、电影与视觉审美",
  "音乐、二次元或游戏世界",
  "运动、旅行与户外探索",
  "打造能帮到他人的产品",
];

const SUPPORT_STYLE_OPTIONS = [
  "先安静听我说完、接住情绪，再慢慢聊",
  "像清醒朋友一样直给思路，帮我拆解破局",
  "轻松带点幽默，陪我把紧绷的气氛化开",
  "帮我回顾过去做成的事，提醒我原本的力量",
];

const PEAK_ENERGY_OPTIONS = [
  "清晨型（早起头脑最清醒）",
  "白天稳态型（上午/下午最专注）",
  "夜猫灵感型（深夜最容易进入心流）",
  "波段起伏型（看状态，容易间歇爆发）",
];

const BOUNDARY_OPTIONS = [
  "不要居高临下地说教或贴标签",
  "不要在我倾诉时立刻丢一堆鸡汤清单",
  "敏感隐私绝不外泄（云端自动脱敏）",
  "我没要求时不要过度打扰或频繁提醒",
  "指出我的盲区时请直接但保持善意",
];

const EMPTY_PAYLOAD: LifeInterviewPayload = {
  nickname: "",
  lifeStage: "",
  selfIntro: "",
  importantPeople: [],
  importantPeopleNote: "",
  goals: [],
  goalDetail: "",
  stressors: [],
  stressorDetail: "",
  coreValues: [],
  personalPrinciple: "",
  interests: [],
  dreamIdea: "",
  supportStyle: "",
  peakEnergy: "",
  boundaries: [],
  boundaryNote: "",
};

function toggleListItem(list: string[], item: string): string[] {
  return list.includes(item)
    ? list.filter((v) => v !== item)
    : [...list, item];
}

export const LifeInterviewPanel: React.FC<LifeInterviewPanelProps> = ({
  mode = "onboarding",
  onBack,
  onSkip,
  onComplete,
}) => {
  const loadMemories = useMemoryStore((s) => s.loadMemories);
  const loadMentalModel = useMemoryStore((s) => s.loadMentalModel);
  const loadSettings = useSettingsStore((s) => s.loadSettings);

  const [index, setIndex] = useState(0);
  const [form, setForm] = useState<LifeInterviewPayload>(EMPTY_PAYLOAD);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const current = QUESTIONS[index];
  const isLast = index === QUESTIONS.length - 1;

  const answeredCount = useMemo(() => {
    let count = 0;
    if (form.nickname.trim() || form.lifeStage || form.selfIntro.trim()) count++;
    if (form.importantPeople.length > 0 || form.importantPeopleNote.trim()) count++;
    if (form.goals.length > 0 || form.goalDetail.trim()) count++;
    if (form.stressors.length > 0 || form.stressorDetail.trim()) count++;
    if (form.coreValues.length > 0 || form.personalPrinciple.trim()) count++;
    if (form.interests.length > 0 || form.dreamIdea.trim()) count++;
    if (form.supportStyle || form.peakEnergy) count++;
    if (form.boundaries.length > 0 || form.boundaryNote.trim()) count++;
    return count;
  }, [form]);

  const handleSubmit = async () => {
    setSaving(true);
    setError(null);
    try {
      const receipt = await onboardingSaveLifeInterview(form);
      await Promise.all([
        loadMemories().catch(() => undefined),
        loadMentalModel().catch(() => undefined),
        loadSettings().catch(() => undefined),
      ]);
      toast.success(
        receipt.savedMemories > 0
          ? `已将 ${receipt.savedMemories} 条人生记忆沉淀至五维记忆库`
          : "已记录初遇深访状态，随时可在五维记忆中补充更新",
      );
      onComplete(receipt);
    } catch (err) {
      setError(formatAmbraError(err).message);
    } finally {
      setSaving(false);
    }
  };

  const renderChoiceList = (
    options: string[],
    selected: string | string[],
    multi: boolean,
    onSelect: (option: string) => void,
    groupLabel: string,
  ) => {
    const isChecked = (opt: string) =>
      Array.isArray(selected) ? selected.includes(opt) : selected === opt;

    return (
      <div
        className="ambra-interview-options"
        role={multi ? "group" : "radiogroup"}
        aria-label={groupLabel}
      >
        {options.map((opt, idx) => {
          const active = isChecked(opt);
          return (
            <button
              key={opt}
              type="button"
              role={multi ? "checkbox" : "radio"}
              aria-checked={active}
              className={`ambra-interview-option${active ? " is-selected" : ""}`}
              onClick={() => onSelect(opt)}
            >
              <span className="ambra-interview-option-index">{idx + 1}</span>
              <span className="ambra-interview-option-text">{opt}</span>
              <span className="ambra-interview-option-check" aria-hidden="true">
                {active && <Check size={14} />}
              </span>
            </button>
          );
        })}
      </div>
    );
  };

  return (
    <div
      className={`ambra-interview-panel${mode === "modal" ? " is-modal" : ""}`}
      data-testid="life-interview-panel"
    >
      {/* Top Progress & Clickable Question Dots */}
      <div className="ambra-interview-top">
        <div className="ambra-interview-meta">
          <span className="ambra-chip is-purple">
            <HeartHandshake size={12} />
            <span>{current.dimensionTag}</span>
          </span>
          <span className="ambra-interview-counter" data-testid="interview-step-counter">
            问题 {index + 1} / {QUESTIONS.length}
          </span>
        </div>

        <div className="ambra-interview-progress-track" aria-hidden="true">
          <div
            className="ambra-interview-progress-fill"
            style={{ width: `${((index + 1) / QUESTIONS.length) * 100}%` }}
          />
        </div>

        <div className="ambra-interview-nav-pills" role="tablist" aria-label="深访进度">
          {QUESTIONS.map((q, idx) => (
            <button
              key={q.id}
              type="button"
              role="tab"
              aria-selected={idx === index}
              className={`ambra-interview-pill${idx === index ? " is-current" : ""}${idx < index ? " is-visited" : ""}`}
              onClick={() => setIndex(idx)}
              title={q.dimensionTag}
            >
              {idx + 1}
            </button>
          ))}
        </div>
      </div>

      {/* Question Card */}
      <div className="ambra-interview-question" data-testid={`interview-q-${index + 1}`}>
        <h2 className="ambra-interview-title">{current.title}</h2>
        <p className="ambra-interview-prompt">{current.prompt}</p>
        <p className="ambra-interview-hint">{current.hint}</p>

        {index === 0 && (
          <div className="ambra-interview-stage">
            <label className="ambra-field">
              <span className="ambra-field-label">希望琥珀怎么称呼你？</span>
              <input
                type="text"
                className="ambra-input"
                aria-label="希望琥珀怎么称呼你"
                placeholder="例如：小强、Alex、老板（可留空）"
                value={form.nickname}
                onChange={(e) =>
                  setForm((prev) => ({ ...prev, nickname: e.target.value }))
                }
              />
            </label>

            {renderChoiceList(
              LIFE_STAGE_OPTIONS,
              form.lifeStage,
              false,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  lifeStage: prev.lifeStage === opt ? "" : opt,
                })),
              "选择当前人生阶段",
            )}

            <label className="ambra-field">
              <span className="ambra-field-label">一句话介绍现在的自己（可选）</span>
              <textarea
                className="ambra-input"
                rows={2}
                aria-label="一句话介绍现在的自己"
                placeholder="比如你的专业/职业、最近最在意的状态，或者任何想让我先知道的背景..."
                value={form.selfIntro}
                onChange={(e) =>
                  setForm((prev) => ({ ...prev, selfIntro: e.target.value }))
                }
              />
            </label>
          </div>
        )}

        {index === 1 && (
          <div className="ambra-interview-stage">
            {renderChoiceList(
              PEOPLE_OPTIONS,
              form.importantPeople,
              true,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  importantPeople: toggleListItem(prev.importantPeople, opt),
                })),
              "选择重要人际关系",
            )}

            <label className="ambra-field">
              <span className="ambra-field-label">想补充的细节或牵挂（可选）</span>
              <textarea
                className="ambra-input"
                rows={2}
                aria-label="重要关系补充说明"
                placeholder="例如：正在准备见家长、想多陪父母，或者有一位很重要的同行挚友..."
                value={form.importantPeopleNote}
                onChange={(e) =>
                  setForm((prev) => ({
                    ...prev,
                    importantPeopleNote: e.target.value,
                  }))
                }
              />
            </label>
          </div>
        )}

        {index === 2 && (
          <div className="ambra-interview-stage">
            {renderChoiceList(
              GOAL_OPTIONS,
              form.goals,
              true,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  goals: toggleListItem(prev.goals, opt),
                })),
              "选择近期主线目标",
            )}

            <label className="ambra-field">
              <span className="ambra-field-label">具体想做成哪件事？（可选）</span>
              <textarea
                className="ambra-input"
                rows={2}
                aria-label="具体目标说明"
                placeholder="例如：今年把开源项目打磨发布、三个月减重 5kg、拿到心仪 Offer..."
                value={form.goalDetail}
                onChange={(e) =>
                  setForm((prev) => ({ ...prev, goalDetail: e.target.value }))
                }
              />
            </label>
          </div>
        )}

        {index === 3 && (
          <div className="ambra-interview-stage">
            {renderChoiceList(
              STRESSOR_OPTIONS,
              form.stressors,
              true,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  stressors: toggleListItem(prev.stressors, opt),
                })),
              "选择近期主要压力源",
            )}

            <label className="ambra-field">
              <span className="ambra-field-label">什么时候最容易觉得累或卡住？（可选）</span>
              <textarea
                className="ambra-input"
                rows={2}
                aria-label="压力与卡点补充"
                placeholder="随便说说最近让你皱眉的事，不用条理很清晰..."
                value={form.stressorDetail}
                onChange={(e) =>
                  setForm((prev) => ({ ...prev, stressorDetail: e.target.value }))
                }
              />
            </label>
          </div>
        )}

        {index === 4 && (
          <div className="ambra-interview-stage">
            {renderChoiceList(
              VALUE_OPTIONS,
              form.coreValues,
              true,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  coreValues: toggleListItem(prev.coreValues, opt),
                })),
              "选择核心价值观",
            )}

            <label className="ambra-field">
              <span className="ambra-field-label">你一直信奉的一条人生原则（可选）</span>
              <textarea
                className="ambra-input"
                rows={2}
                aria-label="个人原则"
                placeholder="例如：先完成再完美、不和消耗自己的人较劲、把时间花在复利的事上..."
                value={form.personalPrinciple}
                onChange={(e) =>
                  setForm((prev) => ({
                    ...prev,
                    personalPrinciple: e.target.value,
                  }))
                }
              />
            </label>
          </div>
        )}

        {index === 5 && (
          <div className="ambra-interview-stage">
            {renderChoiceList(
              INTEREST_OPTIONS,
              form.interests,
              true,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  interests: toggleListItem(prev.interests, opt),
                })),
              "选择热爱与兴趣",
            )}

            <label className="ambra-field">
              <span className="ambra-field-label">一直想做的点子或梦想（可选）</span>
              <textarea
                className="ambra-input"
                rows={2}
                aria-label="长期构想与点子"
                placeholder="例如：写一本书、做一个能陪人十年的软件、去冰岛看极光..."
                value={form.dreamIdea}
                onChange={(e) =>
                  setForm((prev) => ({ ...prev, dreamIdea: e.target.value }))
                }
              />
            </label>
          </div>
        )}

        {index === 6 && (
          <div className="ambra-interview-stage">
            <div className="ambra-interview-subgroup-label">
              1）状态不好或焦虑时，你更希望琥珀怎么回应你？
            </div>
            {renderChoiceList(
              SUPPORT_STYLE_OPTIONS,
              form.supportStyle,
              false,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  supportStyle: prev.supportStyle === opt ? "" : opt,
                })),
              "选择低谷支持方式",
            )}

            <div
              className="ambra-interview-subgroup-label"
              style={{ marginTop: 10 }}
            >
              2）平时你的精力曲线更像哪一种？
            </div>
            {renderChoiceList(
              PEAK_ENERGY_OPTIONS,
              form.peakEnergy,
              false,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  peakEnergy: prev.peakEnergy === opt ? "" : opt,
                })),
              "选择精力节律",
            )}
          </div>
        )}

        {index === 7 && (
          <div className="ambra-interview-stage">
            {renderChoiceList(
              BOUNDARY_OPTIONS,
              form.boundaries,
              true,
              (opt) =>
                setForm((prev) => ({
                  ...prev,
                  boundaries: toggleListItem(prev.boundaries, opt),
                })),
              "选择相处边界",
            )}

            <label className="ambra-field">
              <span className="ambra-field-label">还有什么特别想嘱咐琥珀的？（可选）</span>
              <textarea
                className="ambra-input"
                rows={2}
                aria-label="补充相处边界"
                placeholder="例如：提醒我早睡时别太凶、我写代码时少弹主动打扰..."
                value={form.boundaryNote}
                onChange={(e) =>
                  setForm((prev) => ({ ...prev, boundaryNote: e.target.value }))
                }
              />
            </label>
          </div>
        )}
      </div>

      {error && (
        <div className="ambra-inline-error" role="alert">
          {error}
        </div>
      )}

      {/* Footer Actions */}
      <div className="ambra-interview-footer">
        <div className="ambra-interview-summary">
          <CheckCircle2 size={14} />
          <span>
            已收集 <strong>{answeredCount}</strong> / {QUESTIONS.length} 维信息 · 本地离线写入五维记忆库
          </span>
        </div>

        <div className="ambra-interview-actions">
          {index === 0 ? (
            onBack && (
              <Button
                variant="ghost"
                icon={<ArrowLeft size={14} />}
                onClick={onBack}
                disabled={saving}
              >
                返回上一步
              </Button>
            )
          ) : (
            <Button
              variant="ghost"
              icon={<ArrowLeft size={14} />}
              onClick={() => setIndex((i) => Math.max(0, i - 1))}
              disabled={saving}
            >
              上一题
            </Button>
          )}

          {onSkip && (
            <Button variant="ghost" onClick={onSkip} disabled={saving}>
              {mode === "onboarding" ? "跳过，稍后再填" : "取消"}
            </Button>
          )}

          {!isLast ? (
            <>
              <Button
                variant="ghost"
                onClick={() =>
                  setIndex((i) => Math.min(QUESTIONS.length - 1, i + 1))
                }
                disabled={saving}
              >
                跳过此题
              </Button>
              <Button
                variant="primary"
                icon={<ArrowRight size={14} />}
                onClick={() =>
                  setIndex((i) => Math.min(QUESTIONS.length - 1, i + 1))
                }
              >
                下一题
              </Button>
            </>
          ) : (
            <Button
              variant="primary"
              loading={saving}
              icon={<Sparkles size={14} />}
              onClick={() => void handleSubmit()}
            >
              保存并写入五维记忆
            </Button>
          )}
        </div>
      </div>
    </div>
  );
};
