import { useEffect, useRef, useState } from "react";

const AHEAD = "800px 0px";

/** What scrolls it. The margin counts only from there: anything between it and
    the window cuts off what lies outside. */
function scrollerOf(node: Element): Element | null {
  for (let above = node.parentElement; above; above = above.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(above).overflowY)) return above;
  }
  return null;
}

/** Turns true once the element comes near the visible part, and stays so. */
export function useNear<T extends HTMLElement = HTMLDivElement>() {
  const node = useRef<T>(null);
  const [isNear, setNear] = useState(typeof IntersectionObserver === "undefined");
  useEffect(() => {
    if (isNear || !node.current) return;
    const watcher = new IntersectionObserver(
      (entries) => {
        if (entries.some(({ isIntersecting }) => isIntersecting)) setNear(true);
      },
      { root: scrollerOf(node.current), rootMargin: AHEAD },
    );
    watcher.observe(node.current);
    return () => watcher.disconnect();
  }, [isNear]);
  return { node, isNear };
}
