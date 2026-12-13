import React, { useCallback, useEffect, useState } from "react";
import {
  EyeOff,
  FlaskConical,
  Plus,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import {
  formatAmbraError,
  privacyClearAuditLog,
  privacyGetAuditLog,
  privacyTestRedaction,
} from "../../lib/ipc";
import type {
  MaskTextResult,
  PrivacyRedactionConfig,
  RedactionAuditEntry,
} from "../../lib/types";
import { useSettingsStore } from "../../stores/settingsStore";

const DEFAULT_PRIVACY_CONFIG: PrivacyRedactionConfig = {
  enabled: true,
  redactSecrets: true,
  redactPersonal: true,
  imageOcrBlackout: true,
  shapePreserving: true,
  blockPrivateKeys: true,
  customWords: [],
  allowlist: [],
};

const SAMPLE_REDACTION_INPUT =
  "我是张三，手机号 13812345678，邮箱 zhangsan@example.com，本地路径 C:\\Users\\zhangsan\\notes.md，服务器公网 IP 8.8.4.4，测试密钥 sk-proj-abcdefghijklmnop1234567890。";

export const PrivacyRedactionPanel: React.FC = () => {
  const config = useSettingsStore((s) => s.config);
  const loadSettings = useSettingsStore((s) => s.loadSettings);
  const updateSettings = useSettingsStore((s) => s.updateSettings);

  const [saving, setSaving] = useState(false);
  const [newCustomWord, setNewCustomWord] = useState("");
  const [newAllowWord, setNewAllowWord] = useState("");

  const [sampleText, setSampleText] = useState("");
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<MaskTextResult | null>(null);

  const [auditEntries, setAuditEntries] = useState<RedactionAuditEntry[]>([]);
  const [loadingAudit, setLoadingAudit] = useState(false);

  const privacy: PrivacyRedactionConfig = {
    ...DEFAULT_PRIVACY_CONFIG,
    ...(config?.privacy ?? {}),
  };

  const refreshAudit = useCallback(async () => {
    setLoadingAudit(true);
    try {
      const entries = await privacyGetAuditLog();
      setAuditEntries(Array.isArray(entries) ? entries : []);
    } catch {
      // Ignore in mocked/offline views without audit handler
    } finally {
      setLoadingAudit(false);
    }
  }, []);

  useEffect(() => {
    if (!config) {
      void loadSettings();
    }
    void refreshAudit();
  }, [config, loadSettings, refreshAudit]);

  const patchPrivacy = async (
    partial: Partial<PrivacyRedactionConfig>,
    successMsg?: string,
  ) => {
    setSaving(true);
    try {
      const updated = await updateSettings({
        privacy: {
          ...privacy,
          ...partial,
        },
      });
      if (updated && successMsg) {
        toast.success(successMsg);
      }
    } finally {
      setSaving(false);
    }
  };

  const handleAddCustomWord = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newCustomWord.trim();
    if (!trimmed) return;
    if (privacy.customWords.includes(trimmed)) {
      toast.info("该敏感词已在脱敏列表中");
      return;
    }
    await patchPrivacy(
      { customWords: [...privacy.customWords, trimmed] },
      `已添加自定义敏感词：${trimmed}`,
    );
    setNewCustomWord("");
  };

  const handleRemoveCustomWord = async (word: string) => {
    await patchPrivacy(
      { customWords: privacy.customWords.filter((item) => item !== word) },
      `已移除自定义敏感词：${word}`,
    );
  };

  const handleAddAllowWord = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newAllowWord.trim();
    if (!trimmed) return;
    if (privacy.allowlist.includes(trimmed)) {
      toast.info("该词条已在永不脱敏白名单中");
      return;
    }
    await patchPrivacy(
      { allowlist: [...privacy.allowlist, trimmed] },
      `已加入永不脱敏白名单：${trimmed}`,
    );
    setNewAllowWord("");
  };

  const handleRemoveAllowWord = async (word: string) => {
    await patchPrivacy(
      { allowlist: privacy.allowlist.filter((item) => item !== word) },
      `已移出白名单：${word}`,
    );
  };

  const handleRunTest = async () => {
    const input = sampleText.trim();
    if (!input) return;
    setTesting(true);
    try {
      const res = await privacyTestRedaction(input);
      setTestResult(res);
    } catch (err) {
      toast.error(`试测失败：${formatAmbraError(err).message}`);
    } finally {
      setTesting(false);
    }
  };

  const handleClearAudit = async () => {
    try {
      await privacyClearAuditLog();
      setAuditEntries([]);
      toast.info("已清空脱敏审计日志");
    } catch (err) {
      toast.error(`清空失败：${formatAmbraError(err).message}`);
    }
  };

  return (
    <GlassCard
      padding="md"
      className="ambra-settings-section ambra-privacy-shield-panel"
      data-testid="privacy-redaction-panel"
    >
      <div className="ambra-section-head-row">
        <div>
          <h2 className="ambra-section-title">
            {privacy.enabled ? (
              <ShieldCheck size={16} />
            ) : (
              <ShieldAlert size={16} />
            )}
            <span>云端 LLM 隐私脱敏与本地 OCR 涂黑</span>
          </h2>
          <p className="ambra-muted-copy">
            发往非本地云端模型 API 前自动在本地完成双向 HMAC 占位符脱敏与截图敏感文字像素涂黑，回复流式无感还原；本地 Ollama / 127.0.0.1 模型自动跳过。
          </p>
        </div>

        <span
          className={`ambra-chip ${privacy.enabled ? "is-emerald" : "is-amber"}`}
          data-testid="privacy-shield-status-chip"
        >
          {privacy.enabled ? "默认开启 · 保护中" : "已关闭 · 原文直连云端"}
        </span>
      </div>

      {/* Toggles */}
      <div className="ambra-privacy-toggle-grid">
        <label className="ambra-privacy-toggle-item is-primary">
          <input
            type="checkbox"
            checked={privacy.enabled}
            disabled={saving}
            aria-label="启用云端 API 自动隐私脱敏"
            onChange={(e) =>
              void patchPrivacy(
                { enabled: e.target.checked },
                e.target.checked
                  ? "已开启云端 API 自动隐私脱敏"
                  : "已暂停云端 API 自动隐私脱敏",
              )
            }
          />
          <div>
            <strong>云端 API 出站自动脱敏（总开关 · 默认开启）</strong>
            <p>所有云端对话、记忆整理、嵌入与视觉请求发出前自动替换敏感信息，仅在本地内存保存映射表。</p>
          </div>
        </label>

        <label className="ambra-privacy-toggle-item">
          <input
            type="checkbox"
            checked={privacy.redactSecrets}
            disabled={saving || !privacy.enabled}
            aria-label="脱敏 API 密钥与凭证"
            onChange={(e) =>
              void patchPrivacy({ redactSecrets: e.target.checked })
            }
          />
          <div>
            <strong>密钥与凭证脱敏</strong>
            <p>自动识别 API Key、JWT、Bearer Token、连接串与中文密码/口令声明。</p>
          </div>
        </label>

        <label className="ambra-privacy-toggle-item">
          <input
            type="checkbox"
            checked={privacy.redactPersonal}
            disabled={saving || !privacy.enabled}
            aria-label="脱敏个人隐私 PII"
            onChange={(e) =>
              void patchPrivacy({ redactPersonal: e.target.checked })
            }
          />
          <div>
            <strong>个人隐私 PII 脱敏</strong>
            <p>覆盖手机号、GB 11643 校验身份证号、Luhn 银行卡号、邮箱、上下文中文姓名与公网 IP。</p>
          </div>
        </label>

        <label className="ambra-privacy-toggle-item">
          <input
            type="checkbox"
            checked={privacy.imageOcrBlackout}
            disabled={saving || !privacy.enabled}
            aria-label="云端截图本地 OCR 像素涂黑"
            onChange={(e) =>
              void patchPrivacy({ imageOcrBlackout: e.target.checked })
            }
          />
          <div>
            <strong>
              <EyeOff size={13} style={{ display: "inline", marginRight: 4 }} />
              云端图片本地 OCR 像素涂黑（默认开启）
            </strong>
            <p>屏幕感知或对话图片发往云端视觉模型前，调用 Windows 原生本地 OCR 识别并直接涂黑敏感文字像素。</p>
          </div>
        </label>

        <label className="ambra-privacy-toggle-item">
          <input
            type="checkbox"
            checked={privacy.shapePreserving}
            disabled={saving || !privacy.enabled}
            aria-label="启用保形替身"
            onChange={(e) =>
              void patchPrivacy({ shapePreserving: e.target.checked })
            }
          />
          <div>
            <strong>保形替身（路径用户名 & 公网 IP）</strong>
            <p>将系统路径用户名与公网 IP 转为格式合法的匿名替身，避免花括号干扰模型推理。</p>
          </div>
        </label>

        <label className="ambra-privacy-toggle-item">
          <input
            type="checkbox"
            checked={privacy.blockPrivateKeys}
            disabled={saving || !privacy.enabled}
            aria-label="检测到私钥时阻断云端发送"
            onChange={(e) =>
              void patchPrivacy({ blockPrivateKeys: e.target.checked })
            }
          />
          <div>
            <strong>私钥硬阻断（Block）</strong>
            <p>检测到 PEM 私钥块时直接拦截请求，拒绝发送到任何云端接口。</p>
          </div>
        </label>
      </div>

      {/* Custom Words & Allowlist */}
      <div className="ambra-blacklist-grid" style={{ marginTop: 14 }}>
        <div className="ambra-blacklist-column">
          <h3 className="ambra-blacklist-subtitle">自定义敏感词（强制脱敏）</h3>
          <form
            className="ambra-field-row"
            onSubmit={(e) => void handleAddCustomWord(e)}
          >
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="添加自定义敏感词"
              placeholder="例如 真实姓名、公司名、家庭住址"
              value={newCustomWord}
              onChange={(e) => setNewCustomWord(e.target.value)}
            />
            <Button
              type="submit"
              size="sm"
              variant="ghost"
              disabled={saving || !newCustomWord.trim()}
              icon={<Plus size={13} />}
            >
              添加敏感词
            </Button>
          </form>

          {privacy.customWords.length === 0 ? (
            <p className="ambra-muted-copy">暂无自定义敏感词，内置密钥与 PII 规则已自动生效。</p>
          ) : (
            <ul
              className="ambra-blacklist-list"
              data-testid="privacy-custom-words-list"
            >
              {privacy.customWords.map((word) => (
                <li key={word} className="ambra-blacklist-item">
                  <span className="ambra-blacklist-token">{word}</span>
                  <button
                    type="button"
                    className="ambra-icon-btn"
                    aria-label={`移除自定义敏感词 ${word}`}
                    disabled={saving}
                    onClick={() => void handleRemoveCustomWord(word)}
                  >
                    <Trash2 size={13} />
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="ambra-blacklist-column">
          <h3 className="ambra-blacklist-subtitle">永不脱敏白名单（Allowlist）</h3>
          <form
            className="ambra-field-row"
            onSubmit={(e) => void handleAddAllowWord(e)}
          >
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="添加永不脱敏词条"
              placeholder="例如 公开项目名、常用开源包名"
              value={newAllowWord}
              onChange={(e) => setNewAllowWord(e.target.value)}
            />
            <Button
              type="submit"
              size="sm"
              variant="ghost"
              disabled={saving || !newAllowWord.trim()}
              icon={<Plus size={13} />}
            >
              加入白名单
            </Button>
          </form>

          {privacy.allowlist.length === 0 ? (
            <p className="ambra-muted-copy">暂无白名单豁免词条。</p>
          ) : (
            <ul
              className="ambra-blacklist-list"
              data-testid="privacy-allowlist-items"
            >
              {privacy.allowlist.map((word) => (
                <li key={word} className="ambra-blacklist-item">
                  <span className="ambra-blacklist-token">{word}</span>
                  <button
                    type="button"
                    className="ambra-icon-btn"
                    aria-label={`移出白名单 ${word}`}
                    disabled={saving}
                    onClick={() => void handleRemoveAllowWord(word)}
                  >
                    <Trash2 size={13} />
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>

      {/* Live Redaction Tester */}
      <div className="ambra-privacy-tester" data-testid="privacy-redaction-tester">
        <div className="ambra-section-head-row">
          <h3 className="ambra-blacklist-subtitle">
            <FlaskConical size={13} style={{ display: "inline", marginRight: 5 }} />
            实时脱敏试测盒（纯本地运行，不会发出任何网络请求）
          </h3>
          <div className="ambra-field-row">
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setSampleText(SAMPLE_REDACTION_INPUT)}
            >
              填入示例
            </Button>
            <Button
              size="sm"
              variant="primary"
              loading={testing}
              disabled={!sampleText.trim()}
              onClick={() => void handleRunTest()}
            >
              测试脱敏效果
            </Button>
          </div>
        </div>

        <textarea
          className="ambra-input ambra-privacy-textarea"
          rows={3}
          aria-label="输入待试测脱敏文本"
          placeholder="粘贴一段含手机号、邮箱、API Key、路径或敏感词的文本，即时预览发往云端前的脱敏结果..."
          value={sampleText}
          onChange={(e) => setSampleText(e.target.value)}
        />

        {testResult && (
          <div
            className={`ambra-privacy-test-result${testResult.blocked ? " is-blocked" : ""}`}
            data-testid="privacy-test-output"
          >
            {testResult.blocked && (
              <div className="ambra-inline-error" role="alert">
                {testResult.blockReason ?? "检测到高危私钥内容，已阻断云端发送。"}
              </div>
            )}
            <div className="ambra-privacy-result-label">
              发往云端模型的脱敏文本（命中 {testResult.hits.length} 处）：
            </div>
            <pre className="ambra-privacy-preview-code">{testResult.masked}</pre>
            {testResult.hits.length > 0 && (
              <div className="ambra-privacy-hit-badges">
                {testResult.hits.map((hit, idx) => (
                  <span
                    key={`${hit.placeholder}-${idx}`}
                    className={`ambra-chip ${hit.action === "block" ? "is-rose" : "is-purple"}`}
                  >
                    {hit.kind} → {hit.placeholder}
                  </span>
                ))}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Plaintext-free Audit Log */}
      <div className="ambra-privacy-audit" data-testid="privacy-audit-log">
        <div className="ambra-section-head-row">
          <div>
            <h3 className="ambra-blacklist-subtitle">云端脱敏审计日志（零明文落盘）</h3>
            <p className="ambra-muted-copy">
              仅记录最近 100 次云端出站的脱敏计数、OCR 涂黑框数与占位符摘要，绝不记录原始明文。
            </p>
          </div>
          <div className="ambra-field-row">
            <Button
              size="sm"
              variant="ghost"
              loading={loadingAudit}
              icon={<RefreshCw size={13} />}
              onClick={() => void refreshAudit()}
            >
              刷新
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={auditEntries.length === 0}
              onClick={() => void handleClearAudit()}
            >
              清空记录
            </Button>
          </div>
        </div>

        {auditEntries.length === 0 ? (
          <p className="ambra-muted-copy">尚无云端出站脱敏记录（使用云端模型对话或截图分析后将自动显示）。</p>
        ) : (
          <ul className="ambra-privacy-audit-list">
            {auditEntries.slice(0, 12).map((entry, idx) => (
              <li
                key={`${entry.timestamp}-${idx}`}
                className="ambra-privacy-audit-row"
              >
                <span className="ambra-chip is-slate">
                  {entry.slot} · {entry.provider}
                </span>
                <span>
                  文本脱敏 <strong>{entry.maskedCount}</strong> 处
                  {entry.imageBlackoutBoxes > 0 && (
                    <>
                      {" · "}OCR 涂黑 <strong>{entry.imageBlackoutBoxes}</strong> 处
                    </>
                  )}
                  {entry.blocked && " · 已拦截阻断"}
                </span>
                {entry.hints.length > 0 && (
                  <code className="ambra-privacy-audit-hints">
                    {entry.hints.join(", ")}
                  </code>
                )}
              </li>
            ))}
          </ul>
        )}
      </div>
    </GlassCard>
  );
};
