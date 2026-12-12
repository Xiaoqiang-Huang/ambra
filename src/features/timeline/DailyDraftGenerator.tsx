import React, { useEffect, useState } from "react";
import { BookOpenCheck, FileText, Sparkles } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import { useEditorStore } from "../../stores/editorStore";
import { useScreenSenseStore } from "../../stores/screenSenseStore";

export interface DailyDraftGeneratorProps {
  onOpenNote?: (path: string) => void;
}

export const DailyDraftGenerator: React.FC<DailyDraftGeneratorProps> = ({
  onOpenNote,
}) => {
  const timelineDate = useScreenSenseStore((s) => s.timelineDate);
  const dailyDraft = useScreenSenseStore((s) => s.dailyDraft);
  const generateDailyDraft = useScreenSenseStore((s) => s.generateDailyDraft);
  const setDailyDraftMarkdown = useScreenSenseStore(
    (s) => s.setDailyDraftMarkdown,
  );
  const saveDraftToVault = useScreenSenseStore((s) => s.saveDraftToVault);

  const [targetPath, setTargetPath] = useState("");
  const [generating, setGenerating] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (dailyDraft?.suggestedPath) {
      setTargetPath(dailyDraft.suggestedPath);
    }
  }, [dailyDraft?.suggestedPath]);

  const handleGenerate = async () => {
    setGenerating(true);
    try {
      const res = await generateDailyDraft(timelineDate);
      if (res) {
        toast.success("已生成晚间日记草稿");
      }
    } finally {
      setGenerating(false);
    }
  };

  const handleSaveToVault = async () => {
    if (!dailyDraft) return;
    const cleanPath = (targetPath.trim() || dailyDraft.suggestedPath).trim();
    if (!cleanPath) return;

    setSaving(true);
    try {
      const receipt = await saveDraftToVault(cleanPath, dailyDraft.markdown);
      if (receipt) {
        const finalPath = receipt.path || cleanPath;
        await useEditorStore.getState().openDoc(finalPath);
        onOpenNote?.(finalPath);
        toast.success(`已写入 Vault 日记：${finalPath}`);
      }
    } finally {
      setSaving(false);
    }
  };

  return (
    <GlassCard
      padding="md"
      className="ambra-draft-generator"
      data-testid="daily-draft-generator"
    >
      <div className="ambra-section-head-row">
        <div>
          <h2 className="ambra-section-title">
            <BookOpenCheck size={15} />
            <span>晚间日记草稿生成器</span>
          </h2>
          <p className="ambra-muted-copy">
            基于 {timelineDate} 的屏幕活动脉络与今日速记生成只读可编辑草稿，确认后写入 Vault。
          </p>
        </div>

        <Button
          size="sm"
          variant="primary"
          icon={<Sparkles size={14} />}
          loading={generating}
          onClick={() => void handleGenerate()}
        >
          一键生成晚间日记草稿
        </Button>
      </div>

      {dailyDraft ? (
        <div className="ambra-draft-preview-wrap" data-testid="daily-draft-preview">
          <div className="ambra-draft-path-row">
            <label className="ambra-field ambra-draft-path-field">
              <span className="ambra-field-label">目标 Vault 路径</span>
              <input
                type="text"
                className="ambra-input ambra-input--sm"
                aria-label="日记保存路径"
                value={targetPath}
                onChange={(e) => setTargetPath(e.target.value)}
              />
            </label>
            <Button
              size="sm"
              variant="primary"
              icon={<FileText size={14} />}
              loading={saving}
              disabled={!dailyDraft.markdown.trim()}
              onClick={() => void handleSaveToVault()}
            >
              写入 Vault 日记
            </Button>
          </div>

          <label className="ambra-field">
            <span className="ambra-field-label">草稿内容（可自由修订后保存）</span>
            <textarea
              className="ambra-draft-textarea"
              aria-label="晚间日记草稿正文"
              rows={10}
              value={dailyDraft.markdown}
              onChange={(e) => setDailyDraftMarkdown(e.target.value)}
            />
          </label>
        </div>
      ) : (
        <p className="ambra-muted-copy">
          点击「一键生成晚间日记草稿」汇总今日专注片段，生成后可先编辑再一键存入日记目录。
        </p>
      )}
    </GlassCard>
  );
};
