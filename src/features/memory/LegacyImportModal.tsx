import React, { useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { CheckCircle2, FolderOpen, Upload } from "lucide-react";
import { Button, Modal, toast } from "../../components";
import type { ImportLegacyReceipt } from "../../lib/types";
import { useMemoryStore } from "../../stores/memoryStore";

export interface LegacyImportModalProps {
  open: boolean;
  onClose: () => void;
}

export const LegacyImportModal: React.FC<LegacyImportModalProps> = ({
  open,
  onClose,
}) => {
  const importLegacyVault = useMemoryStore((s) => s.importLegacyVault);
  const storeError = useMemoryStore((s) => s.error);

  const [sourcePath, setSourcePath] = useState("");
  const [importing, setImporting] = useState(false);
  const [receipt, setReceipt] = useState<ImportLegacyReceipt | null>(null);
  const [localError, setLocalError] = useState<string | null>(null);

  const handlePickFolder = async () => {
    setLocalError(null);
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "选择旧版 Life OS / Obsidian 笔记目录",
      });
      if (typeof selected === "string" && selected.trim()) {
        setSourcePath(selected.trim());
      }
    } catch {
      // Fallback: user can type path directly in input
    }
  };

  const handleImport = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = sourcePath.trim();
    if (!trimmed) {
      setLocalError("请先选择或输入需要导入的文件夹路径");
      return;
    }

    setImporting(true);
    setLocalError(null);
    setReceipt(null);
    try {
      const res = await importLegacyVault(trimmed);
      if (res) {
        setReceipt(res);
        toast.success(
          `导入完成：${res.importedDocs} 篇笔记，提取 ${res.extractedCandidates} 条候选记忆`,
        );
      }
    } finally {
      setImporting(false);
    }
  };

  const handleClose = () => {
    setLocalError(null);
    onClose();
  };

  const errorMessage = localError ?? storeError;

  return (
    <Modal
      open={open}
      onClose={handleClose}
      title="导入旧版笔记 (Life OS / Obsidian)"
      footer={
        <Button variant="ghost" onClick={handleClose}>
          关闭
        </Button>
      }
    >
      <form
        className="ambra-modal-form"
        data-testid="legacy-import-modal"
        onSubmit={(e) => void handleImport(e)}
      >
        <p className="ambra-muted-copy">
          将从外部目录扫描历史日记（日记*/Daily/Stream）与 Persona 档案，跳过带有{" "}
          <code>ai_processing: false</code> 或 <code>#绝密</code>{" "}
          的敏感文档，并将提取结果放入 L2 候选队列供审核。
        </p>

        <div className="ambra-field-row">
          <label className="ambra-field" style={{ flex: 1 }}>
            <span className="ambra-field-label">旧版笔记目录路径</span>
            <input
              type="text"
              className="ambra-input"
              aria-label="旧版笔记目录路径"
              placeholder="例如 D:/LifeOS/Vault"
              value={sourcePath}
              onChange={(e) => setSourcePath(e.target.value)}
            />
          </label>
          <Button
            type="button"
            variant="ghost"
            icon={<FolderOpen size={14} />}
            onClick={() => void handlePickFolder()}
          >
            选择目录
          </Button>
        </div>

        {errorMessage && (
          <div className="ambra-inline-error" role="alert">
            {errorMessage}
          </div>
        )}

        {receipt && (
          <div
            className="ambra-import-receipt"
            data-testid="legacy-import-receipt"
          >
            <div className="ambra-import-receipt-head">
              <CheckCircle2 size={15} />
              <strong>导入回执</strong>
            </div>
            <div className="ambra-import-stats">
              <span className="ambra-import-stat">
                导入文档：<strong>{receipt.importedDocs}</strong>
              </span>
              <span className="ambra-import-stat">
                提取候选：<strong>{receipt.extractedCandidates}</strong>
              </span>
              <span className="ambra-import-stat">
                跳过隐私/重复：<strong>{receipt.skippedCount}</strong>
              </span>
            </div>
          </div>
        )}

        <div className="ambra-modal-form-actions">
          <Button
            type="submit"
            variant="primary"
            icon={<Upload size={14} />}
            loading={importing}
            disabled={sourcePath.trim().length === 0}
          >
            开始导入
          </Button>
        </div>
      </form>
    </Modal>
  );
};
