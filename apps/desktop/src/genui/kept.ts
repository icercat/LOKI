import { useCallback, useState } from "react";

/** Outlives the component: what was turned to stays while another conversation
    is open. */
const kept = new Map<string, unknown>();

/** Like `useState`, for one part of one reply. */
export function useKept<T>(id: string, initial: T): [T, (next: T) => void] {
  const [value, setValue] = useState<T>(() => (kept.has(id) ? (kept.get(id) as T) : initial));
  const keep = useCallback(
    (next: T) => {
      kept.set(id, next);
      setValue(next);
    },
    [id],
  );
  return [value, keep];
}
