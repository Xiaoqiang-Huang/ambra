"use strict";

const DEFAULTS = {
  endpoint: "http://127.0.0.1:27183",
  token: "",
  projects: [],
  selectedProjectByPlatform: {},
  retainRawSnapshot: true,
  redactSecrets: true
};

const state = {
  mode: "conversation",
  config: { ...DEFAULTS },
  capture: null,
  highlight: { url: "", title: "", selectionText: "" },
  tab: null,
  busy: false
};

const LOOPBACK_TARGET_ADDRESS_SPACE = (() => {
  try {
    const probe = new Request("http://127.0.0.1/", { targetAddressSpace: "loopback" });
    return probe.targetAddressSpace === "loopback" ? "loopback" : "local";
  } catch {
    return "local";
  }
})();
const BRIDGE_TIMEOUT_MS = 18_000;

const elements = {};

document.addEventListener("DOMContentLoaded", () => {
  for (const id of [
    "headerTitle",
    "bridgeBadge",
    "tabConversation",
    "tabHighlight",
    "conversationPane",
    "highlightPane",
    "platformMark",
    "conversationTitle",
    "conversationMeta",
    "refreshCapture",
    "projectSelect",
    "showCreateProject",
    "createProjectForm",
    "newProjectName",
    "newProjectGoal",
    "cancelCreateProject",
    "createProject",
    "redactSecrets",
    "retainRawSnapshot",
    "highlightPageTitle",
    "highlightPageUrl",
    "refreshHighlight",
    "highlightText",
    "highlightAnnotation",
    "highlightTags",
    "endpoint",
    "token",
    "connect",
    "message",
    "download",
    "save"
  ]) {
    elements[id] = document.getElementById(id);
  }
  bindEvents();
  void initialize();
});

async function initialize() {
  state.config = { ...DEFAULTS, ...(await chrome.storage.local.get(Object.keys(DEFAULTS))) };
  elements.endpoint.value = normalizeEndpoint(state.config.endpoint);
  elements.token.value = state.config.token || "";
  elements.redactSecrets.checked = state.config.redactSecrets !== false;
  elements.retainRawSnapshot.checked = state.config.retainRawSnapshot !== false;
  [state.tab] = await chrome.tabs.query({ active: true, currentWindow: true });

  await Promise.all([captureCurrentPage(), captureCurrentSelection()]);
  if (!state.capture?.ok && state.highlight.selectionText) {
    setMode("highlight");
  } else {
    setMode("conversation");
  }

  renderProjects();
  if (state.config.token) await refreshProjects(false);
  else await detectBridge();
}

function bindEvents() {
  elements.tabConversation.addEventListener("click", () => setMode("conversation"));
  elements.tabHighlight.addEventListener("click", () => {
    setMode("highlight");
    if (!elements.highlightText.value.trim()) void captureCurrentSelection();
  });
  elements.refreshCapture.addEventListener("click", () => void captureCurrentPage());
  elements.refreshHighlight.addEventListener("click", () => void captureCurrentSelection());
  elements.highlightText.addEventListener("input", () => renderHighlightActions());
  elements.connect.addEventListener("click", () => void refreshProjects(true));
  elements.save.addEventListener("click", () => {
    if (state.mode === "highlight") void saveHighlightToLifeOS();
    else void saveToLifeOS();
  });
  elements.download.addEventListener("click", () => {
    if (state.mode === "highlight") void downloadHighlightMarkdown();
    else void downloadCapture();
  });
  elements.showCreateProject.addEventListener("click", () => {
    elements.createProjectForm.hidden = false;
    elements.newProjectName.focus();
  });
  elements.cancelCreateProject.addEventListener("click", () => {
    elements.createProjectForm.hidden = true;
  });
  elements.createProject.addEventListener("click", () => void createProject());
  elements.projectSelect.addEventListener("change", () => void persistProjectSelection());
  elements.redactSecrets.addEventListener("change", () => void persistOptions());
  elements.retainRawSnapshot.addEventListener("change", () => void persistOptions());
  elements.token.addEventListener("input", () => {
    const value = elements.token.value.trim();
    if (!value.startsWith("{")) return;
    try {
      const parsed = JSON.parse(value);
      if (parsed.endpoint) elements.endpoint.value = normalizeEndpoint(parsed.endpoint);
      if (parsed.token) elements.token.value = String(parsed.token);
      setMessage("已识别连接 JSON，点击“连接并刷新项目”。");
    } catch {
      // The user may still be typing or pasting.
    }
  });
}

function setMode(mode) {
  state.mode = mode === "highlight" ? "highlight" : "conversation";
  const isHighlight = state.mode === "highlight";
  elements.tabConversation.classList.toggle("is-active", !isHighlight);
  elements.tabConversation.setAttribute("aria-selected", String(!isHighlight));
  elements.tabHighlight.classList.toggle("is-active", isHighlight);
  elements.tabHighlight.setAttribute("aria-selected", String(isHighlight));
  elements.conversationPane.hidden = isHighlight;
  elements.highlightPane.hidden = !isHighlight;
  elements.headerTitle.textContent = isHighlight ? "网页划线摘录" : "保存网页 AI 会话";
  elements.download.textContent = isHighlight ? "下载 Markdown" : "下载 JSON";
  if (isHighlight) renderHighlightActions();
  else renderCapture();
}

async function captureCurrentPage() {
  if (!state.tab?.id) {
    setMessage("没有可采集的活动标签页。", "error");
    return;
  }
  setBusy(true);
  setMessage("正在读取当前网页中的可见对话…");
  try {
    let result;
    try {
      result = await chrome.tabs.sendMessage(state.tab.id, { type: "lifeos.capture" });
    } catch {
      await chrome.scripting.executeScript({
        target: { tabId: state.tab.id },
        files: ["extractors.js", "content.js"]
      });
      result = await chrome.tabs.sendMessage(state.tab.id, { type: "lifeos.capture" });
    }
    if (!result?.ok) throw new Error(result?.error || "没有识别到网页 AI 对话。");
    state.capture = result;
    renderCapture();
    setMessage(result.warning || "已读取当前网页中的可见对话，请核对数量后保存。", result.warning ? "" : "success");
  } catch (error) {
    state.capture = null;
    renderCapture();
    if (state.mode === "conversation") {
      setMessage(error instanceof Error ? error.message : "网页会话读取失败。", "error");
    }
  } finally {
    setBusy(false);
  }
}

async function captureCurrentSelection() {
  if (!state.tab?.id) return;
  let picked = {
    selectionText: "",
    title: String(state.tab.title || "").trim(),
    url: String(state.tab.url || "").trim()
  };

  try {
    const res = await chrome.tabs.sendMessage(state.tab.id, { type: "lifeos.captureSelection" });
    if (res) {
      picked = {
        selectionText: String(res.selectionText || "").trim(),
        title: String(res.title || picked.title).trim(),
        url: String(res.url || picked.url).trim()
      };
    }
  } catch {
    try {
      const results = await chrome.scripting.executeScript({
        target: { tabId: state.tab.id },
        func: () => ({
          selectionText: String(window.getSelection?.()?.toString?.() || "").trim(),
          title: String(document.title || "").trim(),
          url: String(location.href || "").trim()
        })
      });
      const res = results?.[0]?.result;
      if (res) picked = res;
    } catch {
      // Restricted page (e.g. chrome://) falls back to manual textarea.
    }
  }

  state.highlight = picked;
  elements.highlightPageTitle.textContent = picked.title || "任意网页划线摘录";
  elements.highlightPageUrl.textContent = picked.url || "自动写入 Stream/ 与 Raw Inbox";
  if (picked.selectionText) {
    elements.highlightText.value = picked.selectionText;
  }
  renderHighlightActions();
}

function renderHighlightActions() {
  if (state.mode !== "highlight") return;
  const hasText = Boolean(elements.highlightText.value.trim());
  elements.save.disabled = state.busy || !hasText;
  elements.download.disabled = state.busy || !hasText;
}

function renderCapture() {
  if (state.mode === "highlight") {
    renderHighlightActions();
    return;
  }
  const result = state.capture;
  const conversation = result?.conversation;
  const platform = result?.platform?.label || "网页 AI";
  const messages = conversation?.messages || [];
  elements.platformMark.textContent = platform.slice(0, 2).toUpperCase();
  elements.conversationTitle.textContent = conversation?.session?.title || "未识别到会话";
  const users = messages.filter((message) => message.role === "user").length;
  const assistants = messages.filter((message) => message.role === "assistant").length;
  const incompleteConversation = result?.mode !== "selection" && messages.length > 0 && (!users || !assistants);
  elements.conversationMeta.textContent = messages.length
    ? `${platform} · ${messages.length} 个节点 · 用户 ${users} / AI ${assistants}${result.mode === "selection" ? " · 选中范围" : ""}`
    : "请打开网页 AI 会话后重试";
  elements.save.disabled = !messages.length || incompleteConversation;
  elements.download.disabled = !messages.length;
  renderProjects();
}

async function refreshProjects(showSuccess) {
  const connection = readConnection();
  if (!connection.token) {
    setBridge("未连接", "error");
    setMessage("请粘贴 Life OS 设置中的连接信息。", "error");
    return;
  }
  setBusy(true);
  try {
    const response = await bridgeFetch("/v1/projects", { method: "GET" }, connection);
    state.config.endpoint = connection.endpoint;
    state.config.token = connection.token;
    state.config.projects = Array.isArray(response.projects) ? response.projects : [];
    await chrome.storage.local.set({
      endpoint: connection.endpoint,
      token: connection.token,
      projects: state.config.projects
    });
    renderProjects();
    setBridge("已连接", "ready");
    if (showSuccess) setMessage(`已连接 Life OS，读取到 ${state.config.projects.length} 个项目。`, "success");
  } catch (error) {
    setBridge("连接失败", "error");
    setMessage(`${error instanceof Error ? error.message : "连接失败"}；仍可下载本地备份文件。`, "error");
  } finally {
    setBusy(false);
  }
}

async function detectBridge() {
  const endpoint = normalizeEndpoint(elements.endpoint.value);
  try {
    const response = await localBridgeFetch(`${endpoint}/v1/status`, { method: "GET" });
    if (!response.ok) throw new Error();
    setBridge("桥已运行", "idle");
    setMessage("已检测到 Life OS。请在设置中复制扩展连接信息，再粘贴到下方。");
  } catch (error) {
    setBridge("桥未运行", "error");
    setMessage(bridgeConnectionError(error), "error");
  }
}

function renderProjects() {
  const select = elements.projectSelect;
  const current = select.value;
  select.replaceChildren();
  const platformId = state.capture?.platform?.id || "web-ai";
  const preferred = state.config.selectedProjectByPlatform?.[platformId] || current;
  if (!state.config.projects.length) {
    const option = document.createElement("option");
    option.value = "";
    option.textContent = "连接 Life OS 后选择项目";
    select.append(option);
    select.disabled = true;
    return;
  }
  select.disabled = false;
  for (const project of state.config.projects) {
    const option = document.createElement("option");
    option.value = String(project.id);
    option.textContent = String(project.name);
    select.append(option);
  }
  if (state.config.projects.some((project) => String(project.id) === preferred)) select.value = preferred;
}

async function persistProjectSelection() {
  const platformId = state.capture?.platform?.id || "web-ai";
  state.config.selectedProjectByPlatform = {
    ...(state.config.selectedProjectByPlatform || {}),
    [platformId]: elements.projectSelect.value
  };
  await chrome.storage.local.set({ selectedProjectByPlatform: state.config.selectedProjectByPlatform });
}

async function persistOptions() {
  state.config.redactSecrets = elements.redactSecrets.checked;
  state.config.retainRawSnapshot = elements.retainRawSnapshot.checked;
  await chrome.storage.local.set({
    redactSecrets: state.config.redactSecrets,
    retainRawSnapshot: state.config.retainRawSnapshot
  });
}

async function createProject() {
  const name = elements.newProjectName.value.trim();
  if (!name) {
    setMessage("请输入项目名称。", "error");
    return;
  }
  setBusy(true);
  try {
    const response = await bridgeFetch("/v1/projects", {
      method: "POST",
      body: JSON.stringify({
        name,
        goal: elements.newProjectGoal.value.trim()
      })
    });
    const project = response.project;
    state.config.projects = [...state.config.projects.filter((item) => item.id !== project.id), project];
    await chrome.storage.local.set({ projects: state.config.projects });
    renderProjects();
    elements.projectSelect.value = project.id;
    await persistProjectSelection();
    elements.createProjectForm.hidden = true;
    elements.newProjectName.value = "";
    elements.newProjectGoal.value = "";
    setMessage(`项目“${project.name}”已创建并选中。`, "success");
  } catch (error) {
    setMessage(error instanceof Error ? error.message : "项目创建失败。", "error");
  } finally {
    setBusy(false);
  }
}

async function saveHighlightToLifeOS() {
  const selectionText = elements.highlightText.value.trim();
  if (!selectionText) {
    setMessage("请先在网页中划选内容或粘贴摘录文本。", "error");
    return;
  }
  const annotation = elements.highlightAnnotation.value.trim();
  const tags = elements.highlightTags.value
    .split(/[,，\s]+/)
    .map((item) => item.trim().replace(/^#/, ""))
    .filter(Boolean);
  const payload = {
    url: state.highlight.url || String(state.tab?.url || "").trim(),
    title: state.highlight.title || String(state.tab?.title || "").trim() || "网页摘录",
    selectionText,
    ...(annotation ? { annotation } : {}),
    ...(tags.length > 0 ? { tags } : {}),
    redactSecrets: elements.redactSecrets.checked
  };

  setBusy(true);
  setMessage("正在将摘录直存到 Life OS 生命流…");
  try {
    const connection = readConnection();
    if (!connection.token) {
      throw new Error("未配置本地桥令牌");
    }
    const result = await bridgeFetch("/v1/highlights", {
      method: "POST",
      body: JSON.stringify(payload)
    }, connection);
    setMessage(`已直存生命流（${result.streamId}）并归档至 ${result.knowledgePath || "Raw Inbox"}`, "success");
  } catch (error) {
    await downloadHighlightMarkdown(payload);
    setMessage(
      `${error instanceof Error ? error.message : "本地桥不可达"}；已自动下载 Markdown 摘录备份。`,
      "error"
    );
  } finally {
    setBusy(false);
  }
}

function buildHighlightMarkdown(payload) {
  const capturedAt = new Date().toISOString();
  const tagsLine = Array.isArray(payload.tags) && payload.tags.length > 0
    ? `tags: [${payload.tags.map((t) => JSON.stringify(t)).join(", ")}]`
    : "";
  const lines = [
    "---",
    "type: browser-highlight",
    `title: ${JSON.stringify(payload.title || "网页摘录")}`,
    `url: ${JSON.stringify(payload.url || "")}`,
    `captured_at: ${capturedAt}`,
    tagsLine,
    "---",
    "",
    `# ${payload.title || "网页摘录"}`,
    "",
    payload.url ? `- 来源：${payload.url}` : "",
    "",
    ...String(payload.selectionText || "").split(/\r?\n/).map((line) => `> ${line}`),
    payload.annotation ? `\n## 批注\n\n${payload.annotation}` : "",
    ""
  ].filter((line, idx, arr) => !(line === "" && arr[idx - 1] === ""));
  return lines.join("\n");
}

async function downloadHighlightMarkdown(explicitPayload) {
  const selectionText = explicitPayload?.selectionText ?? elements.highlightText.value.trim();
  if (!selectionText) return;
  const payload = explicitPayload || {
    url: state.highlight.url || String(state.tab?.url || "").trim(),
    title: state.highlight.title || String(state.tab?.title || "").trim() || "网页摘录",
    selectionText,
    annotation: elements.highlightAnnotation.value.trim(),
    tags: elements.highlightTags.value
      .split(/[,，\s]+/)
      .map((item) => item.trim().replace(/^#/, ""))
      .filter(Boolean)
  };
  const markdown = buildHighlightMarkdown(payload);
  const title = safeFileName(payload.title || "web-highlight");
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  const blob = new Blob([markdown], { type: "text/markdown;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  try {
    await chrome.downloads.download({
      url,
      filename: `LifeOS-Highlights/${title}-${stamp}.md`,
      saveAs: !explicitPayload
    });
    if (!explicitPayload) {
      setMessage("已下载 Markdown 摘录文件，可直接放入 Knowledge/LLMWiki/Raw/Inbox/。", "success");
    }
  } finally {
    window.setTimeout(() => URL.revokeObjectURL(url), 30000);
  }
}

async function saveToLifeOS() {
  if (!state.capture?.conversation) return;
  const projectId = elements.projectSelect.value;
  if (!projectId) {
    setMessage("请选择保存项目。", "error");
    return;
  }
  setBusy(true);
  setMessage("正在写入本地 Life OS…");
  try {
    const result = await bridgeFetch("/v1/conversations", {
      method: "POST",
      body: JSON.stringify({
        projectId,
        conversation: state.capture.conversation,
        options: {
          includeToolCalls: false,
          includeFileReferences: true,
          retainRawSnapshot: elements.retainRawSnapshot.checked,
          redactSecrets: elements.redactSecrets.checked
        }
      })
    });
    await persistProjectSelection();
    await persistOptions();
    const labels = {
      new: "已保存为新会话",
      append: "已追加新版本",
      conflict: "已保存冲突修订",
      duplicate: "内容与现有版本完全相同"
    };
    if (result.queued) {
      setMessage(`已落盘 ${result.messageCount} 个节点；Life OS 正在后台生成索引。保存位置：${result.inboxPath || "项目 Inbox"}`, "success");
    } else {
      setMessage(`${labels[result.status] || "保存完成"} · ${result.messageCount} 个节点 · ${result.revisionId}`, "success");
    }
  } catch (error) {
    setMessage(`${error instanceof Error ? error.message : "保存失败"}；可以改用“下载 JSON”。`, "error");
  } finally {
    setBusy(false);
  }
}

async function downloadCapture() {
  if (!state.capture?.conversation) return;
  const conversation = state.capture.conversation;
  const title = safeFileName(conversation.session?.title || "web-ai-conversation");
  const platform = safeFileName(state.capture.platform?.id || "web-ai");
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  const blob = new Blob([JSON.stringify(conversation, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  try {
    await chrome.downloads.download({
      url,
      filename: `LifeOS-Web-AI/${platform}-${title}-${stamp}.json`,
      saveAs: true
    });
    setMessage("标准 JSON 已下载，可在 Life OS 项目上下文中选择“网页 AI”后导入。", "success");
  } finally {
    window.setTimeout(() => URL.revokeObjectURL(url), 30000);
  }
}

async function bridgeFetch(path, init, connection = readConnection()) {
  const controller = new AbortController();
  const timeout = window.setTimeout(() => controller.abort(), BRIDGE_TIMEOUT_MS);
  let response;
  try {
    response = await localBridgeFetch(`${connection.endpoint}${path}`, {
      ...init,
      signal: controller.signal,
      headers: {
        Authorization: `Bearer ${connection.token}`,
        "Content-Type": "application/json",
        ...(init.headers || {})
      }
    });
  } catch (error) {
    if (error && error.name === "AbortError") {
      throw new Error("Life OS 在 18 秒内没有确认落盘，已停止等待；请重试或先下载文件");
    }
    throw error;
  } finally {
    window.clearTimeout(timeout);
  }
  const payload = await response.json().catch(() => ({}));
  if (!response.ok || payload.ok === false) {
    throw new Error(payload.error || `Life OS 返回 ${response.status}`);
  }
  return payload;
}

function localBridgeFetch(url, init = {}) {
  return fetch(url, {
    ...init,
    targetAddressSpace: LOOPBACK_TARGET_ADDRESS_SPACE
  });
}

function bridgeConnectionError(error) {
  const detail = error instanceof Error && error.message ? `（${error.message}）` : "";
  return `浏览器未能访问 Life OS 本地桥${detail}。请保持 Obsidian 打开，并在浏览器弹出的“访问本机设备/本地网络”权限中选择允许；仍可下载离线文件。`;
}

function readConnection() {
  return {
    endpoint: normalizeEndpoint(elements.endpoint.value),
    token: elements.token.value.trim()
  };
}

function normalizeEndpoint(value) {
  const raw = String(value || DEFAULTS.endpoint).trim().replace(/\/+$/, "");
  try {
    const url = new URL(raw);
    if (!["127.0.0.1", "localhost"].includes(url.hostname)) return DEFAULTS.endpoint;
    if (url.protocol !== "http:") return DEFAULTS.endpoint;
    return url.toString().replace(/\/+$/, "");
  } catch {
    return DEFAULTS.endpoint;
  }
}

function safeFileName(value) {
  return String(value || "conversation")
    .replace(/[\\/:*?"<>|#^[\]]/g, "-")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 80)
    || "conversation";
}

function setBridge(text, stateName) {
  elements.bridgeBadge.textContent = text;
  elements.bridgeBadge.className = `status-badge is-${stateName || "idle"}`;
}

function setMessage(text, stateName = "") {
  elements.message.textContent = text;
  elements.message.className = `message${stateName ? ` is-${stateName}` : ""}`;
}

function setBusy(busy) {
  state.busy = busy;
  for (const element of [
    elements.refreshCapture,
    elements.refreshHighlight,
    elements.connect,
    elements.save,
    elements.download,
    elements.createProject
  ]) {
    if (element) element.disabled = busy;
  }
  if (!busy) renderCapture();
}
