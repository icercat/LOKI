import { beforeEach, expect, it, vi } from "vitest";
import type { Look } from "../lib/platform";
import { RemarkArchive } from "./remarks";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const request = vi.fn();
const notify = vi.fn();
const item = { id: "remark-11", text: "漂亮的一球！" };
const look = { debug: { manual: false }, outcome: { kind: "said", text: item.text }, picture: "never-upload-again" } as Look;
let connected = true;
let archive: RemarkArchive;
beforeEach(() => {
  vi.resetAllMocks();
  connected = true;
  archive = new RemarkArchive("one", request, () => connected, notify);
  invoke.mockImplementation(async (method) => {
    if (method === "pending_remarks") return [item];
    if (method === "remark_threads") return ["remarks-1", "remarks-2"];
  });
  request.mockResolvedValue({ type: "turn.status", data: { turn: { id: item.id, conversation_id: "remarks-1", reply_text: item.text } } });
});

it("archives only spoken auto remarks, in a separate thread, without sending the picture", async () => {
  await archive.observed({ ...look, debug: { ...look.debug!, manual: true } });
  await archive.observed({ ...look, outcome: { kind: "quiet" } });
  await archive.observed({ ...look, outcome: { kind: "unchanged" } });
  expect(request).not.toHaveBeenCalled();
  await archive.observed(look);
  expect(request).toHaveBeenCalledExactlyOnceWith({ type: "conversation.remark", data: { turn_id: item.id, text: item.text } });
  expect(invoke).toHaveBeenCalledWith("bind_remark", { host: "one", thread: "remarks-1", id: item.id });
});

it("does not upload a caption while feedback can reject it", async () => {
  await archive.observed({ ...look, feedback_id: "review" });
  expect(invoke).not.toHaveBeenCalled();
  expect(request).not.toHaveBeenCalled();
  await archive.ready(null);
  expect(request).toHaveBeenCalledExactlyOnceWith({ type: "conversation.remark", data: { turn_id: item.id, text: item.text } });
  connected = false;
  await archive.ready(null);
  expect(request).toHaveBeenCalledTimes(1);
});

it("keeps the photo on failure and retries the same id after reconnecting", async () => {
  request.mockRejectedValueOnce(new Error("offline"));
  await archive.observed(look);
  expect(invoke).not.toHaveBeenCalledWith("bind_remark", expect.anything());
  expect(notify).toHaveBeenCalledOnce();
  await archive.observed(look);
  expect(request.mock.calls[0]).toEqual(request.mock.calls[1]);
  expect(invoke).toHaveBeenCalledWith("bind_remark", expect.anything());
});

it("does not deliver to a different host or infer deletion from a dropped link", async () => {
  connected = false;
  await archive.observed(look);
  await archive.received({ type: "conversation.list", data: { items: [] } });
  expect(request).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalledWith("forget_remarks", expect.anything());
});

it("removes photos only for the deleted thread, including a deletion missed while offline", async () => {
  await archive.received({ type: "conversation.removed", data: { id: "ordinary" } });
  expect(invoke).not.toHaveBeenCalled();
  await archive.received({ type: "conversation.list", data: { items: [{ id: "remarks-1", title: "主動搭話", created_at: 1, updated_at: 2 }] } });
  expect(invoke).toHaveBeenCalledWith("forget_remarks", { host: "one", thread: "remarks-2" });
  expect(invoke).not.toHaveBeenCalledWith("forget_remarks", { host: "one", thread: "remarks-1" });
  await archive.received({ type: "conversation.removed", data: { id: "remarks-1" } });
  expect(invoke).toHaveBeenCalledWith("forget_remarks", { host: "one", thread: "remarks-1" });
});
