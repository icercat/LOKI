import { describe, expect, it, vi } from "vitest";
import { isWake, VoiceGate } from "./wake";

vi.mock("../lib/platform", async (original) => ({
  ...await original<typeof import("../lib/platform")>(),
  openQuick: vi.fn(),
}));

describe("hands-free local listening", () => {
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
