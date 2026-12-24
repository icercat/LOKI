import { expect, it } from "vitest";
import type { StepDetail } from "../protocol/StepDetail";
import type { TraceStep } from "../protocol/TraceStep";
import { deedsOf } from "./deeds";

const steps = (...details: StepDetail[]): TraceStep[] =>
  details.map((detail, seq) => ({ turn_id: "t", seq, elapsed_ms: seq, detail }));
const asked = (call_id: string, name: string, values: Record<string, string>): StepDetail => ({
  kind: "tool_requested",
  call: { call_id, name, arguments: values },
  needs_approval: false,
});
const finished = (call_id: string, outcome: "done" | "failed" | "denied"): StepDetail => ({
  kind: "tool_finished",
  call_id,
  outcome,
  output: "",
});
const lines = (list: ReturnType<typeof deedsOf>) =>
  list.map(({ verb, object, state }) => `${verb} ${object} ${state}`);

it("tells each step in a verb and an object", () => {
  const told = deedsOf(
    steps(
      asked("1", "web_search", { question: "台北週末展覽" }),
      finished("1", "done"),
      asked("2", "read_web_page", { url: "https://www.weekend.example/a?b=1" }),
      finished("2", "failed"),
      asked("3", "read_file", { path: "D:\\文件\\報價.pdf" }),
      asked("4", "list_folder", { path: "/home/a/notes/" }),
      asked("5", "search_files", { text: "invoice", folder: "/home/a" }),
      asked("6", "run_command", { command: "git status\n  --short", reason: "看改了什麼" }),
      asked("7", "made_up", {}),
    ),
    { isOver: false },
  );
  expect(lines(told)).toEqual([
    "搜尋 台北週末展覽 done",
    "讀 weekend.example failed",
    "讀 報價.pdf running",
    "看資料夾 notes running",
    "在資料夾找 「invoice」 running",
    "執行 git status --short running",
    "made_up  running",
  ]);
  expect(told[1]?.whole).toBe("https://www.weekend.example/a?b=1");
});

it("tells a long file read in pieces as one step", () => {
  const read = (id: string, path: string) => asked(id, "read_file", { path });
  const list = steps(
    read("1", "/a.pdf"),
    finished("1", "done"),
    read("2", "/a.pdf"),
    finished("2", "done"),
    read("3", "/b.pdf"),
    finished("3", "failed"),
    read("4", "/b.pdf"),
  );
  const told = deedsOf(list, { isOver: false });
  expect(lines(told)).toEqual(["讀 a.pdf done", "讀 b.pdf failed", "讀 b.pdf running"]);
  expect(told[0]?.id).toBe("1");
});

it("says what was looked for, by words or by name", () => {
  const list = steps(asked("1", "search_files", { name: "*.md" }));
  expect(lines(deedsOf(list, { isOver: false }))).toEqual(["在資料夾找 「*.md」 running"]);
});

it("leaves out what nobody would look for", () => {
  const trivial = ["current_time", "play_action", "recall"].map((name) => asked(name, name, {}));
  expect(deedsOf(steps(...trivial), { isOver: false })).toEqual([]);
});

it("knows a new file from a changed one, and what waits or was cut off", () => {
  const change = { path: "D:\\notes\\a.md", is_new: true, diff: "+a", added: 1, removed: 0 };
  const list = steps(
    { ...asked("1", "write_file", { path: "a.md" }), change } as StepDetail,
    { ...asked("2", "write_file", { path: "a.md" }), change: { ...change, is_new: false } } as StepDetail,
  );
  expect(lines(deedsOf(list, { askingId: "2", isOver: false }))).toEqual([
    "新增 a.md running",
    "修改 a.md asking",
  ]);
  expect(deedsOf(list, { isOver: true }).map(({ state }) => state)).toEqual(["stopped", "stopped"]);
});
