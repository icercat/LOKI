import { create } from "zustand";

export type SpeechLanguage = "zh" | "ja";
export const OMNI_MODEL = "Qwen/Qwen2.5-Omni-3B";

export interface AudioOptions {
  omniDirect: boolean;
  input: string;
  output: string;
  system: boolean;
  voice: string;
  language: SpeechLanguage;
  japaneseVoice: string;
  rate: number;
  volume: number;
  pitch: number;
  mood: "normal" | "bright" | "calm" | "emphatic";
  replay: boolean;
  local: boolean;
  wake: boolean;
  wakeAliases: string[];
  wakeReply: number;
  wakeFeedback: "voice" | "character" | "tone" | "silent";
  threshold: number;
  source: "麥克風" | "Discord" | "媒體" | "系統音訊";
}
const defaults: AudioOptions = {
  omniDirect: true,
  replay: false, input: "", output: "", system: false, voice: "", language: "zh", japaneseVoice: "", rate: 1, volume: 1,
  pitch: 1, mood: "normal", local: false, wake: false, wakeAliases: [], wakeFeedback: "voice", wakeReply: -1,
  threshold: 0.025, source: "麥克風",
};
const KEY = "loki.device-audio";
function saved(): AudioOptions {
  try {
    const value = { ...defaults, ...JSON.parse(localStorage.getItem(KEY) ?? "{}") };
    value.omniDirect = value.omniDirect !== false;
    if (value.language !== "ja") value.language = "zh";
    if (typeof value.japaneseVoice !== "string") value.japaneseVoice = "";
    if (!Array.isArray(value.wakeAliases) || !value.wakeAliases.every((s: unknown) => typeof s === "string")) value.wakeAliases = [];
    if (!["voice", "character", "tone", "silent"].includes(value.wakeFeedback)) value.wakeFeedback = "voice";
    return value;
  } catch {
    return defaults;
  }
}
export const useAudio = create<AudioOptions>(() => saved());

// The sender needs the reading preference before submitting a turn. Playback
// subscribes separately so the store never has to import the player.
export const READ_ALOUD = "loki.read-aloud";
export const useSpeech = create<{
  automatic: boolean;
  turnId: string | null;
  canSpeak: boolean;
}>(() => ({
  automatic: localStorage.getItem(READ_ALOUD) === "yes",
  turnId: null,
  canSpeak: false,
}));
export function audioOptions(change: Partial<AudioOptions>) {
  useAudio.setState(change);
  localStorage.setItem(KEY, JSON.stringify(useAudio.getState()));
}
window.addEventListener("storage", (event) => {
  if (event.key === KEY) useAudio.setState(saved());
});

export function matchesLanguage(voice: SpeechSynthesisVoice, language: SpeechLanguage) {
  return (language === "ja" ? /^ja([-_]|$)/i : /^(zh|cmn)([-_]|$)/i).test(voice.lang);
}

export function deviceVoiceList(language?: SpeechLanguage) {
  return window.speechSynthesis?.getVoices().filter((voice) =>
    voice.localService && (!language || matchesLanguage(voice, language))) ?? [];
}

export function chooseDeviceVoice(voice: string) {
  const field = useAudio.getState().language === "ja" ? "japaneseVoice" : "voice";
  audioOptions({ system: true, [field]: voice });
}

export async function audioOutput(audio: HTMLAudioElement) {
  const { output, rate, volume, mood, pitch } = useAudio.getState();
  audio.volume = volume;
  audio.playbackRate = rate * (mood === "bright" ? 1.1 : mood === "calm" ? 0.9 : 1);
  if (output && "setSinkId" in audio) await audio.setSinkId(output);
  if (pitch === 1) return;
  audio.preservesPitch = false;
  audio.playbackRate *= pitch;
}

export function audioCommand(text: string): string | null {
  const match = /^\/(voices|voice|rate|volume|stop|speed|mute|unmute)(?:\s+(.*))?$/i.exec(text.trim());
  if (!match) return null;
  const name = match[1]?.toLowerCase();
  const arg = match[2]?.trim() ?? "";
  if (name === "mute" || name === "unmute") {
    audioOptions({ volume: name === "mute" ? 0 : 1 });
    return name === "mute" ? "已靜音" : "已恢復音量";
  }
  if (name === "stop") return "停止朗讀";
  if (name === "voices") {
    return deviceVoiceList(useAudio.getState().language).map((v, i) => (i + 1) + ". " + v.name).join("、") || "尚未偵測到這個語言的本機語音";
  }
  if (name === "voice") {
    const voices = deviceVoiceList(useAudio.getState().language);
    const chosen = voices.find((v, i) => v.name === arg || String(i + 1) === arg);
    if (!chosen) return "請先用 /voices 列出語音";
    chooseDeviceVoice(chosen.voiceURI);
    return "已選擇 " + chosen.name;
  }
  const n = Number(arg);
  if (name === "rate" || name === "speed") {
    if (!arg || !(n >= 0.5 && n <= 2)) return "請輸入 /rate 0.5 到 2";
    audioOptions({ rate: n });
    return "語速 " + n + " 倍";
  }
  if (!arg || !(n >= 0 && n <= 100)) return "請輸入 /volume 0 到 100";
  audioOptions({ volume: n / 100 });
  return "音量 " + n + "%";
}
