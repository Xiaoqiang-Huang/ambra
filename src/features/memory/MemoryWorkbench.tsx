import React, { useEffect, useState } from "react";
import {
  Brain,
  Download,
  FileUp,
  HeartHandshake,
  Layers,
  Sparkles,
  X,
} from "lucide-react";
import { Button, Modal, toast } from "../../components";
import type { PersonaMemoryDto } from "../../lib/types";
import { useMemoryStore } from "../../stores/memoryStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { LifeInterviewPanel } from "../onboarding/LifeInterviewPanel";
import { CandidateReviewQueue } from "./CandidateReviewQueue";
import { EvolutionTimeline } from "./EvolutionTimeline";
import { LegacyImportModal } from "./LegacyImportModal";
import { MemoryAtlas } from "./MemoryAtlas";
import { MentalModelPanel } from "./MentalModelPanel";

export type MemoryWorkbenchTab = "atlas" | "candidates" | "mental-model";

export interface MemoryWorkbenchProps {
  initialTab?: MemoryWorkbenchTab;
  onOpenSourceNote?: (docPath: string) => void;
}

export const MemoryWorkbench: React.FC<MemoryWorkbenchProps> = ({
  initialTab = "atlas",
  onOpenSourceNote,
}) => {
  const pendingCount = useMemoryStore((s) => s.pendingCount);
  const error = useMemoryStore((s) => s.error);
  const clearError = useMemoryStore((s) => s.clearError);
  const loadMemories = useMemoryStore((s) => s.loadMemories);
  const loadCandidates = useMemoryStore((s) => s.loadCandidates);
  const loadMentalModel = useMemoryStore((s) => s.loadMentalModel);
  const loadEvolutionChain = useMemoryStore((s) => s.loadEvolutionChain);
  const clearEvolutionChain = useMemoryStore((s) => s.clearEvolutionChain);
  const exportOverviewMd = useMemoryStore((s) => s.exportOverviewMd);
  const subscribeCandidateEvents = useMemoryStore(
    (s) => s.subscribeCandidateEvents,
  );
  const lifeInterviewCompleted = useSettingsStore(
    (s) => s.config?.lifeInterviewCompleted ?? false,
  );

  const [subTab, setSubTab] = useState<MemoryWorkbenchTab>(initialTab);
  const [importModalOpen, setImportModalOpen] = useState(false);
  const [interviewModalOpen, setInterviewModalOpen] = useState(false);
  const [evolutionOpen, setEvolutionOpen] = useState(false);
  const [evolutionTitle, setEvolutionTitle] = useState<string | undefined>(
    undefined,
  );
  const [evolutionLoading, setEvolutionLoading] = useState(false);
  const [exporting, setExporting] = useState(false);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    void loadMemories();
    void loadCandidates("pending");
    void loadMentalModel();

    void subscribeCandidateEvents().then((stop) => {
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
  }, [loadCandidates, loadMemories, loadMentalModel, subscribeCandidateEvents]);

  const handleInspectEvolution = async (memory: PersonaMemoryDto) => {
    setEvolutionTitle(memory.title);
    setEvolutionOpen(true);
    setEvolutionLoading(true);
    try {
      await loadEvolutionChain(memory.id);
    } finally {
      setEvolutionLoading(false);
    }
  };

  const handleCloseEvolution = () => {
    setEvolutionOpen(false);
    setEvolutionTitle(undefined);
    clearEvolutionChain();
  };

  const handleExportOverview = async () => {
    setExporting(true);
    try {
      const receipt = await exportOverviewMd();
      if (receipt) {
        toast.success(`已导出只读镜像：${receipt.exportedPath}`);
      }
    } finally {
      setExporting(false);
    }
  };

  return (
    <article
      className="ambra-gallery-paper ambra-memory-workbench"
      data-testid="memory-workbench"
    >
      <header className="ambra-memory-header">
        <div>
          <div className="ambra-chip is-purple">
            <Brain size={12} />
            <span>Ambra 五维人格记忆 · M2</span>
          </div>
          <h1 className="ambra-paper-title">五维记忆与演化工作台</h1>
          <p className="ambra-muted-copy">
            融合 RRF 混合召回、ACT-R 记忆激活权重、双时态演化链与不可逆防诈尸墓碑保护。
          </p>
        </div>

        <div className="ambra-memory-toolbar">
          <Button
            size="sm"
            variant="ghost"
            icon={<HeartHandshake size={14} />}
            onClick={() => setInterviewModalOpen(true)}
          >
            {lifeInterviewCompleted ? "更新人生深访" : "开启人生深访"}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={<FileUp size={14} />}
            onClick={() => setImportModalOpen(true)}
          >
            导入旧版笔记
          </Button>
          <Button
            size="sm"
            variant="primary"
            icon={<Download size={14} />}
            loading={exporting}
            onClick={() => void handleExportOverview()}
          >
            导出 Self-Overview.md
          </Button>
        </div>
      </header>

      {error && (
        <div className="ambra-inline-error ambra-memory-error" role="alert">
          <span>{error}</span>
          <button
            type="button"
            className="ambra-icon-btn"
            aria-label="关闭错误提示"
            onClick={clearError}
          >
            <X size={14} />
          </button>
        </div>
      )}

      <div
        className="ambra-memory-subtabs"
        role="tablist"
        aria-label="记忆模块子视图"
      >
        <button
          type="button"
          role="tab"
          aria-selected={subTab === "atlas"}
          className={`ambra-memory-subtab${subTab === "atlas" ? " is-active" : ""}`}
          onClick={() => setSubTab("atlas")}
        >
          <Layers size={14} />
          <span>五维记忆图谱</span>
        </button>

        <button
          type="button"
          role="tab"
          aria-selected={subTab === "candidates"}
          className={`ambra-memory-subtab${subTab === "candidates" ? " is-active" : ""}`}
          onClick={() => setSubTab("candidates")}
        >
          <Sparkles size={14} />
          <span>L2 候选审核 ({pendingCount})</span>
        </button>

        <button
          type="button"
          role="tab"
          aria-selected={subTab === "mental-model"}
          className={`ambra-memory-subtab${subTab === "mental-model" ? " is-active" : ""}`}
          onClick={() => setSubTab("mental-model")}
        >
          <Brain size={14} />
          <span>动态心智模型</span>
        </button>
      </div>

      <div className="ambra-memory-stage">
        {subTab === "atlas" && (
          <MemoryAtlas
            onInspectEvolution={(memory) => void handleInspectEvolution(memory)}
            onOpenSourceNote={onOpenSourceNote}
          />
        )}
        {subTab === "candidates" && (
          <CandidateReviewQueue onOpenSourceNote={onOpenSourceNote} />
        )}
        {subTab === "mental-model" && <MentalModelPanel />}
      </div>

      <EvolutionTimeline
        open={evolutionOpen}
        onClose={handleCloseEvolution}
        focusTitle={evolutionTitle}
        loading={evolutionLoading}
      />

      <LegacyImportModal
        open={importModalOpen}
        onClose={() => setImportModalOpen(false)}
      />

      <Modal
        open={interviewModalOpen}
        onClose={() => setInterviewModalOpen(false)}
        title="人生初遇深访 · 沉淀至五维记忆库"
        className="ambra-interview-modal"
      >
        <LifeInterviewPanel
          mode="modal"
          onSkip={() => setInterviewModalOpen(false)}
          onComplete={() => setInterviewModalOpen(false)}
        />
      </Modal>
    </article>
  );
};
