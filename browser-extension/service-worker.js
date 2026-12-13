"use strict";

const DEFAULTS = {
  endpoint: "http://127.0.0.1:27183",
  token: "",
  projects: [],
  selectedProjectByPlatform: {},
  retainRawSnapshot: true,
  redactSecrets: true
};

const HIGHLIGHT_MENU_ID = "lifeos-highlight-selection";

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
  return String(value || "highlight")
    .replace(/[\\/:*?"<>|#^[\]]/g, "-")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 80)
    || "highlight";
}

function buildHighlightMarkdown({ url, title, selectionText, annotation }) {
  const capturedAt = new Date().toISOString();
  const lines = [
    "---",
    "type: browser-highlight",
    `title: ${JSON.stringify(title || "网页摘录")}`,
    `url: ${JSON.stringify(url || "")}`,
    `captured_at: ${capturedAt}`,
    "---",
    "",
    `# ${title || "网页摘录"}`,
    "",
    url ? `- 来源：${url}` : "",
    "",
    ...String(selectionText || "").split(/\r?\n/).map((line) => `> ${line}`),
    annotation ? `\n## 批注\n\n${annotation}` : "",
    ""
  ].filter((line, idx, arr) => !(line === "" && arr[idx - 1] === ""));
  return lines.join("\n");
}

async function downloadHighlightFallback(payload) {
  const markdown = buildHighlightMarkdown(payload);
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  const slug = safeFileName(payload.title || "web-highlight");
  const dataUrl = `data:text/markdown;charset=utf-8,${encodeURIComponent(markdown)}`;
  await chrome.downloads.download({
    url: dataUrl,
    filename: `LifeOS-Highlights/${slug}-${stamp}.md`,
    saveAs: false
  });
}

function setupContextMenus() {
  if (!chrome.contextMenus) return;
  try {
    chrome.contextMenus.removeAll(() => {
      void chrome.runtime.lastError;
      chrome.contextMenus.create({
        id: HIGHLIGHT_MENU_ID,
        title: "摘录选中内容到 Life OS",
        contexts: ["selection"]
      }, () => {
        void chrome.runtime.lastError;
      });
    });
  } catch {
    // Ignore context menu registration errors in restricted contexts.
  }
}

chrome.runtime.onInstalled.addListener(async () => {
  const current = await chrome.storage.local.get(Object.keys(DEFAULTS));
  const missing = {};
  for (const [key, value] of Object.entries(DEFAULTS)) {
    if (current[key] === undefined) missing[key] = value;
  }
  if (Object.keys(missing).length > 0) await chrome.storage.local.set(missing);
  setupContextMenus();
});

if (chrome.runtime.onStartup) {
  chrome.runtime.onStartup.addListener(() => {
    setupContextMenus();
  });
}

if (chrome.contextMenus?.onClicked) {
  chrome.contextMenus.onClicked.addListener(async (info, tab) => {
    if (info.menuItemId !== HIGHLIGHT_MENU_ID) return;
    let selectionText = String(info.selectionText || "").trim();
    let pageUrl = String(tab?.url || info.pageUrl || "").trim();
    let pageTitle = String(tab?.title || "").trim();

    if (tab?.id && chrome.scripting?.executeScript) {
      try {
        const results = await chrome.scripting.executeScript({
          target: { tabId: tab.id },
          func: () => ({
            selectionText: String(window.getSelection?.()?.toString?.() || "").trim(),
            title: String(document.title || "").trim(),
            url: String(location.href || "").trim()
          })
        });
        const picked = results?.[0]?.result;
        if (picked?.selectionText) selectionText = picked.selectionText;
        if (picked?.title) pageTitle = picked.title;
        if (picked?.url) pageUrl = picked.url;
      } catch {
        // Non-scriptable tab: fall back to contextMenus info.selectionText.
      }
    }

    if (!selectionText) return;

    const config = { ...DEFAULTS, ...(await chrome.storage.local.get(["endpoint", "token", "redactSecrets"])) };
    const endpoint = normalizeEndpoint(config.endpoint);
    const token = String(config.token || "").trim();
    const payload = {
      url: pageUrl,
      title: pageTitle,
      selectionText,
      redactSecrets: config.redactSecrets !== false
    };

    if (token) {
      try {
        const response = await fetch(`${endpoint}/v1/highlights`, {
          method: "POST",
          headers: {
            Authorization: `Bearer ${token}`,
            "Content-Type": "application/json"
          },
          body: JSON.stringify(payload)
        });
        if (response.ok) return;
      } catch {
        // Local bridge offline: fall back to downloading Markdown file.
      }
    }
    await downloadHighlightFallback(payload);
  });
}

chrome.runtime.onMessage.addListener((message, sender) => {
  if (message?.type !== "lifeos.detected" || !sender.tab?.id) return;
  const count = Number(message.count || 0);
  void chrome.action.setBadgeText({
    tabId: sender.tab.id,
    text: count > 0 ? String(Math.min(99, count)) : ""
  });
  void chrome.action.setBadgeBackgroundColor({
    tabId: sender.tab.id,
    color: "#2f7d68"
  });
});
