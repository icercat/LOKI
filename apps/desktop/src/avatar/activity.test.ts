import { expect, it } from "vitest";
import type { DreamReport } from "../protocol/DreamReport";
import type { ServerMessage } from "../protocol/ServerMessage";
import { follow, QUIET } from "./activity";

const dreamt = (report: DreamReport | null): ServerMessage => ({ type: "dreamt", data: { report } });

it("keeps what it dreamt of until somebody talks", () => {
  const report = { added: 2, merged: 0, conflicts: 0 };
  const awake = [report, null, { added: 0, merged: 0, conflicts: 0 }]
    .map(dreamt)
    .reduce(follow, QUIET);
  expect(awake.dream).toEqual(report);
  const turn = {
    id: "t",
    conversation_id: "c",
    position: 0,
    attempt: 1,
    status: "queued" as const,
    user_text: "早",
    reply_text: "",
    device: "",
    error: null,
    usage: null,
    pending: null,
    created_at: 0,
    finished_at: null,
  };
  expect(follow(awake, { type: "turn.status", data: { turn } }).dream).toBeNull();
});
