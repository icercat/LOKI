import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { openQuick } from "../lib/platform";
import { encodeWav, SAMPLE_RATE, toBase64 } from "../lib/wav";
import { useAudio, audioOptions } from "./audioOptions";
import { useHearing } from "./hearing";
import { useSpeech } from "./speech";

export const useWake = create<{ status: string; active: boolean }>(() => ({ status: "", active: false }));

export function isWake(text: string) {
  return /^(?:hey|hi|喂|嘿|嗨|餵|哈囉)(?:loki|洛基|洛奇|洛琪|洛吉|洛姬|洛克)$/iu.test(
    text.normalize("NFKC").trim().replace(/[\s，,。.！!？?、~～]+/gu, ""),
  );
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

let close = () => {};
async function begin() {
  close();
  const { input } = useAudio.getState();
  let done = false;
  let context: AudioContext | undefined;
  let stream: MediaStream | undefined;
  let timer = 0;
  const gate = new VoiceGate();
  close = () => {
    done = true;
    gate.reset();
    window.clearInterval(timer);
    stream?.getTracks().forEach((track) => track.stop());
    void context?.close().catch(console.error);
    useWake.setState({ active: false, status: "" });
    void invoke("release_local_ear").catch(console.error);
  };
  const fail = (error: unknown) => {
    if (done) return;
    audioOptions({ wake: false });
    useWake.setState({ status: "語音喚醒暫停：" + String(error), active: false });
  };
  try {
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
    useWake.setState({ active: true, status: "正在本機聆聽「喂 Loki」" });
    audio.getAudioTracks()[0]?.addEventListener("ended", () => fail("麥克風已離線"));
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
          if (!done && !suppressed() && isWake(text)) {
            pauseUntil = performance.now() + 3000;
            await openQuick();
          }
        })
        .catch(fail)
        .finally(() => { busy = false; });
    }, 100);
  } catch (error) {
    fail(error);
  }
}

export function followWake() {
  if (useAudio.getState().wake) void begin();
  useAudio.subscribe((next, before) => {
    if (before.wake === next.wake && before.input === next.input) return;
    if (next.wake) void begin();
    else close();
  });
  window.addEventListener("pagehide", () => close());
}
