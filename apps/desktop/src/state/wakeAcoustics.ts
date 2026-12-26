// Optional on-device whole-phrase template matching. No audio or transcript
// is stored. These coarse spectral features are private, not authentication.
export type VoicePrint = number[][];
const rate = 16_000;
const windowSize = 400; // 25 ms
const step = 240; // 15 ms
const bands = 20;
const hann = Float32Array.from({ length: windowSize }, (_, i) =>
  0.5 - 0.5 * Math.cos(2 * Math.PI * i / (windowSize - 1)));
// Pool three spectral samples per mel band. Goertzel avoids an FFT dependency.
const filters = Float32Array.from({ length: bands * 3 }, (_, i) => {
  const hz = 800 * Math.pow(8, i / (bands * 3 - 1)) - 700;
  return 2 * Math.cos(2 * Math.PI * hz / rate);
});

function spectrum(frame: Float32Array) {
  const powers = new Float64Array(bands);
  for (let bin = 0; bin < filters.length; bin++) {
    const coefficient = filters[bin]!;
    let a = 0, b = 0;
    for (let i = 0; i < frame.length; i++) {
      const current = frame[i]! + coefficient * a - b;
      b = a;
      a = current;
    }
    const band = Math.floor(bin / 3);
    powers[band] = powers[band]! + a * a + b * b - coefficient * a * b;
  }
  const peak = Math.max(...powers, 1e-9);
  return Array.from(powers, p => Math.round(4 * Math.log(1 + 1000 * p / peak)));
}

export function voicePrint(samples: Float32Array): VoicePrint | null {
  if (samples.length > rate * 4) return null;
  const energy: number[] = [];
  for (let at = 0; at + windowSize <= samples.length; at += step) {
    let sum = 0;
    for (let i = at; i < at + windowSize; i++) sum += samples[i]! ** 2;
    energy.push(sum / windowSize);
  }
  const peak = Math.max(...energy, 0);
  if (!Number.isFinite(peak) || peak < 0.005 ** 2) return null;
  const active = (power: number) => power >= peak * 0.006;
  const start = energy.findIndex(active);
  const end = energy.findLastIndex(active);
  if (end - start < 19 || end - start >= 140) return null;
  const frames: VoicePrint = [];
  const block = new Float32Array(windowSize);
  for (let row = start; row <= end; row++) {
    if (!active(energy[row]!)) {
      frames.push(Array(bands).fill(0));
      continue;
    }
    for (let i = 0; i < windowSize; i++) {
      const at = row * step + i;
      block[i] = (samples[at]! - 0.96 * (samples[at - 1] ?? 0)) * hann[i]!;
    }
    frames.push(spectrum(block));
  }
  // Reject clicks, sustained tones and nearly stationary background sounds.
  const voiced = frames.filter(row => row.some(Boolean));
  if (voiced.length < 16) return null;
  let change = 0;
  for (const row of voiced) change += distance(row, voiced[0]!);
  return change / voiced.length > 3 ? frames : null;
}

export function validPrint(data: unknown): data is VoicePrint {
  return Array.isArray(data) && data.length >= 20 && data.length <= 140 &&
    data.every(row => Array.isArray(row) && row.length === bands &&
      row.every(n => Number.isInteger(n) && n >= 0 && n <= 28));
}

function distance(left: number[], right: number[]) {
  let diff = 0;
  for (let k = 0; k < bands; k++) diff += Math.abs(left[k]! - right[k]!);
  return diff / bands;
}

// Constrained dynamic time warping accounts for different speaking rates.
// Align both ends of the utterance, never search for a matching substring.
export function phraseDistance(left: VoicePrint, right: VoicePrint) {
  const n = left.length, m = right.length;
  if (Math.min(n, m) < Math.max(n, m) * 0.60) return Infinity;
  let prev = new Float64Array(m + 1).fill(Infinity);
  let next = prev.slice();
  prev[0] = 0;
  for (let i = 1; i <= n; i++) {
    next.fill(Infinity);
    const center = Math.round(i * m / n);
    const span = Math.ceil(m * 0.22);
    for (let j = Math.max(1, center - span); j <= Math.min(m, center + span); j++) {
      const cost = distance(left[i - 1]!, right[j - 1]!);
      next[j] = Math.min(prev[j - 1]! + 2 * cost, Math.min(prev[j]!, next[j - 1]!) + cost + 0.6);
    }
    [prev, next] = [next, prev];
  }
  return prev[m]! / (n + m);
}
