import { expect, it } from "vitest";
import { ReactionGate } from "./reactionGate";

const voice = (db: number) => Float32Array.from({ length: 320 },
  (_, index) => Math.sqrt(2) * 10 ** (db/20) * Math.sin(2 * Math.PI * 200 * index / 16000));
function play(...parts: [number, number][]) {
  const gate = new ReactionGate();
  let block = 0;
  const hits: number[] = [];
  for (const [count, db] of parts) {
    const input = voice(db);
    for (let i = 0; i < count; ++i, ++block) {
      if (gate.take(input, block/50)) hits.push(block);
    }
  }
  return hits;
}
it("rejects room noise, normal conversation and two loud clicks", () => {
  expect(play([100,-48],[25,-26],[2,-7],[10,-30],[2,-8],[50,-27])).toEqual([]);
});
it("detects a short voiced exclamation after about 100 ms", () => {
  expect(play([100,-44],[7,-12])).toEqual([104]);
});
it("requires a relative rise over ordinary loud speech", () => {
  expect(play([150,-25],[20,-18],[24,-26],[10,-9])).toEqual([198]);
});
it("only rearms after silence and cooldown", () => {
  expect(play([100,-47],[300,-10],[30,-45],[15,-9])).toEqual([104,434]);
});
it("rejects broadband noise", () => {
  const gate = new ReactionGate();
  let seed = 2;
  const noise = Float32Array.from({length:320}, () => ((seed=seed*16807%2147483647)/2147483647)-.5);
  for (let i = 0; i < 140; ++i) expect(gate.take(i<100 ? voice(-48) : noise, i/50)).toBe(false);
});
