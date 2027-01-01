import { useEffect, useMemo, useRef, useState } from "react";
import { type Form, type ShapeOptions, idleDelay, idleForms, randomForm, useShapePace } from "./shapeShift";

export const RETURN_MS = 6_000;
const FIRST_MS = 3_000;
const LOAD_MS = 8_000;
const CHANNEL = "loki-shape-preview";

type PreviewResult = "busy" | "shown" | "failed";
type Request = { kind: "preview"; id: string };
type Response = { kind: PreviewResult; id: string };

// One-shot local messages. Never persist or replay a preview after a restart.
export function previewShift(report: (result: PreviewResult) => void) {
  let channel: BroadcastChannel;
  try {
    channel = new BroadcastChannel(CHANNEL);
  } catch {
    report("failed");
    return;
  }
  const id = crypto.randomUUID();
  const close = () => {
    window.clearTimeout(timeout);
    channel.close();
  };
  const finish = (result: PreviewResult) => {
    close();
    report(result);
  };
  const timeout = window.setTimeout(() => finish("failed"), LOAD_MS + 1_000);
  channel.onmessage = ({ data }: MessageEvent<Response>) => {
    if (data?.id === id && ["busy", "shown", "failed"].includes(data.kind)) finish(data.kind);
  };
  channel.postMessage({ kind: "preview", id } satisfies Request);
  return close;
}

interface Visit {
  form: Form;
  serial: number;
  reveal(): void;
}

/** An idle desktop may also be strolling. A chat, drag or privacy pause
 * interrupts a visit, but a short interruption must not reset the cooldown. */
export function useIdleShift(free: boolean | undefined, themeId: string, options: ShapeOptions) {
  const pace = useShapePace();
  const pool = useMemo(() => idleForms(options, themeId), [options, themeId]);
  const [visit, setVisit] = useState<Visit | null>(null);
  const previous = useRef<Form | null>(null);
  const due = useRef(0);
  const serial = useRef(0);

  useEffect(() => {
    due.current = 0;
  }, [pace, pool, free === undefined]);

  useEffect(() => {
    // Only the actual pet receives requests. Studio never participates.
    if (free === undefined) return;
    let channel: BroadcastChannel | undefined;
    try { channel = new BroadcastChannel(CHANNEL); } catch { /* Automatic shifts still work. */ }
    let timer: number | undefined;
    let pending: string | undefined;
    let active: Visit | null = null;

    const reply = (kind: PreviewResult) => {
      if (pending) channel?.postMessage({ kind, id: pending } satisfies Response);
      pending = undefined;
    };
    const available = () => free && !document.hidden && pool.length > 0;
    const schedule = () => {
      if (!available() || pace.value === "chat") return;
      timer = window.setTimeout(() => start(), Math.max(FIRST_MS, due.current - Date.now()));
    };
    const stop = () => {
      window.clearTimeout(timer);
      if (active) setVisit(null);
      active = null;
      reply("failed");
    };
    const leave = () => {
      stop();
      schedule();
    };
    const start = (request?: string) => {
      stop();
      pending = request;
      if (!available()) return reply("busy");
      const form = randomForm(pool, previous.current);
      if (!form) return reply("busy");
      // This is a loading deadline, not time subtracted from the visible pose.
      due.current = Date.now() + idleDelay(pace);
      timer = window.setTimeout(leave, LOAD_MS);
      let shown = false;
      const next: Visit = {
        form, serial: ++serial.current,
        reveal() {
          if (active !== next || shown) return;
          shown = true;
          previous.current = form;
          reply("shown");
          window.clearTimeout(timer);
          timer = window.setTimeout(leave, RETURN_MS);
        },
      };
      active = next;
      setVisit(next);
    };
    if (channel) channel.onmessage = ({ data }: MessageEvent<Request>) => {
      if (data?.kind === "preview" && typeof data.id === "string") start(data.id);
    };
    const opened = (event: StorageEvent) => {
      if (event.key === "loki.quick" || event.key === "loki.last-open") leave();
    };
    window.addEventListener("storage", opened);
    document.addEventListener("visibilitychange", leave);
    schedule();
    return () => {
      stop();
      channel?.close();
      window.removeEventListener("storage", opened);
      document.removeEventListener("visibilitychange", leave);
    };
  }, [free, pace, pool]);

  return free && visit && pool.includes(visit.form) ? visit : null;
}
