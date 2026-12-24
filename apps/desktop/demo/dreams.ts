import type { DreamChange } from "../src/protocol/DreamChange";
import type { DreamReport } from "../src/protocol/DreamReport";
import type { Memory } from "../src/protocol/Memory";

const newId = () => crypto.randomUUID();
const memory = (text: string): Memory => ({ id: newId(), text, created_at: Date.now() });

export interface Kept {
  memories: readonly Memory[];
  changes: readonly DreamChange[];
}

/** One of each kind, the first time. Nothing was said since, the next. */
export function dream({ memories, changes }: Kept): Kept & { report: DreamReport } {
  const nothing = { added: 0, merged: 0, conflicts: 0 };
  const budget = memories.find(({ text }) => text.includes("4,500"));
  const twins = memories.filter(({ text }) => text.includes("花生"));
  if (changes.length > 0 || !budget || twins.length < 2) {
    return { memories, changes, report: nothing };
  }
  const at = Date.now();
  const merged = memory("對花生過敏，不能吃花生醬");
  const added = memory("週末喜歡看展覽");
  const newBudget = memory("每週預算改成 5,000 元");
  const made: DreamChange[] = [
    { id: newId(), kind: "conflict", at, memory: budget, others: [newBudget], because: "兩個不同的每週預算" },
    { id: newId(), kind: "merged", at, memory: merged, others: twins, because: "" },
    { id: newId(), kind: "added", at, memory: added, others: [], because: "週末有什麼展覽" },
  ];
  return {
    memories: [added, merged, newBudget, ...memories.filter((item) => !twins.includes(item))],
    changes: made,
    report: { added: 1, merged: 1, conflicts: 1 },
  };
}

export function undo({ memories, changes }: Kept, id: string): Kept {
  const change = changes.find((item) => item.id === id);
  const rest = changes.filter((item) => item.id !== id);
  if (!change || change.kind === "conflict") return { memories, changes: rest };
  const without = memories.filter((item) => item.id !== change.memory.id);
  return { memories: [...change.others, ...without], changes: rest };
}

/** A change is over once what it is about is gone. */
export function forget({ memories, changes }: Kept, id: string): Kept {
  const isAbout = ({ kind, memory: made, others }: DreamChange) =>
    made.id === id || (kind === "conflict" && others.some((other) => other.id === id));
  return {
    memories: memories.filter((item) => item.id !== id),
    changes: changes.filter((change) => !isAbout(change)),
  };
}
