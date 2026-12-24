import { useEffect, useRef } from "react";

/** Moves the focus to the element when `key` changes: what was pressed is gone
    by then, and the keyboard would start again from the top of the page. */
export function useFocusAfter<T extends HTMLElement>(key: unknown) {
  const node = useRef<T>(null);
  const last = useRef(key);
  useEffect(() => {
    if (last.current === key) return;
    last.current = key;
    node.current?.focus({ preventScroll: true });
  }, [key]);
  return node;
}
