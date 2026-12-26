import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { useAudio } from "./audioOptions";

const asked = vi.hoisted(() => ({ request: vi.fn(), notify: vi.fn() }));
const ear = vi.hoisted(() => ({ status: vi.fn(), invoke: vi.fn() }));
vi.mock("../lib/platform", async (original) => ({
  ...await original<typeof import("../lib/platform")>(),
  helperStatus: ear.status,
}));
vi.mock("@tauri-apps/api/core", async (original) => ({
  ...await original<typeof import("@tauri-apps/api/core")>(),
  invoke: ear.invoke,
}));
vi.mock("./store", () => asked);
vi.mock("./speech", () => ({ stopReading: vi.fn() }));
vi.mock("../lib/wav", async (original) => ({
  ...(await original<typeof import("../lib/wav")>()),
  samplesOf: vi.fn(async () => new Float32Array(16_000)),
}));

import { RequestError } from "../lib/socket";
import { cancelListening, startListening, stopListening, useHearing } from "./hearing";

const track = { stop: vi.fn() };
const open = vi.fn();

class Recorder {
  state = "inactive";
  mimeType = "audio/webm";
  onstop?: () => void;
  start() {
    this.state = "recording";
  }
  stop() {
    this.state = "inactive";
    this.onstop?.();
  }
}

beforeEach(() => {
  vi.clearAllMocks();
  open.mockResolvedValue({ getTracks: () => [track] });
  asked.request.mockResolvedValue({ type: "transcript", data: { text: " 你好 " } });
  vi.stubGlobal("MediaRecorder", Recorder);
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: { getUserMedia: open },
  });
});
afterEach(() => {
  cancelListening();
  useAudio.setState({ local: false, wake: false });
  vi.unstubAllGlobals();
});

const isIdle = () => vi.waitFor(() => expect(useHearing.getState().phase).toBe("idle"));

it("hands over what was said after letting go, and closes the microphone", async () => {
  const deliver = vi.fn();
  await startListening(deliver);
  expect(useHearing.getState().phase).toBe("listening");
  stopListening();
  expect(track.stop).toHaveBeenCalled();
  await isIdle();
  expect(deliver).toHaveBeenCalledExactlyOnceWith("你好");
});

it("sends nothing when let go before the microphone opened", async () => {
  const deliver = vi.fn();
  const starting = startListening(deliver);
  stopListening();
  await starting;
  await isIdle();
  expect(track.stop).toHaveBeenCalled();
  expect(asked.request).not.toHaveBeenCalled();
  expect(asked.notify).toHaveBeenCalledWith(expect.stringContaining("還沒準備好"));
});

it("keeps the recording when stopped twice", async () => {
  const deliver = vi.fn();
  await startListening(deliver);
  stopListening();
  stopListening();
  await isIdle();
  expect(deliver).toHaveBeenCalledOnce();
});

it("throws a cancelled recording away", async () => {
  await startListening(vi.fn());
  cancelListening();
  await isIdle();
  expect(asked.request).not.toHaveBeenCalled();
});

it("never delivers words that were cancelled while being written", async () => {
  const deliver = vi.fn();
  let answer: (value: unknown) => void = () => undefined;
  asked.request.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  await startListening(deliver);
  stopListening();
  await vi.waitFor(() => expect(asked.request).toHaveBeenCalled());
  cancelListening();
  expect(useHearing.getState().phase).toBe("idle");
  answer({ type: "transcript", data: { text: "你好" } });
  await new Promise((resolve) => setTimeout(resolve));
  expect(deliver).not.toHaveBeenCalled();
});

it("says why it could not hear", async () => {
  asked.request.mockRejectedValue(new RequestError("hearing_failed", ""));
  await startListening(vi.fn());
  stopListening();
  await vi.waitFor(() => expect(asked.notify).toHaveBeenCalledWith(expect.stringContaining("聽寫服務")));
  await isIdle();
  open.mockRejectedValue(new DOMException("", "NotAllowedError"));
  await startListening(vi.fn());
  expect(asked.notify).toHaveBeenLastCalledWith(expect.stringContaining("隱私權設定"));
});

it("does not send a local recording to the server if dictation changes while holding the button", async () => {
  useAudio.setState({ local: true });
  ear.status.mockResolvedValue({ installed: true });
  ear.invoke.mockResolvedValue("本機");
  const deliver = vi.fn();
  await startListening(deliver);
  useAudio.setState({ local: false });
  stopListening();
  await isIdle();
  expect(asked.request).not.toHaveBeenCalled();
  expect(ear.invoke).toHaveBeenCalledWith("local_transcript", expect.anything());
  expect(deliver).toHaveBeenCalledWith("本機");
});

it("leaves manual dictation with the host when wake is enabled", async () => {
  useAudio.setState({ local: false, wake: true });
  await startListening(vi.fn());
  stopListening();
  await isIdle();
  expect(ear.status).not.toHaveBeenCalled();
  expect(asked.request).toHaveBeenCalledWith(expect.objectContaining({ type: "transcript.get" }), expect.anything());
});

it("doesn't open the mic or switch to cloud dictation when the local model is missing", async () => {
  useAudio.setState({ local: true });
  ear.status.mockResolvedValue({ installed: false });
  await startListening(vi.fn());
  expect(open).not.toHaveBeenCalled();
  expect(asked.request).not.toHaveBeenCalled();
  expect(asked.notify).toHaveBeenCalledWith(expect.stringContaining("請先下載本機"));
});
