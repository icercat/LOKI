import { create } from "zustand";
import { phraseDistance, validPrint, voicePrint, type VoicePrint } from "./wakeAcoustics";

const KEY = "loki.wake-template.v1";
function load(): VoicePrint[] {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw || raw.length > 40_000) return [];
    const data: unknown = JSON.parse(raw);
    return Array.isArray(data) && data.length === 3 && data.every(validPrint) ? data : [];
  } catch { return []; }
}

let saved = load();
let examples: VoicePrint[] = [];
let timer = 0;
export const useWakeTraining = create(() => ({
  enrolled: saved.length === 3, training: false, count: 0, notice: "",
}));

function finish(notice: string) {
  window.clearTimeout(timer);
  examples = [];
  useWakeTraining.setState({ enrolled: saved.length === 3, training: false, count: 0, notice });
}

export function beginTraining() {
  finish("");
  useWakeTraining.setState({ training: true, notice: "請說第一聲「Hey Loki」或「喂，洛奇」。" });
  timer = window.setTimeout(() => finish("已逾時，沒有儲存這次的樣本。"), 45_000);
}

export function cancelTraining() {
  if (useWakeTraining.getState().training) finish("");
}

export function eraseTraining() {
  try {
    localStorage.removeItem(KEY);
    saved = [];
    finish("已刪除這台電腦上的喚醒語音範本。");
  } catch { finish("無法刪除範本，請檢查本機儲存空間。"); }
}

// Always consume enrollment clips locally. An incomplete enrollment never
// overwrites an existing one. The normal recognizer is suspended throughout.
export function trainClip(samples: Float32Array) {
  if (!useWakeTraining.getState().training) return;
  const print = voicePrint(samples);
  if (!print || examples.some(sample => phraseDistance(sample, print) > 3.3)) {
    useWakeTraining.setState({ notice: "這次不夠清楚或發音不一致。請用相同的方式再喊一次。" });
    return;
  }
  examples.push(print);
  if (examples.length < 3) {
    useWakeTraining.setState({ count: examples.length, notice: "收到，請再喊一次。" });
    return;
  }
  try {
    localStorage.setItem(KEY, JSON.stringify(examples));
    saved = examples;
    finish("訓練完成，下次會先比對你的發音。");
  } catch { finish("無法儲存範本，請檢查本機儲存空間。"); }
}

export function matchesTraining(samples: Float32Array) {
  if (saved.length !== 3) return false;
  const print = voicePrint(samples);
  if (!print) return false;
  // Require one close match and agreement from another sample. A miss just
  // falls through to the device ASR, including other supported languages.
  const distances = saved.map(example => phraseDistance(example, print)).sort((a, b) => a - b);
  return distances[0]! <= 1.85 && distances[1]! <= 2.35;
}
