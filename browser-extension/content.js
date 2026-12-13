(function installLifeOSCaptureContentScript() {
  "use strict";
  if (globalThis.__lifeosWebCaptureInstalled) return;
  globalThis.__lifeosWebCaptureInstalled = true;

  function capture() {
    const extractor = globalThis.LifeOSWebCapture;
    if (!extractor) return { ok: false, error: "Life OS 网页提取器未加载。" };
    try {
      return extractor.extractConversation(document, location, window);
    } catch (error) {
      return {
        ok: false,
        error: error instanceof Error ? error.message : "网页会话解析失败。"
      };
    }
  }

  function captureSelection() {
    const extractor = globalThis.LifeOSWebCapture;
    if (extractor?.extractSelection) {
      return extractor.extractSelection(document, location, window);
    }
    const selectionText = String(window.getSelection?.()?.toString?.() || "").trim();
    return {
      ok: Boolean(selectionText),
      selectionText,
      title: String(document.title || "").trim(),
      url: String(location.href || "").trim()
    };
  }

  chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
    if (message?.type === "lifeos.capture") {
      sendResponse(capture());
      return false;
    }
    if (message?.type === "lifeos.captureSelection") {
      sendResponse(captureSelection());
      return false;
    }
    return false;
  });

  window.setTimeout(() => {
    const result = capture();
    void chrome.runtime.sendMessage({
      type: "lifeos.detected",
      count: result?.conversation?.messages?.length || 0
    });
  }, 900);
})();
