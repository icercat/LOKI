import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { audioOptions, useAudio } from "./audioOptions";
import * as store from "./store";
import { usePrivacy } from "./privacy";
import { followWake, retryWake, useWake } from "./wake";
import { beginTraining, cancelTraining, useWakeTraining } from "./wakeTraining";

const mocks = vi.hoisted(() => ({ status: vi.fn(), mic: vi.fn(), invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", async (original) => ({
  ...await original<typeof import("@tauri-apps/api/core")>(),
  invoke: mocks.invoke,
}));
vi.mock("./helpers", () => ({ lookAtHelper: mocks.status }));

let stop: () => void;
beforeEach(() => {
  mocks.invoke.mockResolvedValue(null);
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: mocks.mic } });
  useAudio.setState({ wake: false, local: false, wakeAliases: [], wakeFeedback: "voice", wakeReply: -1 });
  useWake.setState({ status: "", active: false });
  stop = followWake();
});
afterEach(() => {
  stop();
  store.useLoki.setState({ link: "offline", status: null });
  usePrivacy.setState({ paused: false, epoch: -1 });
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

it("checks the local helper before requesting mic access and gives an actionable error", async () => {
  mocks.status.mockResolvedValue({ offered: true, installed: false });
  audioOptions({ wake: true });
  await vi.waitFor(() => expect(useWake.getState().status).toContain("下載本機喚醒元件"));
  expect(useAudio.getState().wake).toBe(true);
  expect(mocks.status).toHaveBeenCalledWith("hearing");
  expect(mocks.mic).not.toHaveBeenCalled();
  expect(useWake.getState().status).toContain("下載本機喚醒元件");
  expect(useWake.getState().status).not.toContain("not downloaded");
  expect(useAudio.getState().local).toBe(false);
});

it("does not open the mic if the user cancels while checking the model", async () => {
  let finish = () => {};
  mocks.status.mockImplementationOnce(() => new Promise((resolve) => {
    finish = () => resolve({ offered: true, installed: true });
  }));
  audioOptions({ wake: true });
  audioOptions({ wake: false });
  finish();
  await Promise.resolve();
  expect(mocks.mic).not.toHaveBeenCalled();
  expect(useWake.getState().active).toBe(false);
});

it("only requests mic access when enabled, without changing the manual provider", async () => {
  mocks.status.mockResolvedValue({ offered: true, installed: true });
  mocks.mic.mockRejectedValueOnce(new DOMException("No permission", "NotAllowedError"));
  expect(mocks.mic).not.toHaveBeenCalled();
  audioOptions({ wake: true });
  await vi.waitFor(() => expect(useWake.getState().status).toContain("隱私權"));
  expect(mocks.mic).toHaveBeenCalledTimes(1);
  expect(useAudio.getState().local).toBe(false);
  expect(useAudio.getState().wake).toBe(true);
  expect(useWake.getState().active).toBe(false);
});

async function listening() {
  vi.useFakeTimers();
  const track = Object.assign(new EventTarget(), { stop: vi.fn() });
  mocks.mic.mockResolvedValue({ getTracks: () => [track], getAudioTracks: () => [track] });
  mocks.status.mockResolvedValue({ offered: true, installed: true });
  let level = 0;
  vi.stubGlobal("AudioContext", class {
    sampleRate = 16_000;
    state = "running";
    async resume() {}
    async close() {}
    createMediaStreamSource() { return { connect() {} }; }
    createAnalyser() {
      return { fftSize: 2048, getFloatTimeDomainData(samples: Float32Array) { samples.fill(level); } };
    }
  });
  audioOptions({ wake: true });
  await vi.advanceTimersByTimeAsync(0);
  expect(useWake.getState().active).toBe(true);
  const say = async () => {
    level = 0.15;
    await vi.advanceTimersByTimeAsync(400);
    level = 0;
    await vi.advanceTimersByTimeAsync(600);
  };
  const continuous = async () => {
    level = 0.15;
    await vi.advanceTimersByTimeAsync(11000);
    level = 0;
    await vi.advanceTimersByTimeAsync(600);
  };
  return { track, say, continuous };
}

it("stops standby immediately, drops stale matches and resumes only while wake is enabled", async () => {
  const { track, say } = await listening();
  let finish!: () => void;
  mocks.invoke.mockReturnValueOnce(new Promise(resolve => { finish = () => resolve("Hey Loki"); }));
  await say();
  usePrivacy.setState({ paused: true, epoch: 1 });
  expect(track.stop).toHaveBeenCalledOnce();
  expect(useWake.getState().active).toBe(false);
  expect(useAudio.getState().wake).toBe(true);
  retryWake();
  expect(mocks.mic).toHaveBeenCalledOnce();
  usePrivacy.setState({ paused: false, epoch: 2 });
  finish();
  await vi.advanceTimersByTimeAsync(0);
  expect(mocks.mic).toHaveBeenCalledTimes(2);
  expect(useWake.getState().active).toBe(true);
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "open_quick")).toBe(false);
  usePrivacy.setState({ paused: true, epoch: 3 });
  useAudio.setState({ wake: false });
  usePrivacy.setState({ paused: false, epoch: 4 });
  expect(mocks.status).toHaveBeenCalledTimes(2);
});

it("requests follow-up only once after the actual greeting ends, without forwarding standby audio", async () => {
  const { say } = await listening();
  const speak = vi.spyOn(store, "request").mockResolvedValue({
    type: "speech", data: { media_type: "audio/wav", audio: btoa("RIFF") },
  });
  store.useLoki.setState({ link: "online", status: { can_speak: true } as never });
  const sound = new EventTarget();
  vi.stubGlobal("Audio", class {
    addEventListener = sound.addEventListener.bind(sound);
    dispatchEvent = sound.dispatchEvent.bind(sound);
    async play() {}
    pause() {}
  });
  mocks.invoke.mockImplementation(async cmd => cmd === "local_transcript" ? "Hey Loki" : cmd === "open_quick" ? "opening-a" : null);
  await say();
  expect(speak).toHaveBeenCalledOnce();
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["local_transcript", "open_quick"]);
  expect(speak).toHaveBeenCalledWith({ type: "speech.get", data: { text: expect.any(String) } }, 70_000);
  sound.dispatchEvent(new Event("ended"));
  await vi.advanceTimersByTimeAsync(250);
  expect(mocks.invoke).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(100);
  expect(mocks.invoke).toHaveBeenLastCalledWith("finish_quick_wake", { id: "opening-a" });
  expect(mocks.invoke).toHaveBeenCalledTimes(3);
});

it("opens once per long repeated call, never for a single word in a long recording", async () => {
  const { continuous } = await listening();
  mocks.invoke.mockImplementation(async cmd => cmd === "local_transcript" ? "快樂KeyHello Key快樂Key" : null);
  await continuous();
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["local_transcript", "open_quick"]);
  mocks.invoke.mockResolvedValue("hey loki");
  await continuous();
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["local_transcript", "open_quick", "local_transcript"]);
});

it("requires a second weak call within four seconds, forgetting misses", async () => {
  const { say } = await listening();
  mocks.invoke.mockResolvedValue("快樂琪");
  await say();
  expect(useWake.getState().status).toContain("4 秒");
  await vi.advanceTimersByTimeAsync(4500);
  expect(useWake.getState().status).toContain("聆聽");
  await say();
  mocks.invoke.mockResolvedValueOnce("Hello Kitty");
  await say();
  await say();
  expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "open_quick")).toBe(false);
  await say();
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "open_quick")).toHaveLength(1);
});

it("keeps enrollment audio and stale transcriptions out of Quick", async () => {
  const { say } = await listening();
  let deliver = () => {};
  mocks.invoke.mockImplementationOnce(() => new Promise(resolve => { deliver = () => resolve("Hey Loki"); }));
  await say();
  beginTraining();
  deliver();
  await say();
  expect(useWakeTraining.getState().training).toBe(true);
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["local_transcript"]);
  cancelTraining();
  expect(useWakeTraining.getState().training).toBe(false);
});

it.each(["local_transcript", "open_quick"])("continues to wake twice after one failed %s", async (failure) => {
  const { track, say } = await listening();
  let failed = false;
  mocks.invoke.mockImplementation(async (cmd) => {
    if (!failed && cmd === failure) {
      failed = true;
      throw new Error("temporary failure");
    }
    return cmd === "local_transcript" ? "黑洛基" : null;
  });
  await say();
  expect(failed).toBe(true);
  expect(useAudio.getState().wake).toBe(true);
  expect(JSON.parse(localStorage.getItem("loki.device-audio")!).wake).toBe(true);
  expect(useWake.getState().status).toContain("再說一次");
  for (let i = 0; i < 2; i++) {
    await vi.advanceTimersByTimeAsync(3100);
    await say();
  }
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "local_transcript")).toHaveLength(3);
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "open_quick")).toHaveLength(failure === "open_quick" ? 3 : 2);
  expect(useWake.getState().active).toBe(true);
  expect(useWake.getState().status).not.toContain("失敗");
  expect(track.stop).not.toHaveBeenCalled();
  audioOptions({ wake: false });
  expect(track.stop).toHaveBeenCalledOnce();
  await say();
  expect(useWake.getState().active).toBe(false);
});

it("pauses on mic disconnect, retaining the preference until a manual retry", async () => {
  const { track } = await listening();
  track.dispatchEvent(new Event("ended"));
  expect(useWake.getState().active).toBe(false);
  expect(useWake.getState().status).toContain("離線");
  expect(useAudio.getState().wake).toBe(true);
  expect(track.stop).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(5000);
  expect(mocks.mic).toHaveBeenCalledTimes(1);
  retryWake();
  await vi.advanceTimersByTimeAsync(0);
  expect(mocks.mic).toHaveBeenCalledTimes(2);
  expect(useWake.getState().active).toBe(true);
});

it("sends only a fixed reply index to Quick and applies aliases without restarting the mic", async () => {
  const { say } = await listening();
  audioOptions({ wakeAliases: ["小奇"], wakeFeedback: "silent", wakeReply: 1 });
  mocks.invoke.mockImplementation(async cmd => cmd === "local_transcript" ? "嘿！小奇～" : null);
  await say();
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["local_transcript", "open_quick"]);
  expect(mocks.invoke).toHaveBeenCalledWith("open_quick", { wake: 1 });
  expect(useWake.getState().status).toContain("嗯？找我嗎？");
  expect(useWake.getState().status).not.toContain("小奇");
  expect(mocks.mic).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(3100);
  expect(useWake.getState().status).toContain("正在本機聆聽");
  audioOptions({ wakeAliases: [] });
  await say();
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "open_quick")).toHaveLength(1);
});

it("does nothing with a longer utterance or a command following the call", async () => {
  const { say } = await listening();
  mocks.invoke.mockResolvedValue("喂，洛奇！幫我打開檔案。");
  await say();
  expect(mocks.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(["local_transcript"]);
});

it("ignores an in-flight result after the user switches wake off", async () => {
  const { say } = await listening();
  let reply = () => {};
  mocks.invoke.mockImplementationOnce(() => new Promise((resolve) => { reply = () => resolve("嘿 Loki"); }));
  await say();
  expect(mocks.invoke).toHaveBeenCalledWith("local_transcript", expect.anything());
  audioOptions({ wake: false });
  reply();
  await vi.advanceTimersByTimeAsync(0);
  expect(mocks.invoke).not.toHaveBeenCalledWith("open_quick");
  expect(useAudio.getState().wake).toBe(false);
  expect(useWake.getState().status).toBe("");
});
