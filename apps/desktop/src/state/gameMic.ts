import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";
import { useAudio } from "./audioOptions";
import { useSpeech } from "./speech";
import { useHearing } from "./hearing";
import worklet from "./gameMicProcessor?worker&url";

export const useGameMic = create(() => ({ status: "" }));
const status = (message: string) => useGameMic.setState({ status: message });

export function followGameMic() {
  let stop = () => {};
  let quietUntil = 0;
  let active = false;
  const suppress = () => !!window.speechSynthesis?.speaking || useSpeech.getState().turnId !== null ||
    useHearing.getState().phase !== "idle";
  useSpeech.subscribe(() => { quietUntil = performance.now() + 1000; });
  const start = async () => {
    stop();
    let cancelled = false;
    let stream: MediaStream | undefined;
    let ctx: AudioContext | undefined;
    stop = () => {
      cancelled = true;
      stream?.getTracks().forEach((track) => track.stop());
      void ctx?.close().catch(console.error);
      status("");
    };
    try {
      const { input } = useAudio.getState();
      stream = await navigator.mediaDevices.getUserMedia({ audio: {
        ...(input ? { deviceId: { exact: input } } : {}),
        echoCancellation: true, noiseSuppression: true, autoGainControl: false, channelCount: 1,
      } });
      if (cancelled) { stream.getTracks().forEach((track) => track.stop()); return; }
      ctx = new AudioContext({ sampleRate: 16000 });
      await ctx.audioWorklet.addModule(worklet);
      if (cancelled) return;
      await ctx.resume();
      if (cancelled) return;
      if (ctx.sampleRate !== 16000 || ctx.state !== "running") throw new Error("麥克風無法使用 16 kHz");
      const detector = new AudioWorkletNode(ctx, "loki-reaction");
      detector.port.onmessage = ({ data }) => {
        if (cancelled || !ctx || ctx.currentTime - Number(data) > .6) return;
        if (suppress() || performance.now() < quietUntil) return;
        void invoke("game_cue").catch(console.error);
      };
      ctx.createMediaStreamSource(stream).connect(detector);
      detector.connect(ctx.destination); // Worklet outputs silence, never the microphone.
      status("本機正在偵測驚呼。");
      stream.getAudioTracks()[0]?.addEventListener("ended", () => {
        if (cancelled) return;
        stop();
        status("麥克風已離線。");
      });
    } catch (error) {
      if (cancelled) return;
      stop();
      status("驚呼偵測暫停，請檢查麥克風權限。" + String(error));
    }
  };
  void listen<boolean>("game-listening", ({ payload }) => {
    active = payload;
    if (active) void start();
    else stop();
  }).catch(console.error);
  useAudio.subscribe((next, before) => { if (active && next.input !== before.input) void start(); });
  window.addEventListener("pagehide", () => stop());
}
