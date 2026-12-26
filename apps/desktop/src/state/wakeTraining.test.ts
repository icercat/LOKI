import { afterEach, expect, it, vi } from "vitest";
import { validPrint, voicePrint } from "./wakeAcoustics";
import { beginTraining, cancelTraining, eraseTraining, matchesTraining, trainClip, useWakeTraining } from "./wakeTraining";

// Synthetic changing spectrum, not a recording. Exercise the real front end
// without permissions, playback, stored audio files or a model download.
function sample(reverse = false, scale = 1) {
  const pcm = new Float32Array(16_000);
  for (let i = 2400; i < 13700; i++) {
    const at = reverse ? pcm.length - i : i;
    pcm[at] = scale * 0.1 * Math.sin(i * (0.07 + i * 0.00002));
  }
  return pcm;
}
afterEach(() => { eraseTraining(); vi.useRealTimers(); });

it("ignores silence, stationary sounds, inconsistent examples and malformed storage", () => {
  expect(validPrint([[1]])).toBe(false);
  expect(voicePrint(new Float32Array(16000))).toBeNull();
  expect(voicePrint(new Float32Array(16000).fill(0.4))).toBeNull();
  expect(voicePrint(new Float32Array(16000).fill(NaN))).toBeNull();
  beginTraining();
  trainClip(sample());
  trainClip(sample(true));
  expect(useWakeTraining.getState().count).toBe(1);
  cancelTraining();
  expect(matchesTraining(sample())).toBe(false);
});

it("compares whole clips, keeps only three sets of features, expires unfinished replacements and supports erase", () => {
  vi.useFakeTimers();
  beginTraining();
  for (const gain of [0.75, 1, 0.5]) trainClip(sample(false, gain));
  expect(useWakeTraining.getState()).toMatchObject({ training: false, enrolled: true });
  const data = JSON.parse(localStorage.getItem("loki.wake-template.v1")!);
  expect(data).toHaveLength(3);
  expect(data.every(validPrint)).toBe(true);
  expect(matchesTraining(sample(false, 0.35))).toBe(true);
  expect(matchesTraining(sample(true))).toBe(false);
  beginTraining();
  trainClip(sample(true));
  vi.advanceTimersByTime(46_000);
  expect(useWakeTraining.getState()).toMatchObject({ training: false, enrolled: true });
  expect(matchesTraining(sample())).toBe(true);
  eraseTraining();
  expect(localStorage.getItem("loki.wake-template.v1")).toBeNull();
  expect(matchesTraining(sample())).toBe(false);
});
