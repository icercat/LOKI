import { useEffect, useRef } from "react";
import {
  claimQuickListen, onQuickHidden, onQuickListenDisabled, onQuickListenReady, onQuickShown, onQuickTalk,
} from "../lib/platform";
import { useAudio } from "../state/audioOptions";
import { cancelListening, type Deliver, startListening, stopListening, useHearing } from "../state/hearing";
import { useDirectOmni } from "../state/store";
import { usePrivacy } from "../state/privacy";
import { useCanDictate } from "../ui/TalkButton";

/** Only a one-use permission from the native wake handler starts hands-free
 * recording. A normal opening, greeting preview or event alone cannot do it. */
export function useQuickMic(onText: Deliver) {
  const canHear = useCanDictate();
  const direct = useDirectOmni();
  const needsOpening = useRef(false);
  const holding = useRef(false);
  useEffect(() => {
    let active = true;
    let revision = 0;
    let allowed = !needsOpening.current;
    let subscribed = false;
    const invalidate = () => {
      revision++;
      allowed = false;
      if (useHearing.getState().automatic) cancelListening();
    };
    const entered = () => {
      const { paused, epoch } = usePrivacy.getState();
      if (!active || (paused && (epoch >= 0 || needsOpening.current))) return;
      needsOpening.current = false;
      revision++;
      allowed = true;
    };
    async function ready() {
      if (!active || !canHear || !allowed || usePrivacy.getState().paused || !useAudio.getState().wake) return;
      const at = revision;
      if (!(await claimQuickListen().catch(() => false))) return;
      if (!active || !allowed || at !== revision || usePrivacy.getState().paused || !document.hasFocus() || document.hidden ||
          !useAudio.getState().wake || useHearing.getState().phase !== "idle") return;
      allowed = false;
      void startListening(onText, "wake", direct);
    }
    const off = useAudio.subscribe((next, prev) => {
      if (!next.wake || next.input !== prev.input) invalidate();
    });
    // A pending claim or delayed key-up belongs to the previous opening.
    // Resume alone cannot grant permission for another automatic recording.
    const pause = () => {
      needsOpening.current = true;
      holding.current = false;
      invalidate();
    };
    const offPrivacy = usePrivacy.subscribe((next, before) => {
      // Native windows start closed until the first snapshot. Only that
      // transition may recheck a wake missed during startup.
      if (before.paused && before.epoch < 0 && next.epoch >= 0 && !next.paused) {
        if (subscribed) void ready();
      } else if ((next.paused && (!before.paused || next.epoch >= 0)) ||
                 (before.epoch >= 0 && next.epoch !== before.epoch)) {
        pause();
      }
    });
    const initial = usePrivacy.getState();
    if (initial.paused && initial.epoch >= 0) pause();
    const subscriptions = [
      onQuickShown(entered), onQuickHidden(invalidate), onQuickListenDisabled(invalidate),
      onQuickListenReady(() => void ready()),
      onQuickTalk(down => {
        if (!active || usePrivacy.getState().paused) return;
        if (!down) {
          if (holding.current) stopListening();
          holding.current = false;
          return;
        }
        invalidate();
        if (canHear && useHearing.getState().phase === "idle") {
          holding.current = true;
          void startListening(onText, "manual", direct);
        }
      }),
    ];
    // A cold webview may have missed the notification during startup.
    void Promise.all(subscriptions).then(() => {
      subscribed = true;
      return ready();
    }).catch(() => {});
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
      offPrivacy();
      window.removeEventListener("blur", invalidate);
      window.removeEventListener("pagehide", invalidate);
      window.removeEventListener("beforeinput", invalidate);
      window.removeEventListener("pointerdown", invalidatePending);
      for (const subscription of subscriptions) void subscription.then(stop => stop());
    };
  }, [canHear, direct, onText]);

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
