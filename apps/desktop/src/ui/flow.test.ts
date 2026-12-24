import { describe, expect, it } from "vitest";
import { advance, closeMarks, cutAt, type Flow } from "./flow";

const FRAME = 1 / 60;
const REST: Flow = { shown: 0, speed: 0 };

describe("showing text at an even pace", () => {
  it("turns bursts into steps of about the same size", () => {
    let flow = REST;
    const steps: number[] = [];
    // Twelve characters every fifth of a second.
    for (let frame = 0; frame < 240; frame += 1) {
      const next = advance(flow, 12 * (Math.floor(frame / 12) + 1), FRAME, false);
      steps.push(next.shown - flow.shown);
      flow = next;
    }
    const settled = steps.slice(60);
    expect(Math.max(...settled)).toBeLessThan(3);
    expect(Math.min(...settled)).toBeGreaterThan(0.3);
  });

  it("catches up soon, and at once when the window was out of sight", () => {
    let flow = REST;
    for (let frame = 0; frame < 120; frame += 1) flow = advance(flow, 5_000, FRAME, false);
    expect(5_000 - flow.shown).toBeLessThan(60);
    expect(advance(REST, 5_000, 30, false).shown).toBe(5_000);
    let last = REST;
    for (let frame = 0; frame < 45; frame += 1) last = advance(last, 400, FRAME, true);
    expect(last.shown).toBe(400);
  });

  it("never cuts a character in two", () => {
    expect(cutAt("a😀b", 2)).toBe("a😀");
    expect(cutAt("👩‍💻!", 2)).toBe("👩‍💻");
    expect(cutAt("e\u0301x", 1)).toBe("e\u0301");
    expect(cutAt("早安", 1.9)).toBe("早");
  });
});

describe("markdown that stops anywhere", () => {
  it.each([
    ["這是**重", "這是**重**"],
    ["這是**重點 ", "這是**重點**"],
    ["這是**", "這是"],
    ["這是**重點*", "這是**重點**"],
    ["這是**重點**，", "這是**重點**，"],
    ["跑 `cargo te", "跑 `cargo te`"],
    ["跑 `", "跑 "],
    ["看[說明](https://exa", "看說明"],
    ["看[說", "看說"],
    ["看[說明](https://a.b)。", "看[說明](https://a.b)。"],
    ["**一**\n\n二**三", "**一**\n\n二**三**"],
    ["```js\nconst a = [`b", "```js\nconst a = [`b"],
    ["", ""],
  ])("closes %j", (text, closed) => expect(closeMarks(text)).toBe(closed));
});
