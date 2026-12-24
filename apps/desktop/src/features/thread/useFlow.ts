import { useEffect, useMemo, useRef, useState } from "react";
import { splitReply } from "../../genui/parse";
import type { Part } from "../../genui/types";
import { advance, cutAt, type Flow } from "../../ui/flow";

/** Twice a frame would only mean reading the same Markdown twice as often. */
const REST_MS = 30;
/** The last words are still coming into view when all of them are out. */
const FADE_MS = 280;

const lengthOf = (parts: readonly Part[]) =>
  parts.reduce((sum, part) => sum + (part.kind === "text" ? part.text.length : 0), 0);

/** The parts as far as they are out. A component comes when the words before it
 *  have been shown. */
export function reveal(parts: readonly Part[], shown: number): Part[] {
  const out: Part[] = [];
  let left = shown;
  for (const part of parts) {
    if (part.kind === "text") {
      const text = cutAt(part.text, left);
      if (text) out.push({ kind: "text", text });
      if (text.length < part.text.length) break;
      left -= text.length;
    } else out.push(part);
  }
  return out;
}

const prefersStill = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A reply that is being written, shown at an even pace. What was there when it
 *  was opened is shown at once. */
export function useFlow(text: string, isDone: boolean): { parts: Part[]; isFlowing: boolean } {
  const parts = useMemo(() => splitReply(text), [text]);
  const total = lengthOf(parts);
  const flow = useRef<Flow>({ shown: total, speed: 0 });
  const [shown, setShown] = useState(total);
  const [isFlowing, setFlowing] = useState(false);
  const target = useRef({ total, isDone });
  target.current = { total, isDone };
  const isBehind = shown < total;

  useEffect(() => {
    if (!isBehind) return;
    if (prefersStill()) {
      flow.current = { shown: target.current.total, speed: 0 };
      setShown(target.current.total);
      return;
    }
    setFlowing(true);
    let last = performance.now();
    let frame = requestAnimationFrame(function step(now) {
      if (now - last >= REST_MS) {
        const { total: end, isDone: isLast } = target.current;
        flow.current = advance(flow.current, end, (now - last) / 1000, isLast);
        last = now;
        setShown(flow.current.shown);
      }
      frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  }, [isBehind]);

  const isOver = isDone && !isBehind;
  useEffect(() => {
    if (!isOver) return;
    const timer = setTimeout(() => setFlowing(false), FADE_MS);
    return () => clearTimeout(timer);
  }, [isOver]);

  // Shorter than before means it is another text, which starts whole.
  if (flow.current.shown > total) flow.current = { shown: total, speed: 0 };
  return { parts: isBehind ? reveal(parts, shown) : parts, isFlowing };
}
