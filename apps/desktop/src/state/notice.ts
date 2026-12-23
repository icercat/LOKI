import { useEffect } from "react";
import { dismissNotice, useLoki } from "./store";

const NOTICE_MS = 5_000;

/** The notice to show now. It goes away by itself. */
export function useNotice(): string | null {
  const notice = useLoki((state) => state.notice);
  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(dismissNotice, NOTICE_MS);
    return () => clearTimeout(timer);
  }, [notice]);
  return notice;
}
