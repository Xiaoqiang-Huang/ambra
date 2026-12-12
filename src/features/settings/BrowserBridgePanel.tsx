import React, { useEffect, useState } from "react";
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  Globe,
  RefreshCw,
  ShieldCheck,
} from "lucide-react";
import { Button, GlassCard, toast } from "../../components";
import {
  bridgeGetConnectionInfo,
  bridgeRegenerateToken,
  formatAmbraError,
} from "../../lib/ipc";
import type { BridgeConnectionInfo } from "../../lib/types";
import { useSettingsStore } from "../../stores/settingsStore";

const MIN_BRIDGE_PORT = 1024;
const MAX_BRIDGE_PORT = 65535;
const DEFAULT_BRIDGE_PORT = 27183;

function maskToken(token: string): string {
  if (!token) return "••••••••";
  return "•".repeat(Math.max(12, Math.min(24, token.length)));
}

async function copyTextToClipboard(value: string): Promise<boolean> {
  if (!value) return false;
  if (
    typeof navigator !== "undefined" &&
    navigator.clipboard &&
    typeof navigator.clipboard.writeText === "function"
  ) {
    try {
      await navigator.clipboard.writeText(value);
      return true;
    } catch {
      // Fallback below
    }
  }
  if (typeof document !== "undefined") {
    try {
      const textarea = document.createElement("textarea");
      textarea.value = value;
      textarea.setAttribute("readonly", "true");
      textarea.style.position = "fixed";
      textarea.style.opacity = "0";
      document.body.appendChild(textarea);
      textarea.select();
      const copied = document.execCommand("copy");
      document.body.removeChild(textarea);
      return copied;
    } catch {
      return false;
    }
  }
  return false;
}

export const BrowserBridgePanel: React.FC = () => {
  const config = useSettingsStore((s) => s.config);
  const settingsLoading = useSettingsStore((s) => s.loading);
  const loadSettings = useSettingsStore((s) => s.loadSettings);
  const updateSettings = useSettingsStore((s) => s.updateSettings);

  const bridgeEnabled = config?.browserBridge?.enabled ?? true;
  const configuredPort = config?.browserBridge?.port ?? DEFAULT_BRIDGE_PORT;

  const [connectionInfo, setConnectionInfo] =
    useState<BridgeConnectionInfo | null>(null);
  const [loadingInfo, setLoadingInfo] = useState(false);
  const [regenerating, setRegenerating] = useState(false);
  const [showToken, setShowToken] = useState(false);
  const [portInput, setPortInput] = useState(String(configuredPort));
  const [portError, setPortError] = useState<string | null>(null);
  const [bridgeError, setBridgeError] = useState<string | null>(null);
  const [copiedField, setCopiedField] = useState<"endpoint" | "token" | null>(
    null,
  );

  const fetchBridgeInfo = async () => {
    setLoadingInfo(true);
    setBridgeError(null);
    try {
      const info = await bridgeGetConnectionInfo();
      setConnectionInfo(info);
    } catch (err) {
      setBridgeError(formatAmbraError(err).message);
    } finally {
      setLoadingInfo(false);
    }
  };

  useEffect(() => {
    if (!config) {
      void loadSettings();
    }
    void fetchBridgeInfo();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    setPortInput(String(configuredPort));
  }, [configuredPort]);

  const effectiveEndpoint =
    connectionInfo?.endpoint || `http://127.0.0.1:${configuredPort}`;
  const effectiveToken = connectionInfo?.token ?? "";
  const isRunning = Boolean(connectionInfo?.running);

  const handleToggleEnabled = async () => {
    setBridgeError(null);
    const updated = await updateSettings({
      browserBridge: { enabled: !bridgeEnabled },
    });
    if (updated) {
      toast.info(
        updated.browserBridge.enabled
          ? "已启用浏览器扩展本地桥接（重启或重绑后生效）"
          : "已禁用浏览器扩展本地桥接",
      );
      await fetchBridgeInfo();
    }
  };

  const handleSavePort = async (e: React.FormEvent) => {
    e.preventDefault();
    const parsed = Number(portInput.trim());
    if (
      !Number.isInteger(parsed) ||
      parsed < MIN_BRIDGE_PORT ||
      parsed > MAX_BRIDGE_PORT
    ) {
      setPortError(`端口必须为 ${MIN_BRIDGE_PORT}–${MAX_BRIDGE_PORT} 之间的整数`);
      return;
    }
    setPortError(null);
    setBridgeError(null);
    const updated = await updateSettings({
      browserBridge: { port: parsed },
    });
    if (updated) {
      toast.success(`桥接端口已更新为 ${updated.browserBridge.port}`);
      await fetchBridgeInfo();
    }
  };

  const handleCopy = async (field: "endpoint" | "token", value: string) => {
    if (!value) {
      toast.error(field === "token" ? "暂无可复制的配对令牌" : "暂无可复制的端点地址");
      return;
    }
    const ok = await copyTextToClipboard(value);
    if (ok) {
      setCopiedField(field);
      toast.success(field === "token" ? "已复制配对令牌" : "已复制端点地址");
      window.setTimeout(() => {
        setCopiedField((prev) => (prev === field ? null : prev));
      }, 1500);
    } else {
      toast.error("复制到剪贴板失败");
    }
  };

  const handleRegenerateToken = async () => {
    setRegenerating(true);
    setBridgeError(null);
    try {
      const res = await bridgeRegenerateToken();
      setConnectionInfo((prev) => ({
        running: prev?.running ?? bridgeEnabled,
        endpoint: res.endpoint || effectiveEndpoint,
        token: res.token,
      }));
      toast.success("已重新生成浏览器扩展配对令牌，旧令牌已失效");
    } catch (err) {
      setBridgeError(formatAmbraError(err).message);
    } finally {
      setRegenerating(false);
    }
  };

  return (
    <GlassCard
      padding="md"
      className="ambra-settings-section ambra-bridge-panel"
      data-testid="browser-bridge-panel"
    >
      <div className="ambra-section-head-row">
        <div>
          <h2 className="ambra-section-title">
            <Globe size={15} />
            <span>浏览器扩展本地桥接（127.0.0.1 HTTP Bridge）</span>
          </h2>
          <p className="ambra-muted-copy">
            兼容 Chrome / Edge 网页划词与 AI 对话采集扩展，仅绑定本机回环地址并通过 OS Keyring 随机令牌鉴权。
          </p>
        </div>

        <div className="ambra-console-toggle-wrap">
          <span
            className={`ambra-console-state-pill ${isRunning ? "is-active" : "is-off"}`}
            data-testid="bridge-status-badge"
          >
            <span
              className={`ambra-status-dot ${isRunning ? "is-active" : "is-off"}`}
            />
            <span>{isRunning ? "运行中" : "未启动"}</span>
          </span>
          <button
            type="button"
            role="switch"
            aria-checked={bridgeEnabled}
            aria-label="启用浏览器扩展桥接"
            className={`ambra-switch${bridgeEnabled ? " is-on" : ""}`}
            data-testid="bridge-enabled-toggle"
            disabled={settingsLoading}
            onClick={() => void handleToggleEnabled()}
          >
            <span className="ambra-switch-thumb" />
          </button>
        </div>
      </div>

      {bridgeError && (
        <div className="ambra-inline-error" role="alert">
          {bridgeError}
        </div>
      )}

      <div className="ambra-bridge-grid">
        <div className="ambra-bridge-field-card">
          <span className="ambra-field-label">本地监听端点 (Endpoint)</span>
          <div className="ambra-bridge-code-row">
            <code className="ambra-bridge-code" data-testid="bridge-endpoint-value">
              {effectiveEndpoint}
            </code>
            <Button
              size="sm"
              variant="ghost"
              icon={
                copiedField === "endpoint" ? (
                  <Check size={13} />
                ) : (
                  <Copy size={13} />
                )
              }
              onClick={() => void handleCopy("endpoint", effectiveEndpoint)}
            >
              {copiedField === "endpoint" ? "已复制" : "复制端点"}
            </Button>
          </div>
        </div>

        <div className="ambra-bridge-field-card">
          <span className="ambra-field-label">配对令牌 (Bearer / X-LifeOS-Token)</span>
          <div className="ambra-bridge-code-row">
            <code className="ambra-bridge-code" data-testid="bridge-token-value">
              {showToken
                ? effectiveToken || "未生成"
                : maskToken(effectiveToken)}
            </code>
            <Button
              size="sm"
              variant="ghost"
              aria-label={showToken ? "隐藏配对令牌" : "显示配对令牌"}
              icon={showToken ? <EyeOff size={13} /> : <Eye size={13} />}
              onClick={() => setShowToken((v) => !v)}
            >
              {showToken ? "隐藏" : "显示"}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={!effectiveToken}
              icon={
                copiedField === "token" ? (
                  <Check size={13} />
                ) : (
                  <Copy size={13} />
                )
              }
              onClick={() => void handleCopy("token", effectiveToken)}
            >
              {copiedField === "token" ? "已复制" : "复制令牌"}
            </Button>
          </div>
        </div>
      </div>

      <form
        className="ambra-bridge-port-form"
        noValidate
        onSubmit={(e) => void handleSavePort(e)}
      >
        <label className="ambra-field ambra-bridge-port-field">
          <span className="ambra-field-label">
            监听端口（{MIN_BRIDGE_PORT}–{MAX_BRIDGE_PORT}）
          </span>
          <input
            type="number"
            className="ambra-input ambra-input--sm"
            aria-label="桥接端口"
            min={MIN_BRIDGE_PORT}
            max={MAX_BRIDGE_PORT}
            value={portInput}
            onChange={(e) => {
              setPortInput(e.target.value);
              if (portError) setPortError(null);
            }}
          />
        </label>
        <Button
          type="submit"
          size="sm"
          variant="ghost"
          loading={settingsLoading}
        >
          保存端口
        </Button>
        <Button
          size="sm"
          variant="ghost"
          icon={<RefreshCw size={13} />}
          loading={loadingInfo}
          onClick={() => void fetchBridgeInfo()}
        >
          刷新状态
        </Button>
        <Button
          size="sm"
          variant="primary"
          icon={<RefreshCw size={13} />}
          loading={regenerating}
          onClick={() => void handleRegenerateToken()}
        >
          重新生成配对令牌
        </Button>
      </form>

      {portError && (
        <div className="ambra-inline-error" role="alert">
          {portError}
        </div>
      )}

      <div className="ambra-bridge-guide" data-testid="bridge-pairing-guide">
        <div className="ambra-bridge-guide-title">
          <ShieldCheck size={15} />
          <span>Chrome / Edge 扩展配对步骤</span>
        </div>
        <ol className="ambra-bridge-guide-steps">
          <li>
            打开 <code>chrome://extensions</code> 或 <code>edge://extensions</code>，开启右上角「开发者模式」，点击「加载已解压的扩展程序」并选择扩展目录。
          </li>
          <li>
            确认上方状态显示「运行中」，点击「复制端点」与「复制令牌」粘贴到扩展设置中完成配对。
          </li>
          <li>
            首次连接时若浏览器提示是否允许访问本机设备或本地网络，请选择「允许」。支持保存 AI 对话（<code>POST /v1/conversations</code>）与网页划词高亮（<code>POST /v1/highlights</code>）至当前 Vault。
          </li>
        </ol>
      </div>
    </GlassCard>
  );
};
