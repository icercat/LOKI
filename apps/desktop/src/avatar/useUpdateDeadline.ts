import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { isDesktop } from "../lib/platform";

/** Keep the countdown reachable when only the pet is visible. No OBS output. */
export function useUpdateDeadline(studio: boolean) {
  const [deadline, setDeadline] = useState<number | null>(null);
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    if (studio || !isDesktop || !/Win/i.test(navigator.platform || navigator.userAgent)) return;
    let active = true;
    const stop = listen<number | null>("update-deadline", ({ payload }) => {
      if (active) setDeadline(payload);
    });
    return () => {
      active = false;
      void stop.then(unlisten => unlisten()).catch(console.error);
    };
  }, [studio]);

  useEffect(() => {
    if (deadline === null) {
      setSeconds(0);
      return;
    }
    const refresh = () => setSeconds(Math.max(0, Math.ceil((deadline - Date.now()) / 1000)));
    refresh();
    const timer = window.setInterval(refresh, 1000);
    return () => window.clearInterval(timer);
  }, [deadline]);

  const postpone = () => {
    void invoke("update_postpone").then(() => setDeadline(null)).catch(console.error);
  };
  return { seconds, postpone };
}
