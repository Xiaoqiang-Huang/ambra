import React, { useEffect, useState } from "react";
import { Plus, ShieldBan, Trash2 } from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import { useScreenSenseStore } from "../../stores/screenSenseStore";
import { useSettingsStore } from "../../stores/settingsStore";

export const PrivacyBlacklistEditor: React.FC = () => {
  const config = useSettingsStore((s) => s.config);
  const loadSettings = useSettingsStore((s) => s.loadSettings);
  const updateSettings = useSettingsStore((s) => s.updateSettings);
  const addBlacklistApp = useScreenSenseStore((s) => s.addBlacklistApp);

  const [newApp, setNewApp] = useState("");
  const [newRegex, setNewRegex] = useState("");
  const [regexError, setRegexError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!config) {
      void loadSettings();
    }
  }, [config, loadSettings]);

  const processBlacklist = config?.screenSense?.processBlacklist ?? [];
  const titleBlacklistRegex = config?.screenSense?.titleBlacklistRegex ?? [];

  const handleAddApp = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newApp.trim();
    if (!trimmed) return;
    setSaving(true);
    try {
      const updated = await addBlacklistApp(trimmed);
      if (updated) {
        setNewApp("");
        toast.success(`已将 ${trimmed} 加入进程黑名单`);
      }
    } finally {
      setSaving(false);
    }
  };

  const handleRemoveApp = async (appName: string) => {
    const nextList = processBlacklist.filter((item) => item !== appName);
    setSaving(true);
    try {
      const updated = await updateSettings({
        screenSense: { processBlacklist: nextList },
      });
      if (updated) {
        toast.info(`已移出进程黑名单：${appName}`);
      }
    } finally {
      setSaving(false);
    }
  };

  const handleAddRegex = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newRegex.trim();
    if (!trimmed) return;

    try {
      // Rust `regex` supports inline flags like `(?i)` which JS `RegExp` rejects;
      // strip valid Rust inline flag groups before syntax-checking with JS RegExp.
      const normalizedForJs = trimmed.replace(/\(\?[imsuxU-]+\)/g, "");
      new RegExp(normalizedForJs);
    } catch (err) {
      setRegexError(
        err instanceof Error ? `正则表达式无效：${err.message}` : "正则表达式无效",
      );
      return;
    }

    if (titleBlacklistRegex.includes(trimmed)) {
      setRegexError("该标题规则已存在");
      return;
    }

    setRegexError(null);
    setSaving(true);
    try {
      const updated = await updateSettings({
        screenSense: {
          titleBlacklistRegex: [...titleBlacklistRegex, trimmed],
        },
      });
      if (updated) {
        setNewRegex("");
        toast.success("已添加窗口标题隐私规则");
      }
    } finally {
      setSaving(false);
    }
  };

  const handleRemoveRegex = async (pattern: string) => {
    const nextList = titleBlacklistRegex.filter((item) => item !== pattern);
    setSaving(true);
    try {
      const updated = await updateSettings({
        screenSense: { titleBlacklistRegex: nextList },
      });
      if (updated) {
        toast.info("已移除窗口标题隐私规则");
      }
    } finally {
      setSaving(false);
    }
  };

  return (
    <GlassCard
      padding="md"
      className="ambra-settings-section ambra-blacklist-editor"
      data-testid="privacy-blacklist-editor"
    >
      <div className="ambra-section-head-row">
        <div>
          <h2 className="ambra-section-title">
            <ShieldBan size={15} />
            <span>三层隐私黑名单保护</span>
          </h2>
          <p className="ambra-muted-copy">
            命中的进程名或窗口标题正则将在调用任何截图 API 前直接阻断（零图像进入内存）。
          </p>
        </div>
      </div>

      <div className="ambra-blacklist-grid">
        {/* Process Blacklist */}
        <div className="ambra-blacklist-column">
          <h3 className="ambra-blacklist-subtitle">进程黑名单（Tier 1）</h3>
          <form className="ambra-field-row" onSubmit={(e) => void handleAddApp(e)}>
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="添加黑名单进程"
              placeholder="例如 keepassxc、bankapp.exe"
              value={newApp}
              onChange={(e) => setNewApp(e.target.value)}
            />
            <Button
              type="submit"
              size="sm"
              variant="ghost"
              disabled={saving || !newApp.trim()}
              icon={<Plus size={13} />}
            >
              添加进程
            </Button>
          </form>

          {processBlacklist.length === 0 ? (
            <p className="ambra-muted-copy">暂无自定义黑名单进程（仍受内置密码管理器规则保护）。</p>
          ) : (
            <ul className="ambra-blacklist-list" data-testid="process-blacklist-items">
              {processBlacklist.map((appName) => (
                <li key={appName} className="ambra-blacklist-item">
                  <span className="ambra-blacklist-token">{appName}</span>
                  <button
                    type="button"
                    className="ambra-icon-btn"
                    aria-label={`移除黑名单进程 ${appName}`}
                    disabled={saving}
                    onClick={() => void handleRemoveApp(appName)}
                  >
                    <Trash2 size={13} />
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>

        {/* Title Regex Blacklist */}
        <div className="ambra-blacklist-column">
          <h3 className="ambra-blacklist-subtitle">窗口标题正则（Tier 2）</h3>
          <form className="ambra-field-row" onSubmit={(e) => void handleAddRegex(e)}>
            <input
              type="text"
              className="ambra-input ambra-input--sm"
              aria-label="添加标题正则"
              placeholder="例如 (?i)(机密|Payroll)"
              value={newRegex}
              onChange={(e) => {
                setNewRegex(e.target.value);
                if (regexError) setRegexError(null);
              }}
            />
            <Button
              type="submit"
              size="sm"
              variant="ghost"
              disabled={saving || !newRegex.trim()}
              icon={<Plus size={13} />}
            >
              添加规则
            </Button>
          </form>

          {regexError && (
            <div className="ambra-inline-error" role="alert">
              {regexError}
            </div>
          )}

          {titleBlacklistRegex.length === 0 ? (
            <p className="ambra-muted-copy">暂无自定义标题正则规则。</p>
          ) : (
            <ul className="ambra-blacklist-list" data-testid="title-regex-items">
              {titleBlacklistRegex.map((pattern) => (
                <li key={pattern} className="ambra-blacklist-item">
                  <code className="ambra-blacklist-token">{pattern}</code>
                  <button
                    type="button"
                    className="ambra-icon-btn"
                    aria-label={`移除标题正则 ${pattern}`}
                    disabled={saving}
                    onClick={() => void handleRemoveRegex(pattern)}
                  >
                    <Trash2 size={13} />
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </GlassCard>
  );
};
