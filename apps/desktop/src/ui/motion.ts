import { useMemo, useSyncExternalStore } from "react";

/** WebView receives system accessibility changes even while the app stays open. */
export function useReducedMotion() {
  const media = useMemo(() => {
    const query = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    return {
      current: () => query?.matches ?? false,
      subscribe: (notify: () => void) => {
        query?.addEventListener?.("change", notify);
        return () => query?.removeEventListener?.("change", notify);
      },
    };
  }, []);
  return useSyncExternalStore(media.subscribe, media.current, () => true);
}
