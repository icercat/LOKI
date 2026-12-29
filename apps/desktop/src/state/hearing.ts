import { announceCharacter } from "../lib/companion";
// Hold to talk. The choice of local or host dictation belongs to the recording.
import { invoke } from "@tauri-apps/api/core";
import { useAudio } from "./audioOptions";
import { create } from "zustand";
import { helperStatus } from "../lib/platform";
import { RequestError } from "../lib/socket";
import { encodeWav, SAMPLE_RATE, samplesOf, toBase64 } from "../lib/wav";
import { usePrivacy } from "./privacy";
import { stopReading } from "./speech";
import { notify, request } from "./store";

/** What one message to the host has room for. */
export const LONGEST_MS = 60_000;
/** Shorter than this is a slip of the finger. */
const SHORTEST_S = 0.3;
const TRANSCRIPT_TIMEOUT_MS = 70_000;
const MISSING_LOCAL = "請先下載本機語音辨識元件";
const LOCAL_TIMEOUT = "本機聽寫逾時，請稍後再試";
const RECORDING_FAILED = "錄音失敗，請檢查麥克風後再試";
const NO_SPEECH = "沒有聽到說話的聲音";

type Phase = "idle" | "opening" | "listening" | "writing";

export const useHearing = create<{ phase: Phase; automatic: boolean }>(() => ({ phase: "idle", automatic: false }));
const enter = (phase: Phase, automatic = useHearing.getState().automatic) => {
  useHearing.setState({ phase, automatic: phase !== "idle" && automatic });
  announceCharacter({ type: "agent.state", state: phase === "listening" ? "listening" : phase === "writing" ? "thinking" : "idle" });
};

interface Session {
  local: boolean;
  /** Present only for the single utterance after an acknowledged wake. */
  threshold?: number;
  silenceTimer?: number;
  isOver: boolean;
  stream: MediaStream | null;
  recorder: MediaRecorder | null;
  meter: { context: AudioContext; analyser: AnalyserNode } | null;
  limit: ReturnType<typeof setTimeout> | undefined;
}

let session: Session | null = null;
/** Let go, but its words have not arrived yet. */
let unwritten: Session | null = null;

function microphoneProblem(error: unknown): string {
  const name = error instanceof DOMException || error instanceof Error ? error.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") return "請在系統隱私權設定允許 Loki 使用麥克風";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "找不到指定的麥克風，請重新選擇錄音裝置";
  if (name === "NotReadableError") return "無法開啟麥克風，請檢查裝置是否被占用";
  return "無法開啟麥克風，請檢查錄音裝置";
}

function transcriptProblem(error: unknown, local: boolean): string {
  if (local) {
    // The command can also reject with private provider diagnostics.
    const detail = error instanceof Error ? error.message : typeof error === "string" ? error : "";
    if (detail === "這個視窗無法使用本機聽寫" || detail === "錄音過長，請分段聽寫") return detail;
    if (detail.includes("not downloaded yet") || detail === "請先安裝內建聽寫") return MISSING_LOCAL;
    if (/timed? out|timeout|took too long|逾時/i.test(detail)) return LOCAL_TIMEOUT;
    return "本機聽寫失敗，請稍後再試";
  }
  if (error instanceof RequestError) {
    if (error.code === "hearing_failed") return "聽寫服務沒有回應，確認它正在執行";
    if (error.code === "no_hearing") return "先在設定開啟聽寫";
    if (error.code === "busy") return "上一段還在聽寫，稍候再試";
    if (error.code === "offline") return "目前沒有連線，稍候再試";
    if (error.code === "timeout") return "聽寫服務回應逾時，請稍後再試";
  }
  return "聽寫服務發生錯誤，請稍後再試";
}

function reportFailure(message: string) {
  notify(message);
}

function release(done: Session): void {
  clearTimeout(done.limit);
  window.clearInterval(done.silenceTimer);
  if (done.recorder) {
    // A recorder error may still be followed by data and a stop event.
    done.recorder.ondataavailable = null;
    done.recorder.onstop = null;
    done.recorder.onerror = null;
  }
  for (const track of done.stream?.getTracks() ?? []) track.stop();
  void done.meter?.context.close().catch(() => undefined);
}

function failInput(current: Session, message: string) {
  release(current);
  if (session !== current) return;
  current.isOver = true;
  session = null;
  enter("idle");
  reportFailure(message);
}

/** How loud it is right now, from 0 to 1. */
export function loudness(): number {
  return Math.min(1, level() * 6);
}

function level(): number {
  const analyser = session?.meter?.analyser;
  if (!analyser) return 0;
  const samples = new Float32Array(analyser.fftSize);
  analyser.getFloatTimeDomainData(samples);
  const power = samples.reduce((sum, sample) => sum + sample * sample, 0) / samples.length;
  return Math.sqrt(power);
}

function measure(stream: MediaStream): Session["meter"] {
  try {
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    analyser.fftSize = 2048;
    context.createMediaStreamSource(stream).connect(analyser);
    return { context, analyser };
  } catch {
    return null; // Only the level display is lost.
  }
}

// Detect a short run of speech, not a single click. The meter only decides
// when to stop. The decoded clip is independently checked before any upload.
function followUtterance(current: Session, threshold: number) {
  const started = performance.now();
  let recent = 0;
  let lastSpeech = 0;
  current.silenceTimer = window.setInterval(() => {
    if (session !== current || current.recorder?.state !== "recording") return;
    const now = performance.now();
    const loud = level() >= threshold;
    recent = Math.min(4, Math.max(0, recent + (loud ? 1 : -1)));
    if (loud && (recent >= 3 || lastSpeech)) lastSpeech = now;
    if (lastSpeech && now - lastSpeech >= 1_200) stopListening();
    else if (!lastSpeech && now - started >= 6_000) {
      cancelListening();
      notify("沒有聽到說話，已關閉麥克風");
    }
  }, 50);
}

function spokenPart(samples: Float32Array, threshold: number): Float32Array {
  const frame = SAMPLE_RATE / 50;
  let first = -1, last = 0, count = 0;
  for (let i = 0; i + frame <= samples.length; i += frame) {
    let energy = 0;
    for (let j = i; j < i + frame; j++) energy += samples[j]! ** 2;
    if (energy < frame * threshold ** 2) continue;
    if (first < 0) first = i;
    last = i + frame;
    count++;
  }
  if (count < 6) return new Float32Array();
  const padding = SAMPLE_RATE / 4;
  return samples.subarray(Math.max(0, first - padding), last + padding);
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
  if (usePrivacy.getState().paused) return;
  const tail = samples.slice(-20 * SAMPLE_RATE);
  const clip = new Blob([encodeWav(tail).slice().buffer], { type: "audio/wav" });
  useReplay.setState({ clip, text: "", source: useAudio.getState().source });
  expires = window.setTimeout(eraseReplay, 30_000);
}

async function transcribe(audio: string, owner: Session): Promise<string> {
  if (owner.local) {
    // Unlike request(), Tauri IPC has no deadline. A late result must not be delivered.
    const timeout = new Promise<never>((_, reject) => {
      owner.limit = setTimeout(() => reject(LOCAL_TIMEOUT), TRANSCRIPT_TIMEOUT_MS);
    });
    return (await Promise.race([invoke<string>("local_transcript", { audio }), timeout])).trim();
  }
  const answer = await request(
    { type: "transcript.get", data: { audio, media_type: "audio/wav" } },
    TRANSCRIPT_TIMEOUT_MS,
  );
  return answer.type === "transcript" ? answer.data.text.trim() : "";
}

async function write(recorded: Blob, owner: Session, deliver: (text: string) => unknown) {
  let decoding = true;
  try {
    if (owner.isOver) return;
    if (!recorded.size) return notify(NO_SPEECH);
    const decoded = await samplesOf(recorded);
    if (owner.isOver) return;
    const samples = owner.threshold === undefined ? decoded : spokenPart(decoded, owner.threshold);
    if (samples.length < SHORTEST_S * SAMPLE_RATE) return notify(NO_SPEECH);
    if (owner.threshold === undefined && useAudio.getState().replay) keepTail(samples);
    if (owner.isOver || usePrivacy.getState().paused) return;
    const audio = toBase64(encodeWav(samples.subarray(0, (LONGEST_MS / 1000) * SAMPLE_RATE)));
    decoding = false;
    const text = await transcribe(audio, owner);
    if (owner.isOver) return;
    if (useReplay.getState().clip) useReplay.setState({ text });
    if (owner.isOver || usePrivacy.getState().paused) return;
    if (text) deliver(text);
    else notify(NO_SPEECH);
  } catch (error) {
    if (!owner.isOver) reportFailure(decoding ? "無法解碼錄音，請重新錄音" : transcriptProblem(error, owner.local));
  } finally {
    clearTimeout(owner.limit);
    if (unwritten === owner) {
      unwritten = null;
      enter("idle");
    }
  }
}

/** Records until `stopListening`, then hands over the words, if there are any. */
export async function startListening(deliver: (text: string) => unknown, mode: "manual" | "wake" = "manual"): Promise<void> {
  if (usePrivacy.getState().paused || useHearing.getState().phase !== "idle") return;
  eraseReplay();
  stopReading();
  const automatic = mode === "wake";
  const current: Session = {
    local: useAudio.getState().local,
    threshold: automatic ? useAudio.getState().threshold : undefined,
    isOver: false,
    stream: null,
    recorder: null,
    meter: null,
    limit: undefined,
  };
  session = current;
  enter("opening", automatic);
  if (current.isOver) return;
  // A delayed device permission or helper lookup must not start a stale recording.
  if (automatic) current.limit = setTimeout(() => {
    if (session === current) cancelListening();
  }, 6_000);
  if (current.local) {
    const ear = await helperStatus("hearing").catch(() => null);
    if (current.isOver) return;
    if (!ear) return failInput(current, "無法確認本機語音辨識元件的狀態，請稍後再試");
    if (ear.offered === false) return failInput(current, "這台電腦不支援本機聽寫");
    if (!ear.installed) return failInput(current, MISSING_LOCAL);
  }
  try {
    if (!navigator.mediaDevices) throw new DOMException("", "NotFoundError");
    current.stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        ...(useAudio.getState().input ? { deviceId: { exact: useAudio.getState().input } } : {}),
        channelCount: 1, echoCancellation: true, noiseSuppression: true },
    });
  } catch (error) {
    return failInput(current, microphoneProblem(error));
  }
  if (current.isOver) return release(current);
  try {
    const pieces: Blob[] = [];
    const recorder = new MediaRecorder(current.stream);
    current.recorder = recorder;
    recorder.ondataavailable = ({ data }) => pieces.push(data);
    recorder.onerror = () => failInput(current, RECORDING_FAILED);
    recorder.onstop = () => {
      if (current.isOver || session !== current) return;
      release(current);
      session = null;
      unwritten = current;
      enter("writing");
      void write(new Blob(pieces, { type: recorder.mimeType }), current, deliver);
    };
    recorder.start();
    current.meter = measure(current.stream);
    clearTimeout(current.limit);
    current.limit = setTimeout(() => {
      if (session === current) stopListening();
    }, LONGEST_MS);
    if (current.threshold !== undefined) followUtterance(current, current.threshold);
    enter("listening");
  } catch {
    failInput(current, RECORDING_FAILED);
  }
}

function stopRecorder(current: Session) {
  try {
    current.recorder?.stop();
  } catch {
    failInput(current, RECORDING_FAILED);
  }
}

/** Let go: write down what was said. */
export function stopListening(): void {
  if (!session) return;
  if (session.recorder?.state === "recording") {
    stopRecorder(session);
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
    clearTimeout(unwritten.limit);
    unwritten.isOver = true;
    unwritten = null;
    enter("idle");
    notify("已取消聽寫");
  }
  if (!session) return;
  const dropped = session;
  session = null;
  dropped.isOver = true;
  // MediaRecorder.stop() queues its final events. Release the device now
  // and discard those events, even if a new recording starts in between.
  release(dropped);
  if (dropped.recorder?.state === "recording") {
    try { dropped.recorder.stop(); } catch { /* The tracks have already stopped. */ }
  }
  enter("idle");
}

// Each webview owns a recorder. Invalidate pending opens, decoding and
// transcripts synchronously, including a pause and resume in the same tick.
usePrivacy.subscribe((next, before) => {
  // A newer unpaused epoch may have overtaken the pause notification.
  if (!before.paused && (next.paused || next.epoch !== before.epoch)) cancelListening();
});
