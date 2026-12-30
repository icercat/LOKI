import { useMemo, useSyncExternalStore } from "react";

/** WebView receives system accessibility changes even while the app stays open. */
export function useReducedMotion(enabled = true) {
  const media = useMemo(() => {
    const query = enabled ? window.matchMedia?.("(prefers-reduced-motion: reduce)") : undefined;
    return {
      current: () => query?.matches ?? false,
      subscribe: (notify: () => void) => {
        query?.addEventListener?.("change", notify);
        return () => query?.removeEventListener?.("change", notify);
      },
    };
  }, [enabled]);
  return useSyncExternalStore(media.subscribe, media.current, () => true);
}
