import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

/** This close to the end counts as being there. */
const NEAR_PX = 24;
/** The part of the way that is left after each frame of catching up. */
const LEFT_PER_FRAME = 0.8;

const prefersStill = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

interface Following {
  scroller: RefObject<HTMLDivElement | null>;
  onScroll(): void;
  /** Whether the reader has gone back to read something. */
  isAway: boolean;
  toEnd(): void;
  /** Stays where it is, whatever grows. */
  letGo(): void;
}

/** Keeps the end in sight until the reader scrolls up. `jumps` changes when the
 *  end should be shown at once; `grows` whenever the page may be longer. */
export function useFollow(jumps: unknown[], grows: unknown): Following {
  const scroller = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const lastTop = useRef(0);
  const frame = useRef(0);
  const [isAway, setAway] = useState(false);

  const jump = () => {
    const element = scroller.current;
    if (element) element.scrollTop = element.scrollHeight;
  };

  // A new line moves the page by its height. In one step that is a jolt.
  const glide = () => {
    const element = scroller.current;
    if (!element || !following.current || frame.current) return;
    const left = element.scrollHeight - element.clientHeight - element.scrollTop;
    if (left > element.clientHeight || prefersStill()) return jump();
    if (left < 1) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      if (!following.current) return;
      // Whole pixels, because some screens round smaller steps away.
      element.scrollTop += Math.ceil(left * (1 - LEFT_PER_FRAME));
      glide();
    });
  };

  const onScroll = () => {
    const element = scroller.current;
    if (!element) return;
    const distance = element.scrollHeight - element.scrollTop - element.clientHeight;
    // Only going up is leaving: while a reply grows, the end is always ahead.
    if (element.scrollTop < lastTop.current && distance > NEAR_PX) following.current = false;
    if (distance < NEAR_PX) following.current = true;
    lastTop.current = element.scrollTop;
    setAway(!following.current);
  };

  // Runs on purpose when these change: these are the triggers
  useLayoutEffect(() => {
    following.current = true;
    setAway(false);
    jump();
  }, jumps);
  // Runs on purpose when this changes: every update may grow the page
  useLayoutEffect(glide, [grows]);

  // A panel opening or a card growing must not push the end out of sight.
  useEffect(() => {
    const element = scroller.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const watcher = new ResizeObserver(glide);
    watcher.observe(element);
    for (const child of element.children) watcher.observe(child);
    return () => watcher.disconnect();
  }, jumps);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const toEnd = () => {
    following.current = true;
    setAway(false);
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: "smooth" });
  };
  // Nothing changes for the reader until the end is out of sight.
  const letGo = useCallback(() => {
    following.current = false;
  }, []);
  return { scroller, onScroll, isAway, toEnd, letGo };
}
