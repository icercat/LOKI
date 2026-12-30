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

// Same-origin windows share the preference. A storage event reaches all other
// windows, and the local event updates the preview in the one that saved it.
const KEY = "loki.character-motion";
function subscribe(notify: () => void) {
  const changed = (event: StorageEvent) => {
    if (!event.key || event.key === KEY) notify();
  };
  window.addEventListener("storage", changed);
  window.addEventListener(KEY, notify);
  return () => {
    window.removeEventListener("storage", changed);
    window.removeEventListener(KEY, notify);
  };
}

function override() {
  try { return localStorage.getItem(KEY) === "on"; }
  catch { return false; }
}

export function setCharacterMotion(on: boolean) {
  if (on) localStorage.setItem(KEY, "on");
  else localStorage.removeItem(KEY);
  window.dispatchEvent(new Event(KEY));
}

export function useCharacterMotion() {
  const reduced = useReducedMotion();
  const always = useSyncExternalStore(subscribe, override, () => false);
  return { reduced, always, still: reduced && !always };
}
