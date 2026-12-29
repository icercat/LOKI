import { invoke } from "@tauri-apps/api/core";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { isDesktop, type WatchSettings } from "../lib/platform";
import { RequestError } from "../lib/socket";
import { useAudio } from "./audioOptions";
import { type LokiState, request, useLoki } from "./store";

export interface StressModel {
  role: string;
  name: string;
  state: "queued" | "loading" | "ready" | "failed" | "skipped" | "evicted";
  detail: string;
  vram_mb: number | null;
  source: "ollama" | "process" | "delta" | null;
}

export interface StressSnapshot {
  active: boolean;
  vram: { card: string; used_mb: number; total_mb: number; free_mb: number } | null;
  min_free_mb: number | null;
  peak_used_mb: number | null;
  models: StressModel[];
}

type Side = "local" | "server";
type Operation = "start" | "poll" | "stop";
export interface Reading {
  phase: "idle" | "starting" | "running" | "waiting" | "stopping" | "stopped" | "failed";
  snapshot: StressSnapshot | null;
  message?: string;
}

const IDLE: Reading = { phase: "idle", snapshot: null };
const EMPTY = { local: IDLE, server: IDLE };
const POLL_MS = 3_000;
const LEASE_MS = 60_000;

function visionModel(watch: WatchSettings | undefined, url: string): string | null {
  // Both periodic and game capture use enabled. A game mode can be saved
  // without permission to capture (for example, until a window is picked).
  if (!watch?.enabled || watch.local_vision) return null;
  if (watch.host && watch.host !== url) return null;
  return watch.model?.trim() ?? "";
}

function remoteSnapshot(value: unknown): StressSnapshot {
  // Older hosts may not implement this form. Never display a raw server error.
  const snapshot = value as StressSnapshot | null;
  if (!snapshot || typeof snapshot.active !== "boolean" || !Array.isArray(snapshot.models) ||
      !snapshot.models.every(model => model && typeof model.role === "string" &&
        typeof model.name === "string" && typeof model.detail === "string" &&
        ["queued", "loading", "ready", "failed", "skipped", "evicted"].includes(model.state) &&
        (model.source == null || ["ollama", "process", "delta"].includes(model.source))) ||
      (snapshot.vram !== null && (typeof snapshot.vram?.card !== "string" ||
        ![snapshot.vram.used_mb, snapshot.vram.total_mb, snapshot.vram.free_mb].every(Number.isFinite)))) {
    throw new Error("Unsupported stress response");
  }
  return snapshot;
}

/** One serial request loop per machine. Slow server replies never delay local readings. */
function monitor(
  side: Side,
  send: (op: Operation) => Promise<StressSnapshot>,
  publish: (reading: Reading) => void,
) {
  let snapshot: StressSnapshot | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastContact = Date.now();
  let pending = false;
  let stopping = false;
  let done = false;

  const finish = (message?: string) => {
    done = true;
    publish({ phase: message ? "failed" : "stopped", snapshot, message });
  };
  const release = async () => {
    try {
      const final = await send("stop");
      if (!snapshot || final.models.length || final.vram) snapshot = final;
      finish();
    } catch {
      finish("無法確認是否已停止。停止輪詢 60 秒後，後端會自動釋放測試資源。");
    }
  };
  const sample = async (op: "start" | "poll") => {
    if (done || stopping) return;
    if (op === "poll" && Date.now() - lastContact >= LEASE_MS) {
      finish("超過 60 秒沒有取得新資料，請重新開始測試。");
      return;
    }
    pending = true;
    try {
      const next = await send(op);
      if (!snapshot || next.active || next.models.length || next.vram) snapshot = next;
      if (stopping) return;
      lastContact = Date.now();
      if (!next.active) return finish();
      publish({ phase: "running", snapshot });
    } catch (error) {
      if (stopping) return;
      const transient = error instanceof RequestError && ["offline", "timeout", "busy"].includes(error.code);
      if (op === "poll" && transient) {
        publish({ phase: "waiting", snapshot, message: "暫時失聯，顯示上次觀測。正在重試，60 秒未聯絡將自動釋放。" });
      } else {
        const reason = error instanceof Error ? error.message : error;
        const problem = reason === "此電腦已有另一個壓力測試進行中"
          ? "這台電腦已有其他壓力測試，請先停止該測試。"
          : side === "local" ? "無法取得本機測試資料，請確認本機模型服務後再試。"
          : transient ? "無法連上伺服器，請確認連線後再試。"
          : "伺服器無法提供測試資料。請確認管理權限及伺服器版本，舊版可能不支援。";
        if (op === "poll" || (error instanceof RequestError && error.code === "timeout")) {
          // The controller may still hold models after a lost response.
          publish({ phase: "stopping", snapshot });
          await send("stop").catch(() => undefined);
        }
        finish(problem);
        return;
      }
    } finally {
      pending = false;
      if (stopping && !done) void release();
    }
    timer = setTimeout(() => void sample("poll"), POLL_MS);
  };
  publish({ phase: "starting", snapshot });
  void sample("start");
  return () => {
    if (done || stopping) return;
    stopping = true;
    clearTimeout(timer);
    publish({ phase: "stopping", snapshot });
    // Order stop after an in-flight start, even when the page has unmounted.
    if (!pending) void release();
  };
}

/** A run belongs to this page and this exact connection, never to a URL alone. */
export function useStress(watch?: WatchSettings) {
  const session = useLoki(state => state.session);
  const server = useLoki(state => state.session?.mode === "remote" && state.welcome?.can_configure === true);
  const device = useLoki(state => state.welcome?.device_id);
  const [readings, setReadings] = useState(EMPTY);
  const run = useRef<Array<() => void> | null>(null);
  const url = session?.url;
  const current = useCallback((state: LokiState) =>
    state.session === session && state.session?.url === url &&
    (!server || (state.welcome?.can_configure === true && state.welcome.device_id === device)),
  [session, url, server, device]);
  const running = Object.values(readings).some(({ phase }) =>
    phase === "starting" || phase === "running" || phase === "waiting");
  const stopping = !running && Object.values(readings).some(({ phase }) => phase === "stopping");
  const busy = running || stopping;

  useLayoutEffect(() => {
    setReadings(EMPTY);
    const leave = () => {
      const old = run.current;
      run.current = null;
      old?.forEach(stop => stop());
    };
    const reset = () => {
      leave();
      setReadings(EMPTY);
    };
    window.addEventListener("pagehide", reset);
    const unsubscribe = useLoki.subscribe((next, before) => {
      if (!run.current) return;
      if ((before.settingsOpen && !next.settingsOpen) || !current(next)) reset();
    });
    return () => {
      unsubscribe();
      window.removeEventListener("pagehide", reset);
      leave();
    };
  }, [current]);

  const start = () => {
    if (!isDesktop || !session || busy || !current(useLoki.getState())) return;
    const id = crypto.randomUUID();
    const stops: Array<() => void> = [];
    run.current = stops;
    const update = (side: Side) => (reading: Reading) => {
      if (run.current === stops) setReadings(previous => ({ ...previous, [side]: reading }));
    };
    const { local, wake, system } = useAudio.getState();
    stops.push(monitor("local", op => {
      const value = op === "start" ? { op, id, local_hearing: local, wake, system_voice: system } : { op, id };
      return invoke<StressSnapshot>("vram_stress", { value });
    }, update("local")));
    if (server) {
      const vision_model = visionModel(watch, session.url);
      stops.push(monitor("server", async op => {
        // request() uses the current socket. Recheck even for deferred cleanup.
        const now = useLoki.getState();
        if (!current(now)) throw new Error("Host changed");
        if (now.link !== "online") throw new RequestError("offline", "");
        const value = op === "start" ? { op, id, vision_model } : { op, id };
        const reply = await request({ type: "settings.form", data: { action: "vram_stress", value } });
        return remoteSnapshot(reply.type === "settings.form" ? reply.data.value : null);
      }, update("server")));
    }
  };

  return {
    readings, busy, stopping, start, server, embedded: session?.mode === "embedded",
    canStart: isDesktop && !!session && !busy,
    stop: () => run.current?.forEach(stop => stop()),
  };
}
