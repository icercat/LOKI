import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useEffect } from "react";
import { isTimerRunning } from "../genui/Timer";
import { isDesktop } from "../lib/platform";
import { useAttachments } from "./attachments";
import { useHearing } from "./hearing";
import { useHelpers } from "./helpers";
import { usePet } from "./pet";
import { usePromptSync } from "./promptSync";
import { isFinished } from "./reduce";
import { useSpeech } from "./speech";
import { useLoki } from "./store";

// The web demo simulates both Tauri and Windows inside its frames.
export function isUpdateDesktop(): boolean {
  return isDesktop && window.top === window && /\bWin(?:32|64|dows)\b/i.test(navigator.platform || navigator.userAgent);
}

const HEARTBEAT_MS = 15_000;
const INPUT_MS = 1_000;
const INPUTS = ["pointerdown", "pointermove", "keydown", "input", "change", "wheel", "drop"] as const;
const MEDIA = ["play", "pause", "ended"] as const;

function busy(edited: WeakSet<Element>): boolean {
  if (useHearing.getState().phase !== "idle" || useSpeech.getState().turnId !== null ||
      useLoki.getState().turns.some(turn => !isFinished(turn.status)) ||
      Object.values(useAttachments.getState()).some(files => files.length > 0) ||
      Object.values(useHelpers.getState()).some(helper => helper?.installing) ||
      usePet.getState().view?.state === "drawing" || usePromptSync.getState().busy || isTimerRunning()) {
    return true;
  }

  // Quick's draft only lives in its textarea. Never collect the contents of a field.
  const draft = document.querySelector<HTMLTextAreaElement>(".composer textarea, .quick-bar textarea");
  if (draft && draft.textLength > 0) return true;
  const preferences = document.querySelector(".settings-body, .welcome");
  if ((preferences && edited.has(preferences)) || document.querySelector('[data-update-dirty="true"]')) return true;
  // The OBS source can stay enabled indefinitely. Rust checks the actual OBS process.
  return !!document.querySelector(
    'dialog[open]:not(.settings), .memory-preview, [aria-label="語音試聽"] [aria-pressed="true"], ' +
    '[data-update-busy="true"]',
  ) || !!window.speechSynthesis?.speaking ||
    Array.from(document.querySelectorAll("audio")).some(audio => !audio.paused && !audio.ended);
}

let stopFollowing: (() => void) | undefined;

/** Segmented choices and preset buttons can change a form without a DOM input event. */
function changedChoice(target: Element): boolean {
  if (target.matches('.voice-presets [aria-pressed="true"], .nearby-host[aria-pressed="true"]')) return true;
  if (!target.matches('[role="radio"][aria-checked="true"]')) return false;
  if (target.closest(".welcome, form.settings-form")) return true;
  return target.matches(".settings-section > .segments > button") &&
    !!target.closest(".settings-section")?.querySelector("form.settings-form");
}

/** Each webview has its own stores and reports only its two activity flags. */
export function followUpdateActivity(): () => void {
  if (!isUpdateDesktop()) return () => {};
  if (stopFollowing) return stopFollowing;

  let lastBusy: boolean | undefined;
  let lastInput = -Infinity;
  let interacted = false;
  let failed = false;
  // Settings keys each page separately. Protect an edit until that page unmounts
  // without retaining a form or looking at any field (which could be a token).
  const edited = new WeakSet<Element>();
  const markEdited = (target: Element) => {
    // An editor that publishes its own state can also clear it on save or discard.
    if (target.closest("[data-update-dirty]")) return;
    const page = target.closest('.settings-body:not([data-page="update"]), .welcome');
    if (page) edited.add(page);
  };
  const report = (force = false) => {
    const next = busy(edited);
    if (!force && next === lastBusy) return;
    lastBusy = next;
    const hadInput = interacted;
    interacted = false;
    void invoke<void>("update_activity", { busy: next, interacted: hadInput }).then(
      () => { failed = false; },
      () => {
        interacted ||= hadInput;
        if (!failed) console.warn("無法回報更新所需的閒置狀態，稍後會再試。");
        failed = true;
      },
    );
  };
  const changed = () => report();
  const input = (event: Event) => {
    const editing = event.type === "input" || event.type === "change";
    if (editing && event.target instanceof Element) markEdited(event.target);
    interacted = true;
    const now = performance.now();
    if (now - lastInput >= INPUT_MS) {
      lastInput = now;
      report(true);
    } else if (editing || event.type === "click") {
      changed();
    }
  };
  const subscriptions = [
    useLoki.subscribe((state, before) => { if (state.turns !== before.turns) changed(); }),
    useHearing.subscribe(changed), useSpeech.subscribe(changed),
    useAttachments.subscribe(changed), useHelpers.subscribe(changed), usePet.subscribe(changed),
    usePromptSync.subscribe(changed),
  ];
  for (const name of INPUTS) window.addEventListener(name, input, { capture: true, passive: true });
  // The timer registry changes in React's click handler, after pointer/key capture.
  window.addEventListener("click", input);
  for (const name of MEDIA) document.addEventListener(name, changed, true);
  const previews = new MutationObserver(records => {
    for (const record of records) {
      if (record.oldValue === "false" && record.target instanceof Element && changedChoice(record.target)) {
        markEdited(record.target);
      }
    }
    if (records.some(record => record.type === "attributes" ||
        record.addedNodes[0] instanceof Element || record.removedNodes[0] instanceof Element)) changed();
  });
  previews.observe(document.body, {
    subtree: true, childList: true, attributeOldValue: true,
    attributeFilter: ["aria-pressed", "aria-checked", "disabled", "open", "data-page", "data-update-dirty", "data-update-busy"],
  });
  // Hidden webviews may throttle timers. Rust pings both windows before installing.
  // Retry a failed registration on the existing heartbeat, never on a second timer.
  let ping: Promise<UnlistenFn | undefined> | undefined;
  const heartbeat = () => {
    ping ??= listen<null>("update-ping", () => {
      if (stopFollowing === stop) report(true);
    }).catch(() => {
      ping = undefined;
      console.warn("無法接收更新前的閒置確認，稍後會再試。");
      return undefined;
    });
    report(true);
  };
  const timer = window.setInterval(heartbeat, HEARTBEAT_MS);
  const stop = () => {
    if (stopFollowing !== stop) return;
    stopFollowing = undefined;
    window.clearInterval(timer);
    void ping?.then(unlisten => unlisten?.()).catch(() => console.warn("無法停止接收更新前的閒置確認。"));
    previews.disconnect();
    for (const unsubscribe of subscriptions) unsubscribe();
    for (const name of INPUTS) window.removeEventListener(name, input, true);
    window.removeEventListener("click", input);
    for (const name of MEDIA) document.removeEventListener(name, changed, true);
    document.removeEventListener("visibilitychange", heartbeat);
    window.removeEventListener("pagehide", stop);
  };
  stopFollowing = stop;
  document.addEventListener("visibilitychange", heartbeat);
  window.addEventListener("pagehide", stop);
  heartbeat();
  return stop;
}

export function UpdateActivity() {
  useEffect(() => {
    // StrictMode can dispose the first mount before it needs any native listeners.
    let active = true;
    let stop: (() => void) | undefined;
    queueMicrotask(() => { if (active) stop = followUpdateActivity(); });
    return () => {
      active = false;
      stop?.();
    };
  }, []);
  return null;
}
