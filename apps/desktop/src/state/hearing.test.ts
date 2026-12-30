import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { useAudio } from "./audioOptions";
import { usePrivacy } from "./privacy";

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
import { samplesOf } from "../lib/wav";
import { cancelListening, startListening, stopListening, useHearing, useReplay } from "./hearing";

const track = { stop: vi.fn() };
const open = vi.fn();
let recording: Recorder;

class Recorder {
  state = "inactive";
  mimeType = "audio/webm";
  clip = new Blob(["sample"]);
  ondataavailable?: (event: { data: Blob }) => void;
  onerror?: () => void;
  onstop?: () => void;
  start() {
    recording = this;
    this.state = "recording";
  }
  stop() {
    this.state = "inactive";
    this.ondataavailable?.({ data: this.clip });
    this.onstop?.();
  }
}

beforeEach(() => {
  vi.clearAllMocks();
  open.mockResolvedValue({ getTracks: () => [track] });
  ear.status.mockResolvedValue({ offered: true, installed: true });
  ear.invoke.mockResolvedValue("本機");
  asked.request.mockResolvedValue({ type: "transcript", data: { text: " 你好 " } });
  vi.stubGlobal("MediaRecorder", Recorder);
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: open } });
});
afterEach(() => {
  cancelListening();
  usePrivacy.setState({ paused: false, epoch: -1 });
  useAudio.setState({ local: false, wake: false, replay: false });
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const isIdle = () => vi.waitFor(() => expect(useHearing.getState().phase).toBe("idle"));

async function autoMic() {
  vi.useFakeTimers();
  let level = 0;
  vi.stubGlobal("AudioContext", class {
    async close() {}
    createAnalyser() {
      return { fftSize: 2048, getFloatTimeDomainData(buffer: Float32Array) { buffer.fill(level); } };
    }
    createMediaStreamSource() { return { connect() {} }; }
  });
  const deliver = vi.fn();
  await startListening(deliver, "wake");
  expect(useHearing.getState()).toMatchObject({ phase: "listening", automatic: true });
  return { deliver, input: async (power: number, ms: number) => {
    level = power;
    await vi.advanceTimersByTimeAsync(ms);
  } };
}

it.each([false, true])("stops after a pause, clips silence and always uses the host (legacy local=%s)", async local => {
  useAudio.setState({ local, replay: true });
  const { deliver, input } = await autoMic();
  const clip = new Float32Array(16_000 * 3);
  clip.fill(0.2, 16_000, 24_000);
  vi.mocked(samplesOf).mockResolvedValueOnce(clip);
  await input(0, 1000);
  await input(0.2, 500);
  await input(0, 1150);
  expect(deliver).not.toHaveBeenCalled();
  await input(0, 50);
  expect(deliver).toHaveBeenCalledExactlyOnceWith("你好");
  expect(asked.request).toHaveBeenCalledExactlyOnceWith({
    type: "transcript.get", data: { audio: expect.any(String), media_type: "audio/wav" },
  }, 70_000);
  expect(ear.invoke).not.toHaveBeenCalled();
  const encoded = asked.request.mock.calls[0]![0].data.audio;
  expect(atob(encoded).length).toBe(44 + 16_000 * 2);
  expect(useReplay.getState().clip).toBeNull();
  expect(useHearing.getState()).toMatchObject({ phase: "idle", automatic: false });
  await input(0.2, 7000);
  expect(deliver).toHaveBeenCalledOnce();
});

it("drops silence, a short click and cancelled follow-ups before any transcription", async () => {
  const { deliver, input } = await autoMic();
  await input(0.15, 50);
  await input(0, 5950);
  expect(useHearing.getState().phase).toBe("idle");
  expect(samplesOf).not.toHaveBeenCalled();
  expect(track.stop).toHaveBeenCalledOnce();
  await startListening(deliver, "wake");
  await input(0.2, 400);
  cancelListening();
  await input(0, 1300);
  expect(ear.invoke).not.toHaveBeenCalled();
  expect(asked.request).not.toHaveBeenCalled();
  expect(deliver).not.toHaveBeenCalled();
});

it("checks decoded audio before sending even if the input meter had activity", async () => {
  const { deliver, input } = await autoMic();
  await input(0.2, 500);
  await input(0, 1200);
  expect(samplesOf).toHaveBeenCalledOnce();
  expect(asked.request).not.toHaveBeenCalled();
  expect(deliver).not.toHaveBeenCalled();
});

it("hands off only a capped mono PCM16 WAV in direct mode, without ASR or replay", async () => {
  const deliver = vi.fn();
  useAudio.setState({ replay: true });
  vi.mocked(samplesOf).mockResolvedValueOnce(new Float32Array(61 * 16000).fill(0.1));
  await startListening(deliver, "manual", true);
  stopListening();
  await isIdle();
  expect(asked.request).not.toHaveBeenCalled();
  expect(useReplay.getState().clip).toBeNull();
  expect(deliver).toHaveBeenCalledExactlyOnceWith("", expect.objectContaining({ wake: false }));
  const wav = atob(deliver.mock.calls[0]![1].audio);
  expect(wav.length).toBe(44 + 16000 * 60 * 2);
  expect(wav.slice(0, 4)).toBe("RIFF");
  const header = new DataView(Uint8Array.from(wav.slice(0, 44), c => c.charCodeAt(0)).buffer);
  expect(header.getUint16(22, true)).toBe(1);
  expect(header.getUint32(24, true)).toBe(16000);
  expect(header.getUint16(34, true)).toBe(16);
});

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

it("releases the microphone synchronously and ignores a delayed recorder stop across a privacy pause", async () => {
  const deliver = vi.fn();
  await startListening(deliver);
  const lateStop = recording.onstop;
  recording.stop = vi.fn();
  usePrivacy.setState({ paused: true, epoch: 1 });
  expect(track.stop).toHaveBeenCalledOnce();
  expect(useHearing.getState().phase).toBe("idle");
  await startListening(deliver);
  await startListening(deliver, "wake");
  expect(open).toHaveBeenCalledOnce();
  usePrivacy.setState({ paused: false, epoch: 2 });
  await startListening(deliver);
  lateStop?.();
  expect(useHearing.getState().phase).toBe("listening");
  expect(samplesOf).not.toHaveBeenCalled();
  expect(deliver).not.toHaveBeenCalled();
});

it("closes a stream granted after pause and resume without starting the recorder", async () => {
  let grant!: () => void;
  open.mockReturnValueOnce(new Promise(resolve => {
    grant = () => resolve({ getTracks: () => [track] });
  }));
  const starting = startListening(vi.fn());
  usePrivacy.setState({ paused: true, epoch: 1 });
  usePrivacy.setState({ paused: false, epoch: 2 });
  grant();
  await starting;
  expect(track.stop).toHaveBeenCalledOnce();
  expect(useHearing.getState().phase).toBe("idle");
  expect(asked.request).not.toHaveBeenCalled();
});

it("drops audio awaiting decoding and never uploads it after resume", async () => {
  let finish!: (samples: Float32Array) => void;
  vi.mocked(samplesOf).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await startListening(vi.fn());
  stopListening();
  usePrivacy.setState({ paused: true, epoch: 1 });
  usePrivacy.setState({ paused: false, epoch: 2 });
  finish(new Float32Array(16_000));
  await Promise.resolve();
  expect(asked.request).not.toHaveBeenCalled();
  expect(ear.invoke).not.toHaveBeenCalled();
  expect(useHearing.getState().phase).toBe("idle");
});

it("clears replay and discards an in-flight transcript even after resume", async () => {
  const deliver = vi.fn();
  let finish!: () => void;
  asked.request.mockReturnValueOnce(new Promise(resolve => {
    finish = () => resolve({ type: "transcript", data: { text: "old" } });
  }));
  useAudio.setState({ replay: true });
  await startListening(deliver);
  stopListening();
  await vi.waitFor(() => expect(asked.request).toHaveBeenCalledOnce());
  expect(useReplay.getState().clip).toBeTruthy();
  usePrivacy.setState({ paused: true, epoch: 1 });
  expect(useReplay.getState().clip).toBeNull();
  usePrivacy.setState({ paused: false, epoch: 2 });
  finish();
  await new Promise(resolve => setTimeout(resolve, 0));
  expect(deliver).not.toHaveBeenCalled();
  expect(useReplay.getState().text).toBe("");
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

it("leaves manual dictation with the host when wake is enabled", async () => {
  useAudio.setState({ local: false, wake: true });
  await startListening(vi.fn());
  stopListening();
  await isIdle();
  expect(ear.status).not.toHaveBeenCalled();
  expect(asked.request).toHaveBeenCalledWith(expect.objectContaining({ type: "transcript.get" }), expect.anything());
});

it.each([
  ["OverconstrainedError", "找不到指定的麥克風，請重新選擇錄音裝置"],
  ["NotReadableError", "無法開啟麥克風，請檢查裝置是否被占用"],
])("reports %s as a microphone error", async (name, message) => {
  open.mockRejectedValueOnce(new DOMException("private device name", name));
  await startListening(vi.fn());
  expect(asked.notify).toHaveBeenCalledExactlyOnceWith(message);
  expect(useHearing.getState().phase).toBe("idle");
});

it("discards partial data after a recorder error even when stop follows", async () => {
  await startListening(vi.fn());
  recording.onerror?.();
  recording.stop();
  await isIdle();
  expect(track.stop).toHaveBeenCalledOnce();
  expect(asked.notify).toHaveBeenCalledExactlyOnceWith("錄音失敗，請檢查麥克風後再試");
  expect(samplesOf).not.toHaveBeenCalled();
  expect(asked.request).not.toHaveBeenCalled();
});

it("reports a decoding failure as an input error, before transcription", async () => {
  useAudio.setState({ local: true });
  vi.mocked(samplesOf).mockRejectedValueOnce(new Error("private decoder details"));
  await startListening(vi.fn());
  stopListening();
  await isIdle();
  expect(asked.notify).toHaveBeenCalledExactlyOnceWith("無法解碼錄音，請重新錄音");
  expect(ear.invoke).not.toHaveBeenCalled();
  expect(asked.request).not.toHaveBeenCalled();
});

it("treats empty and short clips as no speech without attempting transcription", async () => {
  useAudio.setState({ local: true });
  const deliver = vi.fn();
  await startListening(deliver);
  recording.clip = new Blob();
  stopListening();
  await isIdle();
  expect(samplesOf).not.toHaveBeenCalled();
  vi.mocked(samplesOf).mockResolvedValueOnce(new Float32Array(4_799));
  await startListening(deliver);
  stopListening();
  await isIdle();
  expect(asked.notify.mock.calls).toEqual([["沒有聽到說話的聲音"], ["沒有聽到說話的聲音"]]);
  expect(ear.invoke).not.toHaveBeenCalled();
  expect(asked.request).not.toHaveBeenCalled();
  expect(deliver).not.toHaveBeenCalled();
});

it.each([
  ["no_hearing", "主機未啟用聽寫"],
  ["timeout", "聽寫服務回應逾時"],
  ["hearing_failed", "主機聽寫服務沒有回應"],
])("reports %s without leaking provider errors or trying local dictation", async (code, message) => {
  useAudio.setState({ local: true });
  asked.request.mockRejectedValueOnce(new RequestError(code, "private details"));
  await startListening(vi.fn());
  stopListening();
  await isIdle();
  expect(asked.notify).toHaveBeenCalledExactlyOnceWith(expect.stringContaining(message));
  expect(asked.notify.mock.calls[0]![0]).not.toContain("private");
  expect(ear.invoke).not.toHaveBeenCalled();
  expect(ear.status).not.toHaveBeenCalled();
});
