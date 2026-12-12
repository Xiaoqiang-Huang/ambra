export interface StreamingBubblesExtract {
  bubbles: string[];
  isJsonPayload: boolean;
  hasStartedBubbles: boolean;
}

function unescapeJsonChar(ch: string): string {
  switch (ch) {
    case "n":
      return "\n";
    case "r":
      return "\r";
    case "t":
      return "\t";
    case '"':
      return '"';
    case "\\":
      return "\\";
    case "/":
      return "/";
    default:
      return ch;
  }
}

/**
 * Incrementally extracts user-visible bubble strings from a streaming LLM reply.
 * When the model outputs structured JSON (`{"innerThought":...,"bubbles":["..."]}`),
 * this hides raw JSON braces & metadata while revealing bubble text live token-by-token (O5).
 */
export function extractStreamingBubbles(raw: string): StreamingBubblesExtract {
  const trimmed = raw.trimStart();
  if (!trimmed) {
    return { bubbles: [], isJsonPayload: false, hasStartedBubbles: false };
  }

  let body = trimmed;
  if (body.startsWith("```")) {
    const nl = body.indexOf("\n");
    if (nl === -1) {
      return { bubbles: [], isJsonPayload: true, hasStartedBubbles: false };
    }
    body = body.slice(nl + 1).trimStart();
  }

  if (!body.startsWith("{")) {
    return {
      bubbles: [trimmed],
      isJsonPayload: false,
      hasStartedBubbles: true,
    };
  }

  const keyMatch = /"bubbles"\s*:\s*\[/.exec(body);
  if (!keyMatch) {
    return { bubbles: [], isJsonPayload: true, hasStartedBubbles: false };
  }

  let idx = keyMatch.index + keyMatch[0].length;
  const bubbles: string[] = [];
  let inString = false;
  let escaping = false;
  let current = "";

  while (idx < body.length) {
    const ch = body[idx];
    if (inString) {
      if (escaping) {
        if (ch === "u" && idx + 4 < body.length) {
          const hex = body.slice(idx + 1, idx + 5);
          const code = Number.parseInt(hex, 16);
          if (!Number.isNaN(code)) {
            current += String.fromCharCode(code);
            idx += 5;
            escaping = false;
            continue;
          }
        }
        current += unescapeJsonChar(ch);
        escaping = false;
      } else if (ch === "\\") {
        escaping = true;
      } else if (ch === '"') {
        inString = false;
        if (current.trim().length > 0) {
          bubbles.push(current);
        }
        current = "";
      } else {
        current += ch;
      }
    } else {
      if (ch === '"') {
        inString = true;
        current = "";
      } else if (ch === "]") {
        break;
      }
    }
    idx += 1;
  }

  // Push partial in-progress bubble while the model is still streaming characters
  if (inString && current.trim().length > 0) {
    bubbles.push(current);
  }

  return {
    bubbles,
    isJsonPayload: true,
    hasStartedBubbles: true,
  };
}
