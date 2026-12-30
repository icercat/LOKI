import { useEffect, useMemo, useRef, useState } from "react";
import { splitReply } from "../../genui/parse";
import type { Part } from "../../genui/types";
import { recordAnimationStall } from "../../state/diagnostics";
import { useReducedMotion } from "../../ui/motion";
import { advance, cutAt, type Flow } from "../../ui/flow";

/** Twice a frame would only mean reading the same Markdown twice as often. */
const REST_MS = 30;
const STALL_MS = 500;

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

/** A reply that is being written, shown at an even pace. What was there when it
 *  was opened is shown at once. */
export function useFlow(text: string, isDone: boolean): { parts: Part[]; isFlowing: boolean } {
  const parts = useMemo(() => splitReply(text), [text]);
  const total = lengthOf(parts);
  const flow = useRef<Flow>({ shown: total, speed: 0 });
  const [shown, setShown] = useState(total);
  const target = useRef(total);
  target.current = total;
  // WebView can suspend frames in the background. Commit final content and
  // controls in the render that receives them, independent of animation.
  const [stalled, setStalled] = useState(false);
  const reduced = useReducedMotion(!isDone && !stalled);
  const animate = !isDone && !stalled && !reduced;
  // Never rewind text already read in reduced-motion mode.
  const visible = Math.max(shown, flow.current.shown);
  const isBehind = animate && visible < total;

  useEffect(() => {
    if (!isBehind) return;
    let last = performance.now();
    let progress = last;
    const watchdog = setInterval(() => {
      if (performance.now() - progress < STALL_MS) return;
      clearInterval(watchdog);
      recordAnimationStall();
      setStalled(true);
    }, STALL_MS);
    let frame = requestAnimationFrame(function step(now) {
      if (now - last >= REST_MS) {
        flow.current = advance(flow.current, target.current, (now - last) / 1000);
        last = now;
        progress = performance.now();
        setShown(flow.current.shown);
      }
      frame = requestAnimationFrame(step);
    });
    return () => {
      clearInterval(watchdog);
      cancelAnimationFrame(frame);
    };
  }, [isBehind]);

  if (!animate || flow.current.shown > total) flow.current = { shown: total, speed: 0 };
  return { parts: isBehind ? reveal(parts, visible) : parts, isFlowing: isBehind };
}
