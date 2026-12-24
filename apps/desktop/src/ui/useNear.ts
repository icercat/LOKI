import { useEffect, useRef, useState } from "react";

const AHEAD = "800px 0px";

/** Turns true once the element comes near the visible part, and stays so. */
export function useNear() {
  const node = useRef<HTMLDivElement>(null);
  const [isNear, setNear] = useState(typeof IntersectionObserver === "undefined");
  useEffect(() => {
    if (isNear || !node.current) return;
    const watcher = new IntersectionObserver(
      (entries) => {
        if (entries.some(({ isIntersecting }) => isIntersecting)) setNear(true);
      },
      { rootMargin: AHEAD },
    );
    watcher.observe(node.current);
    return () => watcher.disconnect();
  }, [isNear]);
  return { node, isNear };
}
