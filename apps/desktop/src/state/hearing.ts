import { announceCharacter } from "../lib/companion";
// Hold to talk: records while held, then asks the host what was said.
import { invoke } from "@tauri-apps/api/core";
import { useAudio } from "./audioOptions";
import { create } from "zustand";
import { helperStatus, noteUsage } from "../lib/platform";
import { RequestError } from "../lib/socket";
import { encodeWav, SAMPLE_RATE, samplesOf, toBase64 } from "../lib/wav";
import { stopReading } from "./speech";
import { notify, request } from "./store";

/** What one message to the host has room for. */
export const LONGEST_MS = 60_000;
/** Shorter than this is a slip of the finger. */
const SHORTEST_S = 0.3;
const TRANSCRIPT_TIMEOUT_MS = 70_000;
const MISSING_LOCAL = "請先下載本機語音辨識元件，或關閉「在這台電腦聽寫」以使用原本的聽寫服務。";

type Phase = "idle" | "opening" | "listening" | "writing";

export const useHearing = create<{ phase: Phase }>(() => ({ phase: "idle" }));
const enter = (phase: Phase) => {
  useHearing.setState({ phase });
  announceCharacter({ type: "agent.state", state: phase === "listening" ? "listening" : phase === "writing" ? "thinking" : "idle" });
};

interface Session {
  local: boolean;
  isOver: boolean;
  stream: MediaStream | null;
  recorder: MediaRecorder | null;
  meter: { context: AudioContext; analyser: AnalyserNode } | null;
  limit: ReturnType<typeof setTimeout> | undefined;
}

let session: Session | null = null;
/** Let go, but its words have not arrived yet. */
let unwritten: Session | null = null;

const reasonOf = (error: unknown): string => {
  if (error === MISSING_LOCAL || String(error).includes("not downloaded yet")) return MISSING_LOCAL;
  const name = error instanceof Error ? error.name : "";
  if (name === "NotAllowedError") return "麥克風沒有開放給 Loki，可在系統的隱私權設定開啟";
  if (name === "NotFoundError") return "找不到麥克風";
  if (error instanceof RequestError) {
    if (error.code === "hearing_failed") return "聽寫服務沒有回應，確認它正在執行";
    if (error.code === "no_hearing") return "先在設定開啟聽寫";
    if (error.code === "busy") return "上一段還在聽寫，稍候再試";
    if (error.code === "offline") return "目前沒有連線，稍候再試";
  }
  return "無法聽寫，再試一次";
};

function release(done: Session): void {
  clearTimeout(done.limit);
  for (const track of done.stream?.getTracks() ?? []) track.stop();
  void done.meter?.context.close().catch(() => undefined);
}

/** How loud it is right now, from 0 to 1. */
export function loudness(): number {
  const analyser = session?.meter?.analyser;
  if (!analyser) return 0;
  const samples = new Float32Array(analyser.fftSize);
  analyser.getFloatTimeDomainData(samples);
  const power = samples.reduce((sum, sample) => sum + sample * sample, 0) / samples.length;
  return Math.min(1, Math.sqrt(power) * 6);
}

function measure(stream: MediaStream): Session["meter"] {
  try {
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    analyser.fftSize = 512;
    context.createMediaStreamSource(stream).connect(analyser);
    return { context, analyser };
  } catch {
    return null; // Only the level display is lost.
  }
}

/** An explicit manual recording only. Wake detections never enter this buffer. */
export const useReplay = create<{ clip: Blob | null; source: string; text: string }>(() => ({
  clip: null, source: "", text: "",
}));
let expires: number | undefined;
export function eraseReplay() {
  window.clearTimeout(expires);
  useReplay.setState({ clip: null, text: "", source: "" });
}
export function keepTail(samples: Float32Array) {
  const tail = samples.slice(-20 * SAMPLE_RATE);
  const clip = new Blob([encodeWav(tail).slice().buffer], { type: "audio/wav" });
  useReplay.setState({ clip, text: "", source: useAudio.getState().source });
  expires = window.setTimeout(eraseReplay, 30_000);
}

async function write(recorded: Blob, owner: Session): Promise<string> {
  const samples = await samplesOf(recorded);
  if (unwritten !== owner || owner.isOver) return "";
  if (samples.length < SHORTEST_S * SAMPLE_RATE) return "";
  if (useAudio.getState().replay) keepTail(samples);
  const audio = toBase64(encodeWav(samples.subarray(0, (LONGEST_MS / 1000) * SAMPLE_RATE)));
  if (owner.local) return invoke<string>("local_transcript", { audio });
  const answer = await request(
    { type: "transcript.get", data: { audio, media_type: "audio/wav" } },
    TRANSCRIPT_TIMEOUT_MS,
  );
  return answer.type === "transcript" ? answer.data.text.trim() : "";
}

/** Records until `stopListening`, then hands over the words, if there are any. */
export async function startListening(deliver: (text: string) => unknown): Promise<void> {
  if (useHearing.getState().phase !== "idle") return;
  eraseReplay();
  stopReading();
  enter("opening");
  const current: Session = {
    local: useAudio.getState().local,
    isOver: false,
    stream: null,
    recorder: null,
    meter: null,
    limit: undefined,
  };
  session = current;
  try {
    if (current.local) {
      const ear = await helperStatus("hearing");
      if (current.isOver) return;
      if (!ear.installed) throw MISSING_LOCAL;
    }
    if (!navigator.mediaDevices) throw new DOMException("", "NotFoundError");
    current.stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        ...(useAudio.getState().input ? { deviceId: { exact: useAudio.getState().input } } : {}),
        channelCount: 1, echoCancellation: true, noiseSuppression: true },
    });
    if (current.isOver) return release(current);
    const pieces: Blob[] = [];
    const recorder = new MediaRecorder(current.stream);
    current.recorder = recorder;
    recorder.ondataavailable = ({ data }) => pieces.push(data);
    recorder.onstop = () => {
      release(current);
      if (current.isOver) return;
      session = null;
      unwritten = current;
      enter("writing");
      void write(new Blob(pieces, { type: recorder.mimeType }), current)
        .then((text) => {
          if (current.isOver) return;
          if (useReplay.getState().clip) useReplay.setState({ text });
          if (text) deliver(text);
          else notify("沒有聽到說話的聲音");
        })
        .catch((error: unknown) => {
          if (current.isOver) return;
          noteUsage({ kind: "error", code: "hearing_failed" });
          notify(reasonOf(error));
        })
        .finally(() => {
          if (current.isOver) return;
          unwritten = null;
          enter("idle");
        });
    };
    recorder.start();
    current.meter = measure(current.stream);
    current.limit = setTimeout(stopListening, LONGEST_MS);
    enter("listening");
  } catch (error) {
    release(current);
    if (current.isOver) return;
    session = null;
    enter("idle");
    notify(reasonOf(error));
  }
}

/** Let go: write down what was said. */
export function stopListening(): void {
  if (!session) return;
  if (session.recorder?.state === "recording") {
    session.recorder.stop();
  } else if (!session.recorder) {
    cancelListening();
    notify("麥克風還沒準備好，再按一次");
  }
}

/**
 * Throws the recording away, or its words if they are still being written:
 * by the time they arrive, another conversation may be open.
 */
export function cancelListening(): void {
  eraseReplay();
  if (unwritten) {
    unwritten.isOver = true;
    unwritten = null;
    enter("idle");
    notify("已取消聽寫");
  }
  if (!session) return;
  const dropped = session;
  session = null;
  dropped.isOver = true;
  if (dropped.recorder?.state === "recording") dropped.recorder.stop();
  else release(dropped);
  enter("idle");
}
