import { useEffect, useMemo, useRef, useState } from "react";
import { plainText } from "../genui/parse";
import { spoken } from "../lib/sentences";

const MIN_MS = 10_000;
const MAX_MS = 40_000;
const graphemes = typeof Intl.Segmenter === "function"
  ? new Intl.Segmenter("zh-TW", { granularity: "grapheme" })
  : null;

/** Count visible graphemes on the button, excluding whitespace and invisible formatting. */
export function bubbleDurationMs(words: string): number {
  let ms = MIN_MS;
  for (const part of graphemes?.segment(words) ?? words) {
    const glyph = typeof part === "string" ? part : part.segment;
    if (!/[^\s\p{Cc}\p{Default_Ignorable_Code_Point}]/u.test(glyph)) continue;
    ms += 400;
    if (ms >= MAX_MS) return MAX_MS;
  }
  return ms;
}

type BubbleId = string | number;

interface Options {
  /** The sentence currently being voiced, which may precede the visible tail. */
  speech?: string;
  source?: string;
  waiting?: boolean;
  covered?: boolean;
}

export function useBubble(id: BubbleId | null, words: string, options: Options) {
  const { speech, source = words, waiting = false, covered = false } = options;
  // A click closes the whole turn. A timeout applies only to the text it timed.
  const [closed, setClosed] = useState<{ id: BubbleId; words?: string }>();
  const visible = id !== null && !covered &&
    !(closed?.id === id && (closed.words === undefined || closed.words === words));
  const timed = visible && !waiting;
  const deadline = useRef(0);

  // Speech broadcasts identify the current sentence. Ignore unrelated playback
  // and don't restart the clock on each mouth animation update.
  const reading = useMemo(() => Boolean(timed && speech &&
    (source.includes(speech) || spoken(plainText(source)).replace(/\s/g, "").includes(speech.replace(/\s/g, "")))),
    [timed, source, speech]);

  useEffect(() => {
    // A remark displaced by a conversation must not pop back up afterwards.
    if (covered && id !== null) setClosed({ id });
    if (timed) deadline.current = performance.now() + bubbleDurationMs(words);
  }, [id, words, covered, timed]);

  useEffect(() => {
    if (id === null || !timed || reading) return;
    // Preserve the original deadline and guarantee at least MIN_MS after speech.
    const remaining = Math.max(MIN_MS, deadline.current - performance.now());
    const timer = setTimeout(() => setClosed({ id, words }), remaining);
    return () => clearTimeout(timer);
  }, [id, words, timed, reading]);

  const dismiss = () => {
    if (id !== null) setClosed({ id });
  };
  return { visible, dismiss };
}
