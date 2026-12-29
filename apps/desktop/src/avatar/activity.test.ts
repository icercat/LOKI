import { expect, it } from "vitest";
import type { DreamReport } from "../protocol/DreamReport";
import type { ServerMessage } from "../protocol/ServerMessage";
import type { TurnStatus } from "../protocol/TurnStatus";
import { follow, mood, QUIET } from "./activity";

const dreamt = (report: DreamReport | null): ServerMessage => ({ type: "dreamt", data: { report } });
const status = (status: TurnStatus, id = "t"): ServerMessage => ({
  type: "turn.status",
  data: { turn: {
    id, conversation_id: "c", position: 0, attempt: 1, status,
    user_text: "早", reply_text: "", device: "", error: null, usage: null,
    pending: null, created_at: 0, finished_at: null,
  } },
});

it("keeps what it dreamt of until somebody talks", () => {
  const report = { added: 2, merged: 0, conflicts: 0 };
  const awake = [report, null, { added: 0, merged: 0, conflicts: 0 }]
    .map(dreamt)
    .reduce(follow, QUIET);
  expect(awake.dream).toEqual(report);
  expect(follow(awake, status("queued")).dream).toBeNull();
});

it("follows real execution across speech, approval, review and a queued follow-up", () => {
  const talking = follow(follow(QUIET, status("streaming")), {
    type: "turn.delta", data: { turn_id: "t", conversation_id: "c", offset: 0, text: "查一下" },
  });
  const asking = follow(talking, status("awaiting_approval"));
  const reviewing = follow(asking, status("reviewing"));
  const running = follow(reviewing, status("running_tool"));
  expect([talking, asking, reviewing, running].map(mood)).toEqual(["talking", "asking", "thinking", "tool"]);
  expect(follow(running, status("queued", "other"))).toBe(running);
  expect(follow(running, status("queued"))).toBe(running);
  expect(follow(running, status("cancelled", "other"))).toBe(running);
  expect(mood(follow(running, status("calling_model")))).toBe("thinking");
  const resumed = follow(running, status("streaming"));
  expect(mood(resumed)).toBe("talking");
  expect(resumed.turn?.reply_text).toBe("查一下");
});

it("clears execution after each ending or lost activity and rejects a gesture named tool", () => {
  expect(follow(QUIET, { type: "avatar.play", data: { action: "tool" } })).toBe(QUIET);
  const running = follow(QUIET, status("running_tool"));
  for (const ending of ["completed", "cancelled", "failed"] as const) {
    const ended = follow(running, status(ending));
    expect(mood(ended)).toBe(ending === "failed" ? "sad" : "idle");
    expect(follow(ended, status("running_tool"))).toBe(ended);
  }
  expect(mood(follow(running, { type: "resync" }))).toBe("idle");
  expect(mood(follow(running, { type: "conversation.removed", data: { id: "c" } }))).toBe("idle");
});

it("stops typing on the matching tool completion without waiting for another model status", () => {
  const running = follow(QUIET, status("running_tool"));
  const done = (turn_id: string): ServerMessage => ({ type: "avatar.tool_finished", data: { turn_id } });
  expect(follow(running, done("another"))).toBe(running);
  const between = follow(running, done("t"));
  expect(mood(between)).toBe("thinking");
  expect(mood(follow(between, status("running_tool")))).toBe("tool");
});
