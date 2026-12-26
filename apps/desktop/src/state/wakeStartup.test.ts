import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { audioOptions, useAudio } from "./audioOptions";
import { followWake, retryWake, useWake } from "./wake";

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
  useAudio.setState({ wake: false, local: false });
  useWake.setState({ status: "", active: false });
  stop = followWake();
});
afterEach(() => {
  stop();
  vi.useRealTimers();
  vi.unstubAllGlobals();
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
  return { track, say };
}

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
