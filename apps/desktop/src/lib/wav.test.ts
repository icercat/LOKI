import { expect, it } from "vitest";
import { encodeWav, SAMPLE_RATE, toBase64 } from "./wav";

it("writes a header other programs understand, and never overflows", () => {
  const bytes = encodeWav(new Float32Array([0, 1, -1, 3]));
  const view = new DataView(bytes.buffer);
  expect(new TextDecoder().decode(bytes.subarray(0, 4))).toBe("RIFF");
  expect(view.getUint32(24, true)).toBe(SAMPLE_RATE);
  expect(view.getUint32(40, true)).toBe(8);
  expect([44, 46, 48, 50].map((at) => view.getInt16(at, true))).toEqual([0, 32767, -32767, 32767]);
});

it("encodes long recordings in pieces", () => {
  const bytes = new Uint8Array(100_000).fill(65);
  expect(atob(toBase64(bytes))).toBe("A".repeat(100_000));
});
