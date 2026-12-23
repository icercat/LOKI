/** Enough for a breath; services slow down or drift on longer pieces. */
const MAX_CHARS = 120;
const ENDING = /[。！？!?；;…\n]+[」』”）)]*|\.(?=\s)/g;

export interface Cut {
  sentences: string[];
  /** Where the next look should start. */
  next: number;
}

/** What is worth hearing in a piece of Markdown. */
export function spoken(markdown: string): string {
  return markdown
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/https?:\/\/\S+/g, "")
    .replace(/^\s*(#{1,6}|[-*+>]|\d+\.)\s+/gm, "")
    .replace(/[*_`~|#]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

function breaths(sentence: string): string[] {
  if (sentence.length <= MAX_CHARS) return [sentence];
  const comma = sentence.slice(0, MAX_CHARS).search(/[，,、：:](?!.*[，,、：:])/s);
  const at = comma > 0 ? comma + 1 : MAX_CHARS;
  return [sentence.slice(0, at), ...breaths(sentence.slice(at))];
}

/** The whole sentences after `from`. Code is passed over, not read. */
export function cutSentences(text: string, from: number, isDone: boolean): Cut {
  const sentences: string[] = [];
  let next = from;
  const say = (end: number) => {
    const words = spoken(text.slice(next, end));
    if (/[\p{L}\p{N}]/u.test(words)) sentences.push(...breaths(words));
    next = end;
  };
  while (next < text.length) {
    const fence = text.indexOf("```", next);
    ENDING.lastIndex = next;
    const ending = ENDING.exec(text);
    const end = ending ? ending.index + ending[0].length : -1;
    if (fence >= 0 && (end < 0 || fence < end)) {
      const close = text.indexOf("```", fence + 3);
      if (close < 0 && !isDone) break;
      say(fence);
      next = close < 0 ? text.length : close + 3;
    } else if (end >= 0 && (end < text.length || isDone)) {
      say(end);
    } else {
      break;
    }
  }
  if (isDone && next < text.length) say(text.length);
  return { sentences, next };
}
