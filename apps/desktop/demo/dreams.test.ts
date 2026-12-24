import { expect, test } from "vitest";
import { dream, forget, type Kept, undo } from "./dreams";

const kept = (...texts: string[]): Kept => ({
  memories: texts.map((text) => ({ id: text, text, created_at: 0 })),
  changes: [],
});
const texts = ({ memories }: Kept) => memories.map(({ text }) => text).sort();

test("every change of the example dream can be taken back", () => {
  const before = kept("每週預算是 4,500 元", "對花生過敏", "花生醬不能吃");
  const { report, ...after } = dream(before);
  expect(report).toEqual({ added: 1, merged: 1, conflicts: 1 });
  expect(dream(after).report.added).toBe(0);
  const back = after.changes.reduce((state, { id }) => undo(state, id), after as Kept);
  expect(back.changes).toEqual([]);
  expect(texts(back)).toEqual(expect.arrayContaining(texts(before)));
});

test("forgetting one side settles a contradiction", () => {
  const after = dream(kept("每週預算是 4,500 元", "對花生過敏", "花生醬不能吃"));
  const settled = forget(after, "每週預算是 4,500 元");
  expect(settled.changes.map(({ kind }) => kind)).toEqual(["merged", "added"]);
});
