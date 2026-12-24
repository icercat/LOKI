import type { Component, Part } from "./types";
import { LIMITS, readComponent } from "./validate";

export type { Component, Part } from "./types";

const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([^`\s]*)\s*$/;
/** Models are careless with the opening line: `UI`, `ui json` and `~~~ui` count. */
const OPENS_UI = /^\s*(`{3,}|~{3,})\s*ui(\s.*)?$/i;
const ANY_FENCE = /^(`{3,}|~{3,})/;
/** The start of a line that may still turn out to be a fence. */
const PARTIAL = /^ {0,3}(`{1,3}|~{1,3})\s*(u(i)?)?$/i;
/** JSON broken over several lines is dropped, not shown as words. */
const LEFTOVER = /^[[\]}"]/;

const closes = (line: string, marker: string): boolean => {
  const fence = FENCE.exec(line);
  return fence !== null && fence[2] === "" && (fence[1] ?? "").startsWith(marker);
};

/** Recognize a misplaced display-only card, never executable controls in a JSON example. */
function looseCard(source: string): Component | undefined {
  if (!source.startsWith("{") || !source.endsWith("}")) return undefined;
  const card = readComponent(source);
  return card?.type === "card" ? card : undefined;
}

/**
 * Cuts a reply into prose and `ui` blocks. Works on a reply that is still
 * arriving: a half-written line is never shown. What counts as a block is the
 * same as in `components.rs`, so that memory and screen agree.
 */
export function splitReply(text: string): Part[] {
  const parts: Part[] = [];
  const lines = text.split(/(?<=\n)/);
  let prose = "";
  /** The fence of a code block being read. */
  let code: string | null = null;
  let components: Component[] | null = null;
  let count = 0;

  const flush = () => {
    if (prose.trim()) parts.push({ kind: "text", text: prose });
    prose = "";
  };
  const endBlock = (isOpen: boolean) => {
    if (components) parts.push({ kind: "ui", components, isOpen });
    components = null;
  };

  let skipUntil = -1;
  for (const [place, raw] of lines.entries()) {
    if (place <= skipUntil) continue;
    const line = raw.replace(/\r?\n$/, "");
    const isUnfinished = place === lines.length - 1 && !raw.endsWith("\n");
    if (components) {
      const trimmed = line.trim();
      if (trimmed.startsWith("{")) {
        const json = trimmed.replace(/[`~]+$/, "");
        const component = count < LIMITS.components ? readComponent(json) : undefined;
        if (component) {
          components = [...components, component];
          count += 1;
        }
        // Some close the fence on the same line.
        if (json !== trimmed) endBlock(false);
        continue;
      }
      if (!trimmed || LEFTOVER.test(trimmed)) continue;
      if (isUnfinished && /^(`{1,2}|~{1,2})$/.test(trimmed)) continue;
      const isFence = ANY_FENCE.test(trimmed);
      // A stray remark with more components after it does not end the block.
      const next = lines.slice(place + 1).find((later) => later.trim());
      if (!isFence && next?.trim().startsWith("{")) continue;
      endBlock(false);
      if (isFence) continue;
      // Without a closing fence, this is already the next sentence.
    }
    if (!code && count < LIMITS.components) {
      const fence = FENCE.exec(line);
      const marker = fence?.[1];
      const json = marker !== undefined && fence?.[2]?.toLowerCase() === "json";
      const trimmed = line.trim();
      if (json || trimmed.startsWith("{")) {
        let end = place;
        if (json) {
          end++;
          while (end < lines.length && !closes(lines[end]!.trimEnd(), marker)) end++;
        }
        const content = json ? lines.slice(place + 1, end).join("").trim() : trimmed;
        const card = looseCard(content);
        if (card) {
          flush();
          parts.push({ kind: "ui", components: [card], isOpen: !!json && end === lines.length });
          count += 1;
          skipUntil = end;
          continue;
        }
      }
    }
    if (code) {
      prose += raw;
      if (closes(line, code)) code = null;
    } else if (OPENS_UI.test(line)) {
      flush();
      components = [];
    } else if (!(isUnfinished && PARTIAL.test(line))) {
      code = FENCE.exec(line)?.[1] ?? null;
      prose += raw;
    }
  }
  endBlock(true);
  flush();
  return parts;
}

/**
 * The reply with components left out, for reading aloud and copying. While a
 * reply grows, what was returned before stays the start of what comes next.
 */
export function plainText(reply: string, streaming = false): string {
  // A bare card can contain punctuation long before the closing brace arrives.
  // Do not enqueue those fragments as sentences while the model is typing.
  if (streaming) {
    const start = reply.lastIndexOf("\n") + 1;
    if (reply.slice(start).trimStart().startsWith("{")) reply = reply.slice(0, start);
  }
  return splitReply(reply)
    .map((part) => (part.kind === "text" ? part.text : ""))
    .join("");
}
