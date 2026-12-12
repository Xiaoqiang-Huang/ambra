import React, { useState } from "react";
import { Download, RefreshCw, Sparkles } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import { useMemoryStore } from "../../stores/memoryStore";
import { CORE_SLOT_META, formatIsoTimestamp } from "./constants";

export const MentalModelPanel: React.FC = () => {
  const mentalModel = useMemoryStore((s) => s.mentalModel);
  const loadMentalModel = useMemoryStore((s) => s.loadMentalModel);
  const exportOverviewMd = useMemoryStore((s) => s.exportOverviewMd);

  const [refreshing, setRefreshing] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [lastExportedPath, setLastExportedPath] = useState<string | null>(null);

  const handleRefresh = async () => {
    setRefreshing(true);
    try {
      await loadMentalModel();
    } finally {
      setRefreshing(false);
    }
  };

  const handleExport = async () => {
    setExporting(true);
    try {
      const receipt = await exportOverviewMd();
      if (receipt) {
        setLastExportedPath(receipt.exportedPath);
        toast.success(`已导出只读镜像：${receipt.exportedPath}`);
      }
    } finally {
      setExporting(false);
    }
  };

  return (
    <section className="ambra-mental-panel" data-testid="mental-model-panel">
      <div className="ambra-section-head-row">
        <div>
          <h2 className="ambra-section-title">
            <Sparkles size={15} />
            <span>L0 核心工作记忆槽位 & 动态心智模型</span>
          </h2>
          <p className="ambra-muted-copy">
            四个常驻槽位在每次对话时零延迟注入；只读镜像导出包含{" "}
            <code>ai_processing: false</code> 前置标记，避免循环回灌。
          </p>
        </div>
        <div className="ambra-mental-actions">
          <Button
            size="sm"
            variant="ghost"
            icon={<RefreshCw size={13} />}
            loading={refreshing}
            onClick={() => void handleRefresh()}
          >
            刷新模型
          </Button>
          <Button
            size="sm"
            variant="primary"
            icon={<Download size={13} />}
            loading={exporting}
            onClick={() => void handleExport()}
          >
            导出只读 Self-Overview.md
          </Button>
        </div>
      </div>

      {lastExportedPath && (
        <div
          className="ambra-export-banner"
          data-testid="mental-export-feedback"
        >
          已生成只读记忆镜像：<strong>{lastExportedPath}</strong>
        </div>
      )}

      {!mentalModel ? (
        <GlassCard padding="md" className="ambra-memory-empty">
          <p className="ambra-muted-copy">
            尚未加载动态心智模型，点击“刷新模型”从本地数据库读取。
          </p>
        </GlassCard>
      ) : (
        <>
          <div className="ambra-mental-blocks">
            {mentalModel.blocks.map((block) => {
              const meta = CORE_SLOT_META[block.slot];
              const used = block.content.length;
              const pct =
                block.maxChars > 0
                  ? Math.min(100, Math.round((used / block.maxChars) * 100))
                  : 0;
              return (
                <GlassCard
                  key={block.slot}
                  padding="md"
                  className="ambra-mental-block-card"
                  data-testid={`core-block-${block.slot}`}
                >
                  <div className="ambra-mental-block-head">
                    <div>
                      <h3 className="ambra-mental-block-title">
                        {meta?.title ?? block.slot}
                      </h3>
                      {meta?.desc && (
                        <p className="ambra-slot-desc">{meta.desc}</p>
                      )}
                    </div>
                    <span className="ambra-actr-pill">
                      {used} / {block.maxChars} 字 ({pct}%)
                    </span>
                  </div>
                  <div className="ambra-mental-block-body">
                    {block.content.trim() ? (
                      <p className="ambra-mental-block-text">{block.content}</p>
                    ) : (
                      <p className="ambra-muted-copy">（当前槽位为空）</p>
                    )}
                  </div>
                  <div className="ambra-mental-block-foot">
                    更新于 {formatIsoTimestamp(block.updatedAt)}
                  </div>
                </GlassCard>
              );
            })}
          </div>

          <GlassCard padding="md" className="ambra-mental-markdown-card">
            <div className="ambra-mental-block-head">
              <h3 className="ambra-mental-block-title">
                心智模型全景 Markdown 预览
              </h3>
              <span className="ambra-muted-copy">
                同步时间：{formatIsoTimestamp(mentalModel.updatedAt)}
              </span>
            </div>
            <pre
              className="ambra-mental-markdown"
              data-testid="mental-model-markdown"
            >
              {mentalModel.markdown || "（暂无心智模型 Markdown 摘要）"}
            </pre>
          </GlassCard>
        </>
      )}
    </section>
  );
};
