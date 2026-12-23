import type { Component, Part } from "./types";
import { LIMITS, readComponent } from "./validate";

export type { Component, Part } from "./types";

const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([^`\s]*)\s*$/;
/** The start of a line that may still turn out to open a `ui` block. */
const PARTIAL = /^ {0,3}`{1,3}(u(i)?)?$/;

interface Block {
  marker: string;
  isUi: boolean;
}

const closes = (line: string, { marker }: Block): boolean => {
  const fence = FENCE.exec(line);
  return fence !== null && fence[2] === "" && (fence[1] ?? "").startsWith(marker);
};

/**
 * Cuts a reply into prose and `ui` blocks. Works on a reply that is still
 * arriving: a half-written line is never shown.
 */
export function splitReply(text: string): Part[] {
  const parts: Part[] = [];
  const lines = text.split(/(?<=\n)/);
  let prose = "";
  let block: Block | null = null;
  let components: Component[] = [];
  let count = 0;

  const flush = () => {
    if (prose.trim()) parts.push({ kind: "text", text: prose });
    prose = "";
  };

  for (const [place, raw] of lines.entries()) {
    const line = raw.replace(/\r?\n$/, "");
    const isUnfinished = place === lines.length - 1 && !raw.endsWith("\n");
    if (block?.isUi) {
      if (closes(line, block)) {
        parts.push({ kind: "ui", components, isOpen: false });
        block = null;
        continue;
      }
      const component = count < LIMITS.components ? readComponent(line) : undefined;
      if (component) {
        components.push(component);
        count += 1;
      }
    } else if (block) {
      prose += raw;
      if (closes(line, block)) block = null;
    } else if (!(isUnfinished && PARTIAL.test(line))) {
      const fence = FENCE.exec(line);
      if (fence) {
        block = { marker: fence[1] ?? "```", isUi: fence[2] === "ui" };
        if (block.isUi) {
          flush();
          components = [];
          continue;
        }
      }
      prose += raw;
    }
  }
  if (block?.isUi) parts.push({ kind: "ui", components, isOpen: true });
  else flush();
  return parts;
}

/**
 * The reply with components left out, for reading aloud and copying. While a
 * reply grows, what was returned before stays the start of what comes next.
 */
export function plainText(reply: string): string {
  return splitReply(reply)
    .map((part) => (part.kind === "text" ? part.text : ""))
    .join("");
}
