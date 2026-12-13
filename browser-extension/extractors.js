(function installLifeOSWebCapture(root) {
  "use strict";

  const PLATFORM_RULES = [
    {
      id: "chatgpt",
      label: "ChatGPT",
      hosts: ["chatgpt.com", "chat.openai.com"],
      selectors: [
        ["[data-message-author-role=\"user\"]", "user"],
        ["[data-message-author-role=\"assistant\"]", "assistant"],
        ["article[data-turn=\"user\"], article[data-role=\"user\"], article[data-author=\"user\"]", "user"],
        ["article[data-turn=\"assistant\"], article[data-role=\"assistant\"], article[data-author=\"assistant\"]", "assistant"],
        ["article[data-testid^=\"conversation-turn-\"]", "auto"],
        ["[data-testid^=\"conversation-turn-\"]", "auto"]
      ]
    },
    {
      id: "claude",
      label: "Claude",
      hosts: ["claude.ai"],
      selectors: [
        ["[data-testid=\"user-message\"]", "user"],
        ["[data-testid=\"assistant-message\"]", "assistant"],
        [".font-claude-response", "assistant"]
      ]
    },
    {
      id: "gemini",
      label: "Gemini",
      hosts: ["gemini.google.com"],
      selectors: [
        ["user-query", "user"],
        ["model-response", "assistant"]
      ]
    },
    {
      id: "copilot",
      label: "Microsoft Copilot",
      hosts: ["copilot.microsoft.com"],
      selectors: [
        ["[data-testid=\"user-message\"], [data-content=\"user-message\"]", "user"],
        ["[data-testid=\"ai-message\"], [data-content=\"ai-message\"]", "assistant"]
      ]
    },
    {
      id: "perplexity",
      label: "Perplexity",
      hosts: ["perplexity.ai", "www.perplexity.ai"],
      selectors: [
        ["[data-testid=\"user-message\"]", "user"],
        ["[data-testid=\"answer\"], [data-testid=\"assistant-message\"]", "assistant"]
      ]
    },
    {
      id: "deepseek",
      label: "DeepSeek",
      hosts: ["chat.deepseek.com"],
      selectors: [
        ["[data-role=\"user\"], [data-message-author-role=\"user\"]", "user"],
        ["[data-role=\"assistant\"], [data-message-author-role=\"assistant\"]", "assistant"]
      ]
    },
    {
      id: "tongyi",
      label: "通义",
      hosts: ["tongyi.aliyun.com"],
      selectors: [
        ["[data-role=\"user\"], [data-message-author-role=\"user\"]", "user"],
        ["[data-role=\"assistant\"], [data-message-author-role=\"assistant\"]", "assistant"]
      ]
    },
    {
      id: "wenxin",
      label: "文心一言",
      hosts: ["yiyan.baidu.com"],
      selectors: [
        ["[data-role=\"user\"], [data-message-author-role=\"user\"]", "user"],
        ["[data-role=\"assistant\"], [data-message-author-role=\"assistant\"]", "assistant"]
      ]
    },
    {
      id: "doubao",
      label: "豆包",
      hosts: ["doubao.com", "www.doubao.com"],
      selectors: [
        ["[data-role=\"user\"], [data-message-author-role=\"user\"]", "user"],
        ["[data-role=\"assistant\"], [data-message-author-role=\"assistant\"]", "assistant"]
      ]
    },
    {
      id: "yuanbao",
      label: "腾讯元宝",
      hosts: ["yuanbao.tencent.com"],
      selectors: [
        ["[data-role=\"user\"], [data-message-author-role=\"user\"]", "user"],
        ["[data-role=\"assistant\"], [data-message-author-role=\"assistant\"]", "assistant"]
      ]
    }
  ];

  const GENERIC_SELECTORS = [
    "[data-message-author-role]",
    "[data-role=\"user\"]",
    "[data-role=\"assistant\"]",
    "[data-author=\"user\"]",
    "[data-author=\"assistant\"]",
    "[aria-label^=\"User message\"]",
    "[aria-label^=\"Assistant message\"]",
    "[aria-label^=\"用户消息\"]",
    "[aria-label^=\"AI 回复\"]",
    "article[data-testid^=\"conversation-turn-\"]",
    "[data-testid^=\"conversation-turn-\"]"
  ];

  const REMOVE_SELECTORS = [
    "script",
    "style",
    "noscript",
    "button",
    "textarea",
    "input",
    "select",
    "nav",
    "[aria-hidden=\"true\"]",
    "[data-testid*=\"reasoning\"]",
    "[data-testid*=\"thought\"]",
    ".reasoning",
    ".thought",
    "details:not([open])"
  ];

  function platformForLocation(locationLike) {
    const host = String(locationLike?.hostname || "").toLowerCase();
    return PLATFORM_RULES.find((rule) => rule.hosts.some((value) => host === value || host.endsWith(`.${value}`))) || {
      id: "web-ai",
      label: host || "网页 AI",
      hosts: [],
      selectors: []
    };
  }

  function inferRole(element) {
    const explicit = element?.querySelector?.(
      "[data-message-author-role], [data-role=\"user\"], [data-role=\"assistant\"], [data-author=\"user\"], [data-author=\"assistant\"]"
    );
    const values = [
      element?.getAttribute?.("data-message-author-role"),
      element?.getAttribute?.("data-turn"),
      element?.getAttribute?.("data-role"),
      element?.getAttribute?.("data-author"),
      element?.getAttribute?.("aria-label"),
      element?.getAttribute?.("data-testid"),
      element?.className,
      explicit?.getAttribute?.("data-message-author-role"),
      explicit?.getAttribute?.("data-role"),
      explicit?.getAttribute?.("data-author"),
      explicit?.getAttribute?.("aria-label"),
      explicit?.getAttribute?.("data-testid"),
      element?.querySelector?.("h1, h2, h3, h4, h5, h6, [aria-label]")?.textContent
    ].map((value) => String(value || "").toLowerCase()).join(" ");
    if (/(^|[\s_:-])(user|human|you|question|prompt|用户|提问)([\s_:-]|$)/i.test(values)) return "user";
    if (/(^|[\s_:-])(assistant|chatgpt|ai|bot|answer|response|model|助手|回答)([\s_:-]|$)/i.test(values)) return "assistant";
    const heading = normalizeText(element?.querySelector?.("h1, h2, h3, h4, h5, h6")?.textContent || "");
    if (/^(you said|user|你说|用户)[:：]?$/i.test(heading)) return "user";
    if (/^(chatgpt said|assistant|chatgpt|ai|助手|回答)[:：]?$/i.test(heading)) return "assistant";
    return "";
  }

  function isVisible(element, view) {
    if (!element || element.hidden || element.getAttribute?.("aria-hidden") === "true") return false;
    if (element.closest?.("[hidden], [aria-hidden=\"true\"]")) return false;
    const style = view?.getComputedStyle?.(element);
    if (style && (style.display === "none" || style.visibility === "hidden" || style.opacity === "0")) return false;
    return true;
  }

  function normalizeText(value) {
    return String(value || "")
      .replace(/\u00a0/g, " ")
      .replace(/[ \t]+\n/g, "\n")
      .replace(/\n{4,}/g, "\n\n\n")
      .trim();
  }

  function messageText(element) {
    const role = inferRole(element);
    const preferred = role === "assistant"
      ? element.querySelector?.("[data-message-author-role=\"assistant\"], .markdown.prose, .markdown, [data-testid=\"assistant-message\"]")
      : role === "user"
        ? element.querySelector?.("[data-message-author-role=\"user\"], [data-testid=\"user-message\"]")
        : null;
    const clone = (preferred || element).cloneNode(true);
    for (const selector of REMOVE_SELECTORS) {
      clone.querySelectorAll?.(selector).forEach((node) => node.remove());
    }
    return normalizeText(clone.innerText || clone.textContent || "")
      .replace(/^(?:You said|ChatGPT said|User|Assistant|你说|用户|助手|回答)\s*[:：]?\s*/iu, "")
      .slice(0, 1_500_000);
  }

  function messageLinks(element) {
    const links = [];
    element.querySelectorAll?.("a[href]").forEach((anchor) => {
      const href = String(anchor.href || "").trim();
      if (!/^https?:\/\//i.test(href) || links.includes(href)) return;
      links.push(href);
    });
    return links.slice(0, 80);
  }

  function messageAttachments(element) {
    const attachments = [];
    element.querySelectorAll?.("[download], img[alt], [data-testid*=\"attachment\"]").forEach((node) => {
      const label = normalizeText(
        node.getAttribute?.("download")
        || node.getAttribute?.("alt")
        || node.getAttribute?.("aria-label")
        || node.textContent
      );
      if (label && !attachments.includes(label)) attachments.push(label);
    });
    return attachments.slice(0, 40);
  }

  function sourceElementId(element, platformId, role, roleIndex) {
    const explicit = [
      element.getAttribute?.("data-message-id"),
      element.getAttribute?.("data-testid-id"),
      element.getAttribute?.("data-turn-id"),
      element.id
    ].map((value) => String(value || "").trim()).find(Boolean);
    return explicit || `${platformId}-${role}-${roleIndex + 1}`;
  }

  function elementTimestamp(element, fallback) {
    const raw = element.querySelector?.("time[datetime]")?.getAttribute("datetime")
      || element.getAttribute?.("data-timestamp")
      || "";
    const date = new Date(raw);
    return Number.isNaN(date.getTime()) ? fallback : date.toISOString();
  }

  function compareDomOrder(left, right) {
    if (left === right) return 0;
    const position = left.compareDocumentPosition?.(right) || 0;
    if (position & 2) return 1;
    if (position & 4) return -1;
    return 0;
  }

  function collectElements(documentLike, view, platform) {
    const collected = [];
    const add = (element, role) => {
      const resolvedRole = role === "auto" ? inferRole(element) : role;
      if (!resolvedRole || !isVisible(element, view)) return;
      const text = messageText(element);
      if (!text) return;
      collected.push({ element, role: resolvedRole, text });
    };
    for (const [selector, role] of platform.selectors || []) {
      documentLike.querySelectorAll(selector).forEach((element) => add(element, role));
    }
    if (collected.length < 2) {
      for (const selector of GENERIC_SELECTORS) {
        documentLike.querySelectorAll(selector).forEach((element) => add(element, inferRole(element)));
      }
    }
    collected.sort((left, right) => compareDomOrder(left.element, right.element));
    const deduped = [];
    const seenElements = new Set();
    for (const item of collected) {
      if (seenElements.has(item.element)) continue;
      seenElements.add(item.element);
      const duplicate = deduped.some((current) =>
        current.role === item.role
        && current.text === item.text
        && (current.element.contains?.(item.element) || item.element.contains?.(current.element) || current.element === item.element)
      );
      if (!duplicate) deduped.push(item);
    }
    return deduped;
  }

  function recoverAlternatingChatGptTurns(documentLike, view, platform, collected) {
    if (platform.id !== "chatgpt") return collected;
    const articles = Array.from(documentLike.querySelectorAll?.("article[data-testid^=\"conversation-turn-\"]") || [])
      .filter((element) => isVisible(element, view));
    if (articles.length < 2) return collected;
    const articleSet = new Set(articles);
    const byArticle = new Map();
    for (const item of collected) {
      const article = articles.find((candidate) => candidate === item.element || candidate.contains?.(item.element));
      if (article && !byArticle.has(article)) byArticle.set(article, item);
    }
    const knownRoles = new Set(Array.from(byArticle.values()).map((item) => item.role));
    if (byArticle.size >= articles.length && knownRoles.size >= 2) return collected;

    let previousRole = "";
    let unresolvedIndex = 0;
    const recovered = [];
    for (const article of articles) {
      const existing = byArticle.get(article);
      let role = existing?.role || inferRole(article);
      if (!role) {
        // Current ChatGPT builds expose ordered conversation-turn articles even
        // when the role attribute is moved into a closed component. Conversation
        // turns alternate; use an adjacent known role when possible, otherwise
        // start with the normal user-first convention.
        role = previousRole
          ? previousRole === "user" ? "assistant" : "user"
          : unresolvedIndex % 2 === 0 ? "user" : "assistant";
      }
      const text = existing?.text || messageText(article);
      if (text) recovered.push({ element: article, role, text });
      previousRole = role;
      unresolvedIndex += 1;
    }
    if (recovered.length < 2) return collected;
    const recoveredRoles = new Set(recovered.map((item) => item.role));
    return recoveredRoles.size >= 2 && recovered.every((item) => articleSet.has(item.element))
      ? recovered
      : collected;
  }

  function stableHash(value) {
    let hash = 2166136261;
    const text = String(value || "");
    for (let index = 0; index < text.length; index += 1) {
      hash ^= text.charCodeAt(index);
      hash = Math.imul(hash, 16777619);
    }
    return (hash >>> 0).toString(36);
  }

  function sessionIdForLocation(locationLike, platformId) {
    const href = String(locationLike?.href || "");
    const pathname = String(locationLike?.pathname || "");
    const patterns = [
      /\/c\/([a-z0-9-]+)/i,
      /\/chat\/([a-z0-9-]+)/i,
      /\/app\/([a-z0-9_-]+)/i,
      /\/search\/([a-z0-9-]+)/i,
      /\/conversation\/([a-z0-9_-]+)/i
    ];
    for (const pattern of patterns) {
      const match = pathname.match(pattern);
      if (match?.[1]) return `${platformId}-${match[1]}`;
    }
    return `${platformId}-${stableHash(`${locationLike?.origin || ""}${pathname || href}`)}`;
  }

  function pageTitle(documentLike, platform) {
    const heading = documentLike.querySelector?.("main h1, [data-testid=\"conversation-title\"], [data-testid=\"chat-title\"]");
    const raw = normalizeText(heading?.textContent || documentLike.title || `${platform.label} 网页会话`);
    return raw
      .replace(/\s*[-|·]\s*(ChatGPT|Claude|Gemini|Copilot|Perplexity|DeepSeek|通义|文心一言|豆包|腾讯元宝)\s*$/i, "")
      .slice(0, 180)
      || `${platform.label} 网页会话`;
  }

  function detectModel(documentLike) {
    const selectors = [
      "[data-testid=\"model-switcher-dropdown-button\"]",
      "[data-testid=\"model-selector\"]",
      "button[aria-label*=\"model\" i]",
      "[aria-label*=\"模型\"]",
      "[data-model]"
    ];
    for (const selector of selectors) {
      const node = documentLike.querySelector?.(selector);
      const value = normalizeText(node?.getAttribute?.("data-model") || node?.textContent);
      if (value && value.length <= 120) return value;
    }
    return "";
  }

  function extractConversation(documentLike, locationLike, view) {
    const platform = platformForLocation(locationLike);
    const capturedAt = new Date().toISOString();
    const candidates = recoverAlternatingChatGptTurns(
      documentLike,
      view,
      platform,
      collectElements(documentLike, view, platform)
    );
    let mode = "conversation";
    let warning = "";
    if (candidates.length === 0) {
      const selected = normalizeText(view?.getSelection?.()?.toString?.() || "");
      if (selected) {
        candidates.push({ element: documentLike.body, role: "assistant", text: selected });
        mode = "selection";
        warning = "当前站点没有匹配到完整会话结构，仅保存了你主动选中的文本。";
      }
    }
    const roleCounts = { user: 0, assistant: 0 };
    let previousId = "";
    const messages = candidates.map((item, index) => {
      const roleIndex = roleCounts[item.role]++;
      const id = sourceElementId(item.element, platform.id, item.role, roleIndex);
      const message = {
        id,
        parentId: previousId,
        role: item.role,
        content: item.text,
        timestamp: elementTimestamp(item.element, capturedAt),
        fileReferences: [],
        links: messageLinks(item.element),
        attachments: messageAttachments(item.element)
      };
      previousId = id;
      return message;
    });
    if (!warning && messages.length > 0 && (!roleCounts.user || !roleCounts.assistant)) {
      warning = roleCounts.user && !roleCounts.assistant
        ? "只识别到用户消息，尚未识别到 AI 回复；已暂停直接写入，请等待回复完成后点右上角重新识别。"
        : "只识别到 AI 回复，尚未识别到用户问题；已暂停直接写入，可选中目标内容后重新采集。";
    }
    return {
      ok: messages.length > 0,
      mode,
      warning,
      platform: { id: platform.id, label: platform.label },
      conversation: {
        schema: "lifeos-ai-conversation-v1",
        tool: "web",
        capturedBy: "lifeos-web-ai-capture",
        capturedAt,
        session: {
          id: sessionIdForLocation(locationLike, platform.id),
          title: pageTitle(documentLike, platform),
          cwd: String(locationLike?.origin || ""),
          createdAt: messages[0]?.timestamp || capturedAt,
          updatedAt: capturedAt,
          parentSessionId: "",
          model: detectModel(documentLike),
          platform: platform.label,
          platformId: platform.id,
          url: String(locationLike?.href || "")
        },
        messages
      }
    };
  }

  function extractSelection(documentLike, locationLike, view) {
    const selectionText = normalizeText(view?.getSelection?.()?.toString?.() || "");
    const title = normalizeText(documentLike?.title || "");
    const url = String(locationLike?.href || "");
    return {
      ok: Boolean(selectionText),
      selectionText,
      title,
      url
    };
  }

  const api = {
    PLATFORM_RULES,
    extractConversation,
    extractSelection,
    inferRole,
    normalizeText,
    platformForLocation,
    sessionIdForLocation,
    stableHash
  };
  root.LifeOSWebCapture = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof globalThis !== "undefined" ? globalThis : this);
