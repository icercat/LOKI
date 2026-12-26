import { useEffect } from "react";
import {
  claimQuickListen, onQuickHidden, onQuickListenDisabled, onQuickListenReady, onQuickShown, onQuickTalk,
} from "../lib/platform";
import { useAudio } from "../state/audioOptions";
import { cancelListening, startListening, stopListening, useHearing } from "../state/hearing";
import { useCanDictate } from "../ui/TalkButton";

/** Only a one-use permission from the native wake handler starts hands-free
 * recording. A normal opening, greeting preview or event alone cannot do it. */
export function useQuickMic(onText: (text: string) => void) {
  const canHear = useCanDictate();
  useEffect(() => {
    let active = true;
    let revision = 0;
    let allowed = true;
    const invalidate = () => {
      revision++;
      allowed = false;
      if (useHearing.getState().automatic) cancelListening();
    };
    const entered = () => {
      revision++;
      allowed = true;
    };
    async function ready() {
      if (!active || !canHear || !allowed || !useAudio.getState().wake) return;
      const at = revision;
      if (!(await claimQuickListen().catch(() => false))) return;
      if (!active || at !== revision || !document.hasFocus() || document.hidden ||
          !useAudio.getState().wake || useHearing.getState().phase !== "idle") return;
      allowed = false;
      void startListening(onText, "wake");
    }
    const off = useAudio.subscribe((next, prev) => {
      if (!next.wake || next.local !== prev.local || next.input !== prev.input) invalidate();
    });
    const subscriptions = [
      onQuickShown(entered), onQuickHidden(invalidate), onQuickListenDisabled(invalidate),
      onQuickListenReady(() => void ready()),
      onQuickTalk(down => {
        if (!active) return;
        if (!down) return stopListening();
        invalidate();
        if (canHear) void startListening(onText);
      }),
    ];
    // A cold webview may have missed the notification during startup.
    void Promise.all(subscriptions).then(ready).catch(() => {});
    window.addEventListener("blur", invalidate);
    window.addEventListener("pagehide", invalidate);
    window.addEventListener("beforeinput", invalidate);
    window.addEventListener("pointerdown", invalidatePending);
    function invalidatePending() {
      // A click on the recording button must still be able to finish it.
      allowed = false;
      revision++;
    }
    return () => {
      active = false;
      invalidate();
      off();
      window.removeEventListener("blur", invalidate);
      window.removeEventListener("pagehide", invalidate);
      window.removeEventListener("beforeinput", invalidate);
      window.removeEventListener("pointerdown", invalidatePending);
      for (const subscription of subscriptions) void subscription.then(stop => stop());
    };
  }, [canHear, onText]);

  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const bus = new BroadcastChannel("loki-quick-mic");
    let timer = 0;
    const off = useHearing.subscribe(({ phase }) => {
      window.clearInterval(timer);
      const busy = phase !== "idle";
      bus.postMessage(busy);
      if (busy) timer = window.setInterval(() => bus.postMessage(true), 1_000);
    });
    return () => {
      off();
      window.clearInterval(timer);
      bus.close();
    };
  }, []);
}
