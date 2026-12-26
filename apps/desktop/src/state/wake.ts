import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { openQuick } from "../lib/platform";
import { encodeWav, SAMPLE_RATE, toBase64 } from "../lib/wav";
import { useAudio } from "./audioOptions";
import { useHearing } from "./hearing";
import { lookAtHelper } from "./helpers";
import { useSpeech } from "./speech";

export const useWake = create<{ status: string; active: boolean; paused: boolean }>(() => ({ status: "", active: false, paused: false }));

export function isWake(text: string) {
  const phrase = text.normalize("NFKC").trim().replace(/[\s，,。.！!？?、~～]+/gu, "");
  // Accept common homophones only as a complete short utterance.
  if (/^(?:黑|魏)(?:洛基|落基|loki)$/iu.test(phrase)) return true;
  return /^(?:hey|hi|喂|嘿|嗨|餵|哈囉)(?:loki|洛基|落基|洛奇|洛琪|洛吉|洛姬|洛克)$/iu.test(phrase);
}

export class VoiceGate {
  private prelude: Float32Array[] = [];
  private speech: Float32Array[] = [];
  private quiet = 0;
  private voiced = 0;
  reset() {
    this.prelude = [];
    this.speech = [];
    this.quiet = this.voiced = 0;
  }
  // Blocks are about 100ms each. Keep a brief pre-roll; discard long speech.
  take(samples: Float32Array, threshold: number) {
    let energy = 0;
    for (const sample of samples) energy += sample * sample;
    const loud = Math.sqrt(energy / samples.length) >= threshold;
    if (!this.speech.length && !loud) {
      this.prelude.push(samples);
      if (this.prelude.length > 3) this.prelude.shift();
      return;
    }
    if (!this.speech.length) this.speech = this.prelude.splice(0);
    this.speech.push(samples);
    if (loud) this.voiced++;
    this.quiet = loud ? 0 : this.quiet + 1;
    if (this.speech.length > 45) {
      this.reset();
      return;
    }
    if (this.quiet < 5) return;
    const clip = this.voiced >= 2 ? this.speech : undefined;
    this.reset();
    return clip;
  }
}

export const MISSING_EAR = "請先在「設定 → 語音」下載本機喚醒元件，再開啟「喂 Loki」。";
function wakeError(error: unknown) {
  if (String(error).includes("not downloaded yet")) return MISSING_EAR;
  if (error instanceof DOMException) {
    if (error.name === "NotAllowedError") return "請在系統隱私權設定允許 Loki 使用麥克風。";
    if (error.name === "NotFoundError" || error.name === "OverconstrainedError") return "請選擇可用的麥克風。";
  }
  return String(error);
}

const LISTENING = "正在本機聆聽「喂 Loki」";
let close = () => {};
export function retryWake() {
  if (useAudio.getState().wake && useWake.getState().paused) void begin();
}
async function begin() {
  close();
  const { input } = useAudio.getState();
  let done = false;
  let context: AudioContext | undefined;
  let stream: MediaStream | undefined;
  let timer = 0;
  const gate = new VoiceGate();
  close = () => {
    useWake.setState({ active: false, status: "", paused: false });
    if (done) return;
    done = true;
    gate.reset();
    window.clearInterval(timer);
    stream?.getTracks().forEach((track) => track.stop());
    void context?.close().catch(console.error);
    void invoke("release_local_ear").catch(console.error);
  };
  // A stopped device is a runtime condition. Only the user changes the saved preference.
  const pause = (error: unknown) => {
    if (done) return;
    close();
    const reason = wakeError(error);
    if (reason === MISSING_EAR && error !== MISSING_EAR) void lookAtHelper("hearing").catch(() => {});
    useWake.setState({ status: "語音喚醒暫停：" + reason, active: false, paused: true });
  };
  try {
    useWake.setState({ status: "正在檢查本機喚醒元件…" });
    const ear = await lookAtHelper("hearing");
    if (done) return;
    if (!ear.offered) return pause("這台電腦不支援本機語音辨識。");
    if (!ear.installed) return pause(MISSING_EAR);
    useWake.setState({ status: "準備麥克風…" });
    const audio = await navigator.mediaDevices.getUserMedia({
      audio: { ...(input ? { deviceId: { exact: input } } : {}), echoCancellation: true, noiseSuppression: true, channelCount: 1 },
    });
    if (done) {
      audio.getTracks().forEach((track) => track.stop());
      return;
    }
    stream = audio;
    const mic = new AudioContext({ sampleRate: SAMPLE_RATE });
    context = mic;
    await mic.resume();
    if (done) return;
    if (mic.sampleRate !== SAMPLE_RATE || mic.state !== "running") throw new Error("麥克風無法使用 16 kHz");
    const analyser = mic.createAnalyser();
    analyser.fftSize = 2048;
    mic.createMediaStreamSource(audio).connect(analyser);
    let busy = false;
    let pauseUntil = 0;
    let previous = performance.now();
    const suppressed = () => window.speechSynthesis?.speaking || useSpeech.getState().turnId !== null || useHearing.getState().phase !== "idle";
    useWake.setState({ active: true, status: LISTENING });
    audio.getAudioTracks()[0]?.addEventListener("ended", () => pause("麥克風已離線"));
    timer = window.setInterval(() => {
      const now = performance.now();
      const elapsed = Math.min(2048, Math.round((now - previous) * SAMPLE_RATE / 1000));
      previous = now;
      if (suppressed()) pauseUntil = now + 800;
      if (busy || now < pauseUntil || elapsed < 1 || mic.state !== "running") {
        gate.reset();
        return;
      }
      const block = new Float32Array(analyser.fftSize);
      analyser.getFloatTimeDomainData(block);
      const clip = gate.take(block.slice(-elapsed), useAudio.getState().threshold);
      if (!clip) return;
      busy = true;
      const samples = new Float32Array(clip.reduce((sum, part) => sum + part.length, 0));
      let at = 0;
      for (const part of clip) {
        samples.set(part, at);
        at += part.length;
      }
      const audio = toBase64(encodeWav(samples));
      void invoke<string>("local_transcript", { audio })
        .then(async (text) => {
          if (done) return;
          useWake.setState({ status: LISTENING });
          if (suppressed() || !isWake(text)) return;
          pauseUntil = performance.now() + 3000;
          try {
            await openQuick();
          } catch {
            if (!done) useWake.setState({ status: "聽到了，但快速對話開啟失敗。請稍等 3 秒再說一次。" });
          }
        })
        .catch((error: unknown) => {
          if (done) return;
          if (wakeError(error) === MISSING_EAR) return pause(error);
          // Discard this clip. Do not replay it or change the manual dictation service.
          pauseUntil = performance.now() + 1000;
          useWake.setState({ status: "這次本機辨識失敗，請稍等 1 秒再說一次。" });
        })
        .finally(() => { busy = false; });
    }, 100);
  } catch (error) {
    pause(error);
  }
}

export function followWake() {
  if (useAudio.getState().wake) void begin();
  const unsubscribe = useAudio.subscribe((next, before) => {
    if (before.wake === next.wake && before.input === next.input) return;
    if (next.wake) void begin();
    else close();
  });
  const stop = () => {
    unsubscribe();
    close();
    close = () => {};
    window.removeEventListener("pagehide", stop);
  };
  window.addEventListener("pagehide", stop);
  return stop;
}
