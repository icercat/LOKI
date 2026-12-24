// Text that arrives in bursts is shown at an even pace: the further behind,
// the faster, so it is never long behind either.

export interface Flow {
  /** How many characters are out. A fraction, or slow text would stand still. */
  shown: number;
  /** Characters a second. */
  speed: number;
}

/** What is waiting is gone after about this long. */
const CATCH_UP_S = 0.32;
/** Nothing more will come, so nothing needs to be kept back. */
const FINISH_S = 0.12;
const SLOWEST = 24;
/** How long the pace takes to follow a change of the pace it should have. */
const SETTLE_S = 0.14;

export function advance({ shown, speed }: Flow, total: number, seconds: number, isDone: boolean): Flow {
  const waiting = total - shown;
  if (waiting <= 0) return { shown: total, speed: 0 };
  const wanted = Math.max(SLOWEST, waiting / (isDone ? FINISH_S : CATCH_UP_S));
  const next = isDone ? wanted : speed + (wanted - speed) * Math.min(1, seconds / SETTLE_S);
  return { shown: Math.min(total, shown + next * seconds), speed: next };
}

const CONTINUES = /^(?:[\u200d\udc00-\udfff]|\p{M})/u;

/** The first characters, never half of an emoji or a letter without its accent. */
export function cutAt(text: string, count: number): string {
  let end = Math.floor(count);
  while (end > 0 && end < text.length && (CONTINUES.test(text.slice(end)) || text[end - 1] === "\u200d")) end += 1;
  return text.slice(0, end);
}

const isOdd = (text: string, mark: RegExp) => (text.match(mark)?.length ?? 0) % 2 === 1;

/** Markdown that stops anywhere, with what is open closed or left out, so that
 *  no asterisks show up and vanish again. */
export function closeMarks(text: string): string {
  const start = Math.max(text.lastIndexOf("\n\n") + 2, 0);
  const [before, last] = start > 1 ? [text.slice(0, start), text.slice(start)] : ["", text];
  // Inside a code block everything stands for itself.
  if (isOdd(text, /^ {0,3}(?:```|~~~)/gm)) return text;
  if (isOdd(last, /`/g)) {
    return last.endsWith("`") ? before + last.slice(0, -1) : `${before}${last}\``;
  }
  const words = last
    .replace(/!?\[([^\]\n]*)\]\([^)\n]*$/, "$1")
    .replace(/!?\[([^\]\n]*)$/, "$1");
  if (!isOdd(words, /\*\*/g)) return before + words.replace(/(^|[^*])\*$/, "$1");
  const open = words.replace(/\*+$/, "").trimEnd();
  return before + (isOdd(open, /\*\*/g) ? `${open}**` : open);
}
