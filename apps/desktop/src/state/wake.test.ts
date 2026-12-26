import { describe, expect, it, vi } from "vitest";
import { isWake, VoiceGate } from "./wake";
import { nextWakeReply, wakeReplies } from "../lib/wakeReplies";

vi.mock("../lib/platform", async (original) => ({
  ...await original<typeof import("../lib/platform")>(),
  openQuick: vi.fn(),
}));

describe("hands-free local listening", () => {
  it("varies greetings without repeating or using a transcript", () => {
    let last = -1;
    for (let i = 0; i < 100; ++i) {
      const next = nextWakeReply(last);
      expect(wakeReplies[next]).toBeTruthy();
      expect(next).not.toBe(last);
      last = next;
    }
  });
  it("does not mistake the tail of a long conversation for a short call", () => {
    const gate = new VoiceGate();
    for (let i = 0; i < 53; ++i) gate.take(new Float32Array([1]), 0.03);
    for (let i = 0; i < 6; ++i) expect(gate.take(new Float32Array([0]), 0.03)).toBeUndefined();
    for (const level of [1, 1, 0, 0, 0, 0]) gate.take(new Float32Array([level]), 0.03);
    expect(gate.take(new Float32Array([0]), 0.03)).toBeTruthy();
  });
  it("opens only for a complete wake phrase", () => {
    for (const phrase of ["喂，洛基！", "嘿 Loki", "Hey, Loki!", "喂洛姬", "黑落基", "黑洛基", "黑 Loki", "魏洛基", "喂落基"]) {
      expect(isWake(phrase), phrase).toBe(true);
    }
    for (const phrase of ["", "Loki", "洛基", "你剛剛說喂洛基嗎", "hey look", "嘿", "Hey Loki, stop", "落基", "黑落基山脈", "魏洛基你好"]) {
      expect(isWake(phrase), phrase).toBe(false);
    }
  });
  it("holds only a short pre-roll and waits for speech to end", () => {
    const gate = new VoiceGate();
    const block = (level: number) => gate.take(new Float32Array(1600).fill(level), 0.03);
    for (let i = 0; i < 200; i++) expect(block(0)).toBeUndefined();
    expect(block(0.2)).toBeUndefined();
    expect(block(0.2)).toBeUndefined();
    for (let i = 0; i < 4; i++) expect(block(0)).toBeUndefined();
    expect(block(0)).toHaveLength(10);
    expect(block(0)).toBeUndefined();
    block(1);
    for (let i = 0; i < 6; i++) expect(block(0)).toBeUndefined();
  });
});
