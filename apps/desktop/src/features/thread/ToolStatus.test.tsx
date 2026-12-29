import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useTheme } from "../../lib/theme";
import type { ServerMessage } from "../../protocol/ServerMessage";
import type { StepDetail } from "../../protocol/StepDetail";
import type { TurnView } from "../../protocol/TurnView";
import { Quick } from "../../quick/Quick";
import { reduce } from "../../state/reduce";
import { stopTurn, useLoki } from "../../state/store";
import { Thread } from "./Thread";
import { toolActivity } from "./useTurnActivity";

vi.mock("../../state/store", async (original) => ({
  ...await original<typeof import("../../state/store")>(), stopTurn: vi.fn(),
}));
vi.mock("../../lib/platform", async (original) => ({
  ...await original<typeof import("../../lib/platform")>(), isDesktop: false,
  onQuickShown: async () => () => {}, onQuickHidden: async () => () => {},
  getQuickWake: async () => null, sizeQuick: async () => {},
}));
vi.mock("../../quick/session", () => ({
  followHost: async () => {}, resumeQuick: async () => {}, sendQuick: vi.fn(),
}));
vi.mock("../../quick/useQuickMic", () => ({ useQuickMic: () => {} }));
vi.mock("../../ui/Sprite", () => ({ Sprite: ({ action }: { action: string }) => <i data-pose={action} /> }));

const initial = useLoki.getState();
const { character } = useTheme.getState();
const turn: TurnView = {
  id: "t", conversation_id: "c", position: 0, attempt: 1, status: "streaming",
  user_text: "幫我查一下", reply_text: "", device: "", error: null, usage: null,
  pending: null, created_at: 0, finished_at: null,
};
const request = (call_id: string, name: string): StepDetail => ({
  kind: "tool_requested", needs_approval: false,
  call: { call_id, name, arguments: { question: "private-query", token: "private-value" } },
});
const steps = (...details: StepDetail[]) =>
  details.map((detail, seq) => ({ turn_id: turn.id, detail, seq, elapsed_ms: seq }));
const receive = (message: ServerMessage) => act(() => {
  useLoki.setState((state) => reduce(state, message));
});
const status = (next: Partial<TurnView>) =>
  receive({ type: "turn.status", data: { turn: { ...turn, ...next } } });

beforeEach(() => {
  useLoki.setState({ link: "online", openId: "c", loaded: true, turns: [turn] });
  const tool = { row: 9, frames: 4, fps: 4, loop: true };
  useTheme.setState({ character: { ...character, actions: { ...character.actions, tool } } });
});
afterEach(() => {
  cleanup();
  useLoki.setState(initial, true);
  useTheme.setState({ character });
  vi.clearAllMocks();
});

it.each([{ view: "thread", Panel: Thread }, { view: "quick", Panel: Quick }])(
  "keeps a safe live status beside the $view input across streaming, parallel calls and a queued message",
  async ({ Panel }) => {
    receive({ type: "turn.delta", data: { conversation_id: "c", turn_id: "t", offset: 0, text: "查詢中" } });
    const { container } = render(<Panel />);
    await act(async () => {});
    const line = () => container.querySelector(".tool-status");
    const pose = () => container.querySelector("[data-pose]")?.getAttribute("data-pose");
    const trace = steps(
      request("a", "web_search"), request("b", "mcp_private-name"),
      { kind: "tool_finished", call_id: "b", outcome: "failed", output: "private-error" },
      { kind: "tool_finished", call_id: "a", outcome: "done", output: "private-result" },
    );
    const step = (seq: number) =>
      receive({ type: "turn.step", data: { conversation_id: "c", step: trace[seq]! } });
    step(0);
    expect(line()).toBeNull();
    expect(pose()).toBe("talking");
    status({ status: "running_tool" });
    expect(screen.getByText("查詢中")).toBeTruthy();
    expect(line()?.textContent).toBe("正在使用工具 · 搜尋網路");
    expect(line()?.getAttribute("role")).toBe("status");
    expect(line()?.closest(".thread-scroll, .quick-scroll")).toBeNull();
    step(1);
    status({ id: "next", status: "queued", position: 1 });
    expect(screen.getByText("排隊中")).toBeTruthy();
    expect(line()?.textContent).toBe("正在使用 2 項工具 · 搜尋網路、MCP 工具");
    expect(pose()).toBe("tool");
    expect(container.innerHTML).not.toContain("private-");
    fireEvent.click(screen.getByRole("button", { name: "停止" }));
    expect(stopTurn).toHaveBeenCalledWith("t");
    step(2);
    expect(line()?.textContent).toBe("正在使用工具 · 搜尋網路");
    step(3);
    expect(line()).toBeNull();
    expect(pose()).not.toBe("tool");
    expect(container.innerHTML).not.toContain("private-");
    status({ status: "streaming" });
    expect(pose()).toBe("talking");
    status({ status: "completed", reply_text: "查詢中" });
    expect(pose()).toBe("thinking");
  },
);

it("keeps approval, review and execution distinct, even without a trace", () => {
  const call = { name: "run_command", call_id: "cmd", arguments: { command: "private-command" } };
  const pending = {
    ...call, risk: null, doubt: null, may_last: false,
  };
  const { container } = render(<Thread />);
  const line = () => container.querySelector(".tool-status")?.textContent;
  status({ status: "awaiting_approval", pending });
  expect(line()).toBe("等待你允許 · 執行指令");
  expect(container.querySelector('[data-pose="asking"]')).toBeTruthy();
  status({ status: "reviewing" });
  expect(line()).toBe("正在審查指令");
  expect(container.querySelector('[data-pose="thinking"]')).toBeTruthy();
  status({ status: "running_tool" });
  expect(line()).toBe("正在使用工具");
  const trace = steps(
    { kind: "tool_requested", call, needs_approval: true },
    { kind: "tool_answered", call_id: "cmd", answer: "once", device: "" },
    { kind: "tool_reviewed", call_id: "cmd", verdict: "allow", why: "private-review", reviewer: "" },
  );
  receive({ type: "turn.trace", data: { turn_id: "t", steps: trace } });
  expect(line()).toBe("正在使用工具 · 執行指令");
  expect(container.innerHTML).not.toContain("private-");
  act(() => useLoki.setState({ link: "offline" }));
  expect(line()).toBeUndefined();
  expect(container.querySelector('[data-pose="tool"], .deed .shimmer')).toBeNull();
});

it.each(["completed", "cancelled", "failed"] as const)(
  "drops unfinished calls on %s even when the tool never reported a result",
  (ending) => {
    status({ status: "running_tool" });
    receive({ type: "turn.trace", data: { turn_id: "t", steps: steps(request("a", "current_time")) } });
    const { container } = render(<Thread />);
    expect(screen.getByRole("status").textContent).toContain("查看時間");
    status({
      status: ending, reply_text: "收到",
      error: ending === "failed" ? { kind: "host_failed", stage: "tool", detail: "private-error" } : null,
    });
    expect(container.querySelector('.tool-status, [data-pose="tool"]')).toBeNull();
    expect(container.innerHTML).not.toContain("private-error");
    if (ending === "cancelled") expect(screen.getByText("已停止")).toBeTruthy();
    if (ending === "failed") expect(screen.getByRole("alert")).toBeTruthy();
  },
);

it("does not turn a blocked extension into a raw command card", () => {
  const trace = steps(request("a", "skill_private-name"), {
    kind: "tool_finished", call_id: "a", outcome: "blocked", output: "private-output",
  });
  receive({ type: "turn.trace", data: { turn_id: "t", steps: trace } });
  const { container } = render(<Thread />);
  expect(screen.getByText("讀取技能")).toBeTruthy();
  expect(container.innerHTML).not.toContain("private-");
  expect(screen.queryByRole("button", { name: "複製指令" })).toBeNull();
});

it("never exposes unknown names or reopens a closed call from a trace", () => {
  const running = { ...turn, status: "running_tool" } as const;
  const call = request("id", "private-name");
  expect(toolActivity(running, steps(call))?.labels).toEqual(["其他工具"]);
  for (const outcome of ["done", "failed", "denied", "blocked"] as const) {
    const end = { kind: "tool_finished", call_id: "id", outcome, output: "private" } as const;
    expect(toolActivity(running, steps(call, end))).toBeNull();
    expect(toolActivity(running, steps(call, end, request("new", "recall")))?.labels).toEqual(["搜尋記憶"]);
  }
  expect(toolActivity(running, steps(call, { kind: "cancelled", stage: "tool", reasoning: "" }))).toBeNull();
});

it("does not carry the last tool's running status into a request still needing permission", () => {
  const running = { ...turn, status: "running_tool" } as const;
  const guarded: StepDetail = {
    kind: "tool_requested", needs_approval: true,
    call: { name: "run_command", call_id: "cmd", arguments: { command: "private-command" } },
  };
  const batch: StepDetail[] = [
    request("a", "read_file"),
    { kind: "tool_finished", call_id: "a", outcome: "done", output: "" },
    guarded,
  ];
  const answer = (answer: "no" | "once" | "standing"): StepDetail =>
    ({ kind: "tool_answered", call_id: "cmd", answer, device: "" });
  expect(toolActivity(running, steps(...batch))).toBeNull();
  expect(toolActivity(running, steps(...batch, answer("no")))).toBeNull();
  expect(toolActivity(running, steps(...batch, answer("once")))?.labels).toEqual(["執行指令"]);
  expect(toolActivity(running, steps(...batch, answer("standing")))?.labels).toEqual(["執行指令"]);
  expect(toolActivity({ ...turn, status: "reviewing" }, steps(...batch))?.status).toBe("reviewing");
});
