import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { TurnView } from "../protocol/TurnView";
import { useLoki } from "./store";

const local = vi.hoisted(() => vi.fn());
vi.mock("../lib/platform", async (original) => ({
  ...(await original<typeof import("../lib/platform")>()),
  isDesktop: true,
  speakLocal: local,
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
  local.mockReset();
  useLoki.setState({
    turns: [],
    status: { can_speak: false } as never,
    welcome: { device_name: "mac" } as never,
  });
  useSpeech.setState({ canSpeak: true });
  setAutomatic(true);
});
afterEach(stopReading);

it("asks once per reply even when the voice does not answer", async () => {
  local.mockRejectedValue(new Error("down"));
  show(turn("a", "第一句。第", "streaming"));
  await settle();
  expect(local).toHaveBeenCalledTimes(1);
  expect(useSpeech.getState().turnId).toBeNull();
  show(turn("a", "第一句。第二句。", "streaming"));
  await settle();
  expect(local).toHaveBeenCalledTimes(1);
});

it("leaves a reply picked by hand alone, until a new question", async () => {
  local.mockReturnValue(new Promise(() => undefined));
  const old = turn("old", "以前說的。", "completed");
  show(old, turn("b", "新的。", "streaming"));
  readTurn(old);
  show(old, turn("b", "新的。還有。", "streaming"));
  expect(useSpeech.getState().turnId).toBe("old");
  show(old, turn("b", "新的。還有。", "completed"), turn("c", "", "queued"));
  expect(useSpeech.getState().turnId).toBeNull();
});


it("reads on the client even when the server has no voice", async () => {
  local.mockReturnValue(new Promise(() => undefined));
  show(turn("local", "第一句。接著", "streaming"));
  await settle();
  expect(local).toHaveBeenCalledWith("第一句。");
});

it("does not use a remote speaker when local reading is disabled", async () => {
  useSpeech.setState({ canSpeak: false });
  useLoki.setState({ status: { can_speak: true } as never });
  show(turn("disabled", "第一句。接著", "streaming"));
  await settle();
  expect(local).not.toHaveBeenCalled();
});
