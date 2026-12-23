import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { TurnView } from "../protocol/TurnView";
import { useLoki } from "./store";

const request = vi.hoisted(() => vi.fn());
vi.mock("./store", async (original) => ({
  ...(await original<typeof import("./store")>()),
  request,
}));
const { setAutomatic, useSpeech, stopReading, readTurn } = await import("./speech");

const turn = (id: string, reply_text: string, status: TurnView["status"]): TurnView => ({
  id,
  conversation_id: "c",
  position: 0,
  attempt: 1,
  status,
  user_text: "",
  reply_text,
  device: "mac",
  error: null,
  usage: null,
  pending: null,
  created_at: 0,
  finished_at: null,
});
const show = (...turns: TurnView[]) => useLoki.setState({ turns });
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  request.mockReset();
  useLoki.setState({
    turns: [],
    status: { can_speak: true } as never,
    welcome: { device_name: "mac" } as never,
  });
  setAutomatic(true);
});
afterEach(stopReading);

it("asks once per reply even when the voice does not answer", async () => {
  request.mockRejectedValue(new Error("down"));
  show(turn("a", "第一句。第", "streaming"));
  await settle();
  expect(request).toHaveBeenCalledTimes(1);
  expect(useSpeech.getState().turnId).toBeNull();
  show(turn("a", "第一句。第二句。", "streaming"));
  await settle();
  expect(request).toHaveBeenCalledTimes(1);
});

it("leaves a reply picked by hand alone, until a new question", async () => {
  request.mockReturnValue(new Promise(() => undefined));
  const old = turn("old", "以前說的。", "completed");
  show(old, turn("b", "新的。", "streaming"));
  readTurn(old);
  show(old, turn("b", "新的。還有。", "streaming"));
  expect(useSpeech.getState().turnId).toBe("old");
  show(old, turn("b", "新的。還有。", "completed"), turn("c", "", "queued"));
  expect(useSpeech.getState().turnId).toBeNull();
});
