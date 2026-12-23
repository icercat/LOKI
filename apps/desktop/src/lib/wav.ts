/** What speech models are trained on. More would only take longer to send. */
export const SAMPLE_RATE = 16_000;
const HEADER_BYTES = 44;

/** Uncompressed 16-bit mono, which every service can read. */
export function encodeWav(samples: Float32Array): Uint8Array {
  const bytes = new Uint8Array(HEADER_BYTES + samples.length * 2);
  const view = new DataView(bytes.buffer);
  const word = (at: number, text: string) =>
    [...text].forEach((letter, place) => view.setUint8(at + place, letter.charCodeAt(0)));
  word(0, "RIFF");
  view.setUint32(4, bytes.length - 8, true);
  word(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, SAMPLE_RATE, true);
  view.setUint32(28, SAMPLE_RATE * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  word(36, "data");
  view.setUint32(40, samples.length * 2, true);
  samples.forEach((sample, place) => {
    const kept = Math.max(-1, Math.min(1, sample));
    view.setInt16(HEADER_BYTES + place * 2, Math.round(kept * 32_767), true);
  });
  return bytes;
}

const CHUNK = 0x8000;

export function toBase64(bytes: Uint8Array): string {
  let text = "";
  for (let at = 0; at < bytes.length; at += CHUNK) {
    text += String.fromCharCode(...bytes.subarray(at, at + CHUNK));
  }
  return btoa(text);
}

/** Turns whatever the microphone recorded into the samples above. */
export async function samplesOf(recorded: Blob): Promise<Float32Array> {
  // Decoding resamples to the rate of the context it is done in.
  const context = new OfflineAudioContext(1, 1, SAMPLE_RATE);
  const sound = await context.decodeAudioData(await recorded.arrayBuffer());
  const mixed = new Float32Array(sound.length);
  for (let channel = 0; channel < sound.numberOfChannels; channel += 1) {
    const data = sound.getChannelData(channel);
    for (let place = 0; place < mixed.length; place += 1) {
      mixed[place] = (mixed[place] ?? 0) + (data[place] ?? 0) / sound.numberOfChannels;
    }
  }
  return mixed;
}
