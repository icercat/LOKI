import { afterEach, expect, it, vi } from "vitest";
import { useAudio } from "./audioOptions";
import { followGameMic } from "./gameMic";
import { usePrivacy } from "./privacy";

const native = vi.hoisted(() => ({ listen: vi.fn(), invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: native.listen }));
vi.mock("@tauri-apps/api/core", async original => ({
  ...await original<typeof import("@tauri-apps/api/core")>(),
  invoke: native.invoke,
}));

let dispose: () => void;
afterEach(() => {
  dispose?.();
  usePrivacy.setState({ paused: false, epoch: -1 });
  useAudio.setState({ input: "" });
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("stops game audio, ignores old worklet events and resumes only for an active game", async () => {
  const track = { stop: vi.fn(), addEventListener: vi.fn() };
  const mic = vi.fn(async () => ({ getTracks: () => [track], getAudioTracks: () => [track] }));
  const ports: Array<{ onmessage?: (event: { data: number }) => void }> = [];
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: mic } });
  vi.stubGlobal("AudioContext", class {
    sampleRate = 16_000;
    currentTime = 1;
    state = "running";
    audioWorklet = { addModule: async () => {} };
    async resume() {}
    async close() {}
    createMediaStreamSource() { return { connect() {} }; }
  });
  vi.stubGlobal("AudioWorkletNode", class {
    port = {};
    constructor() { ports.push(this.port); }
    connect() {}
  });
  native.listen.mockResolvedValue(vi.fn());
  native.invoke.mockResolvedValue(null);
  dispose = followGameMic();
  const listening = native.listen.mock.calls[0]![1];
  listening({ payload: true });
  await vi.waitFor(() => expect(ports).toHaveLength(1));
  const late = ports[0]!.onmessage!;
  usePrivacy.setState({ paused: true, epoch: 1 });
  expect(track.stop).toHaveBeenCalledOnce();
  useAudio.setState({ input: "changed" });
  expect(mic).toHaveBeenCalledOnce();
  usePrivacy.setState({ paused: false, epoch: 2 });
  await vi.waitFor(() => expect(ports).toHaveLength(2));
  late({ data: 1 });
  expect(native.invoke).not.toHaveBeenCalled();
  ports[1]!.onmessage!({ data: 1 });
  expect(native.invoke).toHaveBeenCalledExactlyOnceWith("game_cue");
  usePrivacy.setState({ paused: true, epoch: 3 });
  listening({ payload: false });
  usePrivacy.setState({ paused: false, epoch: 4 });
  expect(mic).toHaveBeenCalledTimes(2);
});
