import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { finishQuickWake, openQuick } from "../lib/platform";
import { nextWakeReply, wakeReplies } from "../lib/wakeReplies";
import { encodeWav, SAMPLE_RATE, toBase64 } from "../lib/wav";
import { useAudio } from "./audioOptions";
import { useHearing } from "./hearing";
import { lookAtHelper } from "./helpers";
import { usePrivacy } from "./privacy";
import { acknowledgeWake, useSpeech } from "./speech";
import { wakeMatch } from "./wakePhrases";
import { cancelTraining, matchesTraining, trainClip, useWakeTraining } from "./wakeTraining";
export { isWake } from "./wakePhrases";

export const useWake = create<{ status: string; active: boolean; paused: boolean }>(() => ({ status: "", active: false, paused: false }));

// A single short confirmation sound, independent of dictation, TTS and the host.
function ping(mic?: AudioContext) {
  const { volume } = useAudio.getState();
  if (!volume || typeof AudioContext === "undefined") return;
  let output: AudioContext | undefined;
  try {
    output = mic ?? new AudioContext();
    const source = output.createOscillator();
    const gain = output.createGain();
    const at = output.currentTime;
    source.frequency.value = 740;
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(0.09 * volume, at + 0.012);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + 0.18);
    source.connect(gain).connect(output.destination);
    source.onended = () => {
      source.disconnect();
      gain.disconnect();
      if (!mic) void output?.close().catch(() => {});
    };
    source.start(at);
    source.stop(at + 0.19);
  } catch {
    if (!mic) void output?.close().catch(() => {});
  }
}

let previousReply = -1;
function chooseReply(): number {
  const { wakeReply } = useAudio.getState();
  return Number.isInteger(wakeReply) && wakeReply >= 0 && wakeReply < wakeReplies.length
    ? wakeReply : nextWakeReply(previousReply);
}

export function previewWake() {
  if (usePrivacy.getState().paused || useHearing.getState().phase !== "idle" || useSpeech.getState().turnId) return;
  previousReply = chooseReply();
  void acknowledgeWake(previousReply, () => ping());
}

export class VoiceGate {
  private prelude: Float32Array[] = [];
  private speech: Float32Array[] = [];
  private quiet = 0;
  private voiced = 0;
  private discarding = false;
  get needsRepeat() { return this.discarding; }
  reset() {
    this.prelude = [];
    this.speech = [];
    this.quiet = this.voiced = 0;
    this.discarding = false;
  }
  // Blocks are about 100ms each. A continuous utterance gets a single
  // bounded check for repeated calls. Never interpret a trailing fragment.
  take(samples: Float32Array, threshold: number) {
    let energy = 0;
    for (const sample of samples) energy += sample * sample;
    const loud = Math.sqrt(energy / samples.length) >= threshold;
    if (this.discarding) {
      this.quiet = loud ? 0 : this.quiet + 1;
      if (this.quiet >= 5) this.reset();
      return;
    }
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
      const repeated = this.speech;
      this.reset();
      this.discarding = true;
      return repeated;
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
const SECOND_CHANCE = "聽起來像在叫我，請在 4 秒內再喊一次 Hey Loki。";
let close = () => {};
export function retryWake() {
  if (!usePrivacy.getState().paused && useAudio.getState().wake && useWake.getState().paused) void begin();
}
async function begin() {
  close();
  const { input } = useAudio.getState();
  let done = false;
  let context: AudioContext | undefined;
  let stream: MediaStream | undefined;
  let timer = 0;
  const gate = new VoiceGate();
  let generation = 0;
  let retryUntil = 0;
  let quickBusyUntil = 0;
  const quickMic = typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel("loki-quick-mic");
  if (quickMic) quickMic.onmessage = ({ data }) => {
    // Only a short-lived busy signal crosses windows, never the recording.
    quickBusyUntil = performance.now() + (data === true ? 3_000 : 800);
    if (data === true) generation++;
    gate.reset();
    retryUntil = 0;
  };
  const unsubscribeTraining = useWakeTraining.subscribe((next, before) => {
    if (next.training === before.training && next.enrolled === before.enrolled) return;
    // A clip begun before enrollment cannot become a sample or open Quick.
    generation++;
    gate.reset();
    retryUntil = 0;
    useWake.setState({ status: LISTENING });
  });
  close = () => {
    if (!done) {
      done = true;
      quickMic?.close();
      unsubscribeTraining();
      cancelTraining();
      gate.reset();
      window.clearInterval(timer);
      stream?.getTracks().forEach((track) => track.stop());
      void context?.close().catch(console.error);
      void invoke("release_local_ear").catch(console.error);
    }
    useWake.setState({ active: false, status: "", paused: false });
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
    const suppressed = () => performance.now() < quickBusyUntil || window.speechSynthesis?.speaking ||
      useSpeech.getState().turnId !== null || useHearing.getState().phase !== "idle";
    useWake.setState({ active: true, status: LISTENING });
    audio.getAudioTracks()[0]?.addEventListener("ended", () => pause("麥克風已離線"));
    timer = window.setInterval(() => {
      if (done || usePrivacy.getState().paused) return;
      const now = performance.now();
      const elapsed = Math.min(2048, Math.round((now - previous) * SAMPLE_RATE / 1000));
      previous = now;
      if (suppressed()) {
        pauseUntil = Math.max(pauseUntil, now + 800);
        retryUntil = 0;
      }
      const status = useWake.getState().status;
      if (now >= pauseUntil && !busy && (status.startsWith("聽到了") ||
          (status === SECOND_CHANCE && now >= retryUntil))) {
        useWake.setState({ status: LISTENING });
      }
      if (busy || now < pauseUntil || elapsed < 1 || mic.state !== "running") {
        if (!gate.needsRepeat) gate.reset();
        return;
      }
      const block = new Float32Array(analyser.fftSize);
      analyser.getFloatTimeDomainData(block);
      const clip = gate.take(block.slice(-elapsed), useAudio.getState().threshold);
      if (!clip) return;
      const samples = new Float32Array(clip.reduce((sum, part) => sum + part.length, 0));
      let at = 0;
      for (const part of clip) {
        samples.set(part, at);
        at += part.length;
      }
      if (useWakeTraining.getState().training) {
        trainClip(samples);
        return;
      }
      busy = true;
      const current = generation;
      const requireRepeat = gate.needsRepeat;
      const match = !requireRepeat && matchesTraining(samples)
        ? Promise.resolve("sure" as const)
        : invoke<string>("local_transcript", { audio: toBase64(encodeWav(samples)) })
          .then(text => wakeMatch(text, useAudio.getState().wakeAliases, requireRepeat));
      void match
        .then(async (result) => {
          if (done || current !== generation) return;
          useWake.setState({ status: LISTENING });
          if (suppressed() || result === "none") {
            retryUntil = 0;
            return;
          }
          if (result === "maybe" && now >= retryUntil) {
            retryUntil = performance.now() + 4000;
            useWake.setState({ status: SECOND_CHANCE });
            return;
          }
          retryUntil = 0;
          pauseUntil = performance.now() + 3000;
          const reply = chooseReply();
          let opening: string | null;
          try {
            opening = await openQuick(reply);
          } catch {
            if (!done && current === generation) useWake.setState({ status: "聽到了，但快速對話開啟失敗。請稍等 3 秒再說一次。" });
            return;
          }
          if (done || current !== generation) return;
          previousReply = reply;
          useWake.setState({ status: `聽到了 · ${wakeReplies[reply]} 已開啟快速對話。` });
          if (suppressed()) return;
          const finished = await acknowledgeWake(reply, () => {
            if (!done && current === generation) ping(mic);
          });
          if (!finished || !opening || done || current !== generation) return;
          // Let the last speaker samples (including a 190 ms tone) drain.
          await new Promise(resolve => window.setTimeout(resolve, 260));
          if (done || current !== generation || suppressed()) return;
          await finishQuickWake(opening).catch(() => {
            if (!done) useWake.setState({ status: "聽到了，請按快速對話的麥克風說話。" });
          });
        })
        .catch((error: unknown) => {
          if (done || current !== generation) return;
          retryUntil = 0;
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
  // Discard the entire listener (including pre-roll and pending matches).
  // Resuming starts a fresh gate using the current device preference.
  const sync = () => {
    if (useAudio.getState().wake && !usePrivacy.getState().paused) void begin();
    else close();
  };
  const unsubscribe = useAudio.subscribe((next, before) => {
    if (before.wake === next.wake && before.input === next.input) return;
    sync();
  });
  const offPrivacy = usePrivacy.subscribe((next, before) => {
    if (next.paused !== before.paused || next.epoch !== before.epoch) sync();
  });
  sync();
  const stop = () => {
    unsubscribe();
    offPrivacy();
    close();
    close = () => {};
    window.removeEventListener("pagehide", stop);
  };
  window.addEventListener("pagehide", stop);
  return stop;
}
