import { describe, expect, it } from "vitest";
import type { ServerMessage } from "../protocol/ServerMessage";
import type { TraceStep } from "../protocol/TraceStep";
import type { TurnView } from "../protocol/TurnView";
import { EMPTY, momentsOf, patchyTurns, reduce, type Timeline } from "./reduce";

const turn = (over: Partial<TurnView> = {}): TurnView => ({
  id: "t1",
  conversation_id: "c1",
  position: 0,
  attempt: 1,
  status: "streaming",
  user_text: "hi",
  reply_text: "",
  device: "mac",
  error: null,
  usage: null,
  pending: null,
  created_at: 0,
  finished_at: null,
  ...over,
});

const open: Timeline = { ...EMPTY, openId: "c1", loaded: true, turns: [turn()] };
const delta = (offset: number, text: string): ServerMessage => ({
  type: "turn.delta",
  data: { turn_id: "t1", conversation_id: "c1", offset, text },
});
const status = (next: TurnView): ServerMessage => ({ type: "turn.status", data: { turn: next } });
const play = (state: Timeline, ...messages: ServerMessage[]) =>
  messages.reduce((now, message) => reduce(now, message, 1_000), state);

describe("streaming", () => {
  it("appends in order, counting emoji the way the host does", () => {
    const state = play(open, delta(0, "🙂"), delta(2, "好"));
    expect(state.turns[0]?.reply_text).toBe("🙂好");
  });

  it("ignores pieces it already has", () => {
    const state = play(open, delta(0, "ab"), delta(0, "ab"));
    expect(state.turns[0]?.reply_text).toBe("ab");
  });

  it("asks for a fresh copy when a piece is missing", () => {
    expect(play(open, delta(5, "x")).stale).toBe(true);
    expect(play(open, { type: "resync" }).stale).toBe(true);
  });

  it("keeps the text when a status without text arrives", () => {
    const state = play(open, delta(0, "ab"), status(turn({ status: "streaming" })));
    expect(state.turns[0]?.reply_text).toBe("ab");
  });

  it("never goes back from finished to running", () => {
    const done = turn({ status: "completed", reply_text: "all" });
    const state = play(open, status(done), status(turn({ status: "calling_model" })), delta(3, "x"));
    expect(state.turns[0]).toEqual(done);
  });
});

it("ignores news from conversations that are not open", () => {
  const other = turn({ id: "t9", conversation_id: "c2" });
  expect(play(open, status(other)).turns).toHaveLength(1);
  const late: ServerMessage = {
    type: "conversation.snapshot",
    data: {
      conversation: { id: "c2", title: "", created_at: 0, updated_at: 0 },
      turns: [other],
      trusted_ms: null,
      files_ms: null,
    },
  };
  expect(play(open, late).turns).toEqual(open.turns);
});

it("moves the conversation just used to the top", () => {
  const item = (id: string, updated_at: number) => ({ id, title: id, created_at: 0, updated_at });
  const state = play(
    EMPTY,
    { type: "conversation.list", data: { items: [item("a", 2), item("b", 1)] } },
    { type: "conversation.changed", data: { conversation: item("b", 3) } },
  );
  expect(state.conversations.map(({ id }) => id)).toEqual(["b", "a"]);
});

it("groups attempts and marks the ones that ended early as branches", () => {
  const moments = momentsOf([
    turn({ id: "a", status: "failed" }),
    turn({ id: "b", attempt: 2, status: "cancelled" }),
    turn({ id: "c", attempt: 3, status: "completed" }),
    turn({ id: "d", position: 1, status: "failed" }),
  ]);
  expect(moments.map(({ current }) => current.id)).toEqual(["c", "d"]);
  expect(moments.map(({ branches }) => branches.map(({ id }) => id))).toEqual([["a", "b"], ["d"]]);
});

it("keeps live steps that overtook the stored trace", () => {
  const step = (seq: number) =>
    ({ turn_id: "t1", seq, elapsed_ms: seq, detail: { kind: "received", device: "mac" } }) as const;
  const state = play(
    open,
    { type: "turn.step", data: { conversation_id: "c1", step: step(2) } } as ServerMessage,
    { type: "turn.trace", data: { turn_id: "t1", steps: [step(0), step(1)] } } as ServerMessage,
  );
  expect(state.traces.t1?.map(({ seq }) => seq)).toEqual([0, 1, 2]);
});

it("counts a lasting yes from this computer's clock, for the open conversation only", () => {
  const trust = (
    conversation_id: string,
    trusted_ms: number | null,
    files_ms: number | null = null,
  ): ServerMessage => ({
    type: "trust.changed",
    data: { conversation_id, trusted_ms, files_ms },
  });
  expect(play(open, trust("c2", 500)).trustedUntil).toBeNull();
  const trusted = play(open, trust("c1", 500));
  expect(trusted.trustedUntil).toBe(1_500);
  expect(trusted.filesTrustedUntil).toBeNull();
  const both = play(trusted, trust("c1", 400, 900));
  expect([both.trustedUntil, both.filesTrustedUntil]).toEqual([1_400, 1_900]);
  expect(play(both, trust("c1", null))).toMatchObject({ trustedUntil: null, filesTrustedUntil: null });
});

it("asks again only for steps that were missed in part", () => {
  const step = (turn_id: string, detail: object) =>
    ({ turn_id, seq: 0, elapsed_ms: 0, detail }) as TraceStep;
  const turns = [
    turn({ id: "old", status: "completed" }),
    turn({ id: "cut", status: "completed" }),
    turn({ id: "whole", status: "completed" }),
    turn({ id: "now", status: "running_tool" }),
  ];
  const traces = {
    cut: [step("cut", { kind: "received", device: "mac" })],
    whole: [step("whole", { kind: "completed" })],
  };
  expect(patchyTurns({ turns, traces })).toEqual(["cut", "now"]);
});
