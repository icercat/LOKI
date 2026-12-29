import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { FileChange } from "../../protocol/FileChange";
import type { ToolOutcome } from "../../protocol/ToolOutcome";
import type { TraceStep } from "../../protocol/TraceStep";
import type { TurnView } from "../../protocol/TurnView";

const store = vi.hoisted(() => ({ answerTool: vi.fn(), recallSteps: vi.fn(), endTrust: vi.fn() }));
vi.mock("../../state/store", async (original) => ({
  ...(await original<typeof import("../../state/store")>()),
  ...store,
}));
const { useLoki } = await import("../../state/store");
const { Deeds } = await import("./Deeds");
const { ToolCard } = await import("./ToolCard");
const { Trust } = await import("./Trust");
const initial = useLoki.getState();

const turn = (over: Partial<TurnView> = {}) =>
  ({
    id: "t1",
    conversation_id: "c1",
    position: 0,
    attempt: 1,
    status: "completed",
    user_text: "整理",
    reply_text: "好了",
    device: "mac",
    error: null,
    usage: null,
    pending: null,
    created_at: 0,
    finished_at: 1,
    ...over,
  }) as TurnView;

const change: FileChange = {
  path: "D:\\notes\\週末.md",
  is_new: false,
  diff: " # 週末\n-找展覽\n+看攝影展\n@\n+帶雨傘\n",
  added: 2,
  removed: 1,
};

function did(count: number, last: ToolOutcome | null = "done"): TraceStep[] {
  const details = Array.from({ length: count }, (_, at) => {
    const call_id = `call-${at}`;
    const outcome = at === count - 1 ? last : "done";
    const call = { call_id, name: "read_file", arguments: { path: `/a/${at}.txt` } };
    return [
      { kind: "tool_requested", call, needs_approval: false },
      ...(outcome ? [{ kind: "tool_finished", call_id, outcome, output: "" }] : []),
    ];
  }).flat();
  return details.map((detail, seq) => ({ turn_id: "t1", seq, elapsed_ms: seq, detail }) as TraceStep);
}
const know = (steps: TraceStep[]) => useLoki.setState({ traces: { t1: steps } });
const lines = () => screen.queryAllByRole("listitem").map((line) => line.textContent);

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
  useLoki.setState(initial, true);
});

it("folds the steps of a finished reply and opens them in place", () => {
  know(did(7));
  render(<Deeds turn={turn()} />);
  const fold = screen.getByRole("button", { name: "做了 7 步" });
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  expect(lines()).toEqual([]);
  fireEvent.click(fold);
  expect(lines()).toHaveLength(7);
  fireEvent.click(fold);
  expect(lines()).toEqual([]);
});

it("shows the newest steps while it works and folds them a moment after", () => {
  useLoki.setState({ link: "online" });
  know(did(7, null));
  const { container, rerender } = render(<Deeds turn={turn({ status: "running_tool" })} />);
  expect(screen.getByRole("button", { name: "先前 3 步" })).toBeTruthy();
  expect(lines()).toEqual(["讀 3.txt", "讀 4.txt", "讀 5.txt", "讀 6.txt"]);
  expect(container.querySelectorAll(".shimmer")).toHaveLength(1);

  act(() => know(did(7)));
  rerender(<Deeds turn={turn()} />);
  expect(lines()).toHaveLength(4);
  act(() => vi.advanceTimersByTime(1_000));
  expect(lines()).toEqual([]);
  expect(screen.getByRole("button", { name: "做了 7 步" })).toBeTruthy();
});

it("leaves a single step as it is, and says when it went wrong", () => {
  know(did(1, "failed"));
  render(<Deeds turn={turn()} />);
  expect(lines()).toEqual(["讀 0.txt沒有成功"]);
  expect(screen.queryByRole("button")).toBeNull();
});

it("keeps commands, URL credentials and full paths out of step text and tooltips", () => {
  useLoki.setState({ link: "online" });
  const calls = [
    { name: "read_web_page", arguments: { url: "https://user:private-key@example.org/a?token=private-token" } },
    { name: "read_file", arguments: { path: "/private-path/report.txt" } },
    { name: "run_command", arguments: { command: "echo private-command" } },
  ];
  const steps = calls.flatMap((call, index): TraceStep[] => {
    const call_id = String(index);
    const seq = 2 * index;
    const command = call.name === "run_command";
    return [
      { turn_id: "t1", seq, elapsed_ms: seq, detail: {
        kind: "tool_requested", call: { ...call, call_id }, needs_approval: command,
      } },
      { turn_id: "t1", seq: seq + 1, elapsed_ms: seq + 1, detail: command
        ? { kind: "tool_answered", call_id, answer: "once", device: "" }
        : { kind: "tool_finished", call_id, outcome: "done", output: "" } },
    ];
  });
  know(steps);
  const { container } = render(<Deeds turn={turn({ status: "running_tool" })} />);
  expect(lines()).toEqual(["讀 example.org", "讀 report.txt", "執行指令"]);
  expect(container.innerHTML).not.toContain("private-");
});

it("looks up the steps of a turn that ended without words", () => {
  const { rerender } = render(<Deeds turn={turn()} />);
  expect(store.recallSteps).not.toHaveBeenCalled();
  rerender(<Deeds turn={turn({ reply_text: "" })} />);
  expect(store.recallSteps).toHaveBeenCalledWith("t1");
});

const asking = (over: Partial<FileChange> = {}, may_last = true) =>
  turn({
    status: "awaiting_approval",
    pending: {
      call_id: "e1",
      name: "edit_file",
      arguments: {},
      risk: null,
      doubt: null,
      may_last,
      change: { ...change, ...over },
    },
  });
const own = (owner: boolean) => useLoki.setState({ welcome: { owner } as never });
const LASTING = "這段對話 15 分鐘內都可以修改檔案";

it("shows which file changes and every line with its sign", () => {
  own(true);
  render(<ToolCard turn={asking()} />);
  const card = screen.getByRole("group", { name: "修改檔案：週末.md" });
  expect(card.textContent).toContain("D:\\notes");
  expect(card.textContent).toContain("+2−1");
  const shown = [...card.querySelectorAll(".diff-line")].map((line) => line.textContent);
  expect(shown).toEqual(["# 週末", "−找展覽", "+看攝影展", "⋯", "+帶雨傘"]);
});

it("says how much of a change is still out of sight", () => {
  own(true);
  // Lines of 20 px in a box of 60 px, measured from the top of the box.
  const at = (box: Partial<Record<keyof HTMLElement, (this: HTMLElement) => number>>) =>
    Object.entries(box).map(([name, get]) =>
      vi.spyOn(HTMLElement.prototype, name as "offsetTop", "get").mockImplementation(get),
    );
  const place = (line: HTMLElement) => [...(line.parentElement?.children ?? [])].indexOf(line);
  const spies = at({
    offsetTop() {
      return place(this) * 20;
    },
    offsetHeight: () => 20,
    clientHeight: () => 60,
  });
  const diff = Array.from({ length: 10 }, (_, n) => `+line ${n}`).join("\n");
  render(<ToolCard turn={asking({ diff })} />);
  const more = () => screen.queryByRole("button", { name: /^下面還有/ })?.textContent;
  expect(more()).toBe("下面還有 9 行");
  const box = screen.getByRole("region", { name: "修改內容" });
  box.scrollTop = 80;
  fireEvent.scroll(box);
  expect(more()).toBe("下面還有 5 行");
  box.scrollTop = 140;
  fireEvent.scroll(box);
  expect(more()).toBeUndefined();
  for (const spy of spies) spy.mockRestore();
});

it("passes on each answer, once", () => {
  own(true);
  store.answerTool.mockResolvedValue({});
  const { unmount } = render(<ToolCard turn={asking()} />);
  fireEvent.click(screen.getByRole("button", { name: LASTING }));
  fireEvent.click(screen.getByRole("button", { name: "允許一次" }));
  expect(store.answerTool.mock.calls).toEqual([["t1", "e1", true, { isLasting: true }]]);
  unmount();
  render(<ToolCard turn={asking()} />);
  fireEvent.click(screen.getByRole("button", { name: "不要" }));
  expect(store.answerTool).toHaveBeenLastCalledWith("t1", "e1", false, {});
});

it("offers a lasting yes only where one counts", () => {
  own(false);
  const { rerender } = render(<ToolCard turn={asking()} />);
  expect(screen.queryByRole("button", { name: LASTING })).toBeNull();
  act(() => own(true));
  rerender(<ToolCard turn={asking({ is_new: true }, false)} />);
  expect(screen.queryByRole("button", { name: LASTING })).toBeNull();
  expect(screen.getByRole("group", { name: "新增檔案：週末.md" })).toBeTruthy();
});

it("says what may go on, for how long, and ends all of it", () => {
  const { container } = render(<Trust />);
  const allow = (commands: number | null, files: number | null) => {
    const until = (minutes: number | null) => minutes && Date.now() + minutes * 60_000;
    act(() => useLoki.setState({ trustedUntil: until(commands), filesTrustedUntil: until(files) }));
    return container.querySelector(".trust-words")?.textContent;
  };
  expect(allow(null, null)).toBeUndefined();
  expect(allow(null, 15)).toBe("可修改檔案，剩 15 分鐘");
  expect(allow(12, null)).toBe("可執行指令，剩 12 分鐘");
  expect(allow(15, 15)).toBe("可執行指令、修改檔案，剩 15 分鐘");
  expect(allow(3, 15)).toBe("可執行指令 3 分鐘、修改檔案 15 分鐘");
  fireEvent.click(screen.getByRole("button", { name: "收回" }));
  expect(store.endTrust).toHaveBeenCalled();
});
