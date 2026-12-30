import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { OMNI_MODEL, useAudio, useSpeech } from "./audioOptions";
import { useDiagnostics } from "./diagnostics";
import { usePrivacy } from "./privacy";
import { setAutomatic, stopReading } from "./speech";
import { connect, sendMessage, useLoki } from "./store";
import type { ClientMessage } from "../protocol/ClientMessage";
import type { TurnView } from "../protocol/TurnView";

vi.mock("./promptSync", () => ({ syncPrompts: async () => {} }));

const sent: ClientMessage[] = [];
const play = vi.fn(async () => {});
let expired = false;
class Socket {
  static OPEN = 1;
  readyState = 1;
  close() {}
  onmessage?: (event: { data: string }) => void;
  send(payload: string) {
    const request = JSON.parse(payload);
    sent.push(request);
    const reply = (type: string, data: unknown) => this.onmessage?.({
      data: JSON.stringify({ type, data, request_id: request.request_id, v: 1 }),
    });
    switch (request.type) {
      case "omni.start":
      case "turn.start":
        return reply("turn.status", { turn: useLoki.getState().turns.at(-1) });
      case "speech.translate": return reply("speech.translated", { text: "日本語。" });
      case "omni.audio":
        if (expired) return reply("error", { code: "omni_audio_missing", message: "" });
        return reply("speech", { audio: "UklGRg==", media_type: "audio/wav" });
      case "omni.japanese": return reply("speech", { audio: "UklGRg==", media_type: "audio/wav" });
      default: return reply("error", { code: "unexpected", message: "" });
    }
  }
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", Socket);
  vi.stubGlobal("Audio", class extends EventTarget {
    pause() {}
    play = play;
  });
  vi.stubGlobal("URL", { createObjectURL: () => "blob:test", revokeObjectURL: vi.fn() });
  connect({ mode: "remote", token: "", url: "ws://example.invalid", device_name: "client", error: null });
  useLoki.setState({
    openId: "thread", link: "online", notice: null,
    status: { model: OMNI_MODEL, can_speak: false, can_hear: false } as never,
    welcome: { device_name: "client" } as never,
  });
  useAudio.setState({ language: "zh", omniDirect: true });
  usePrivacy.setState({ paused: false, epoch: 1 });
  setAutomatic(true);
  sent.length = 0;
  expired = false;
  play.mockClear();
});

afterEach(() => {
  stopReading();
  vi.clearAllTimers();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function update(status: TurnView["status"], id?: string) {
  const turn = useLoki.getState().turns.at(-1)!;
  useLoki.setState({ turns: [{ ...turn, id: id ?? turn.id, status, reply_text: "中文。" }] });
}
const types = () => sent.map(message => message.type);

it("enables native speech on a fresh Omni profile and respects a later opt-out", () => {
  localStorage.removeItem("loki.read-aloud");
  useLoki.setState({ status: { model: OMNI_MODEL } as never });
  expect(useSpeech.getState().automatic).toBe(true);
  setAutomatic(false);
  useLoki.setState({ status: { model: OMNI_MODEL } as never });
  expect(useSpeech.getState().automatic).toBe(false);
});

it("requests the completed same-pass voice once and only for the submitting window", async () => {
  await sendMessage("文字", { audio: "UklGRg==", image: "iVBORw==" });
  const id = useLoki.getState().turns[0]!.id;
  expect(sent[0]).toMatchObject({ type: "omni.start", data: {
    turn_id: id, conversation_id: "thread", text: "文字", audio: "UklGRg==", image: "iVBORw==", speak: true,
  } });
  update("streaming");
  await vi.advanceTimersByTimeAsync(0);
  expect(types()).toEqual(["omni.start"]);
  update("completed");
  update("completed");
  await vi.advanceTimersByTimeAsync(0);
  expect(sent[1]).toMatchObject({ type: "omni.audio", data: { turn_id: id } });
  expect(play).toHaveBeenCalledOnce();
  update("streaming", "other");
  update("completed");
  await vi.advanceTimersByTimeAsync(0);
  expect(types()).toEqual(["omni.start", "omni.audio"]);
  expect(JSON.stringify(useDiagnostics.getState())).not.toMatch(/UklGRg|iVBORw/);
});

it("keeps Chinese captions and submits only translated text to the original Japanese voice", async () => {
  useAudio.setState({ language: "ja" });
  await sendMessage("", { audio: "UklGRg==" });
  expect(sent[0]).toMatchObject({ data: { speak: false, text: "🎙️ 語音訊息" } });
  update("completed");
  await vi.advanceTimersByTimeAsync(0);
  expect(types()).toEqual(["omni.start", "speech.translate", "omni.japanese"]);
  expect(sent[2]).toMatchObject({ type: "omni.japanese", data: { text: "日本語。" } });
  expect(useLoki.getState().turns[0]?.reply_text).toBe("中文。");
});

it("does not synthesize a replacement for expired audio", async () => {
  expired = true;
  await sendMessage("文字");
  update("completed");
  await vi.advanceTimersByTimeAsync(0);
  expect(types()).toEqual(["omni.start", "omni.audio"]);
  expect(useLoki.getState().notice).toContain("過期");
  expect(play).not.toHaveBeenCalled();
});

it("keeps ordinary text turns when direct input is disabled", async () => {
  useAudio.setState({ omniDirect: false });
  expect(await sendMessage("文字")).toBe(true);
  expect(await sendMessage("", { audio: "UklGRg==" })).toBe(false);
  expect(types()).toEqual(["turn.start"]);
});

it("rejects a changed host, a privacy pause or a cancelled clip before it goes on the wire", async () => {
  const media = { audio: "UklGRg==" };
  const pending = sendMessage("", media);
  usePrivacy.setState({ paused: true, epoch: 2 });
  usePrivacy.setState({ paused: false, epoch: 3 });
  expect(await pending).toBe(false);
  expect(await sendMessage("", { ...media, isCurrent: () => false })).toBe(false);
  useLoki.setState({ status: { model: OMNI_MODEL + "-other" } as never });
  expect(await sendMessage("", media)).toBe(false);
  expect(sent).toEqual([]);
});

it("fits 60 seconds plus 2 MiB, rejects oversized UTF-8 envelopes and honors silent replies", async () => {
  setAutomatic(false);
  const media = { audio: "A".repeat(4 * Math.ceil((16000 * 60 * 2 + 44) / 3)), image: "A".repeat(2796203) + "=" };
  expect(await sendMessage("文字", media)).toBe(true);
  expect(sent[0]).toMatchObject({ type: "omni.start", data: { speak: false } });
  update("completed");
  expect(await sendMessage("字".repeat(400000), media)).toBe(false);
  expect(useLoki.getState().notice).toContain("6 MiB");
  expect(types()).toEqual(["omni.start"]);
});
