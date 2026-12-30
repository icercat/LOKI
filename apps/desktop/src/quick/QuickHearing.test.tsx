import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useAudio } from "../state/audioOptions";
import { useHearing } from "../state/hearing";
import { usePrivacy } from "../state/privacy";
import { useLoki } from "../state/store";
import * as store from "../state/store";
import { Quick } from "./Quick";
import { sendQuick } from "./session";

vi.mock("./session", () => ({
  followHost: async () => {}, resumeQuick: async () => {}, sendQuick: vi.fn(async () => true),
}));
vi.mock("../ui/Sprite", () => ({ Sprite: () => null }));
vi.mock("../lib/platform", async original => ({
  ...await original<typeof import("../lib/platform")>(), isDesktop: true,
}));
vi.mock("../lib/wav", async original => ({
  ...await original<typeof import("../lib/wav")>(), samplesOf: async () => new Float32Array(16000).fill(0.1),
}));

const stop = vi.fn();
const mic = vi.fn(async () => ({ getTracks: () => [{ stop }] }));
const local = vi.fn(() => "早安");
let authorized = false;
let volume = 0;
const advance = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const signal = (name: string, value?: boolean) => act(async () => { await emit(name, value); });
const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "訊息" });

beforeEach(async () => {
  vi.useFakeTimers();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: mic } });
  vi.stubGlobal("AudioContext", class {
    async close() {}
    createAnalyser() {
      return { fftSize: 2048, getFloatTimeDomainData(samples: Float32Array) { samples.fill(volume); } };
    }
    createMediaStreamSource() { return { connect() {} }; }
  });
  vi.stubGlobal("MediaRecorder", class {
    state = "inactive";
    mimeType = "audio/webm";
    ondataavailable?: (event: {data: Blob}) => void;
    onstop?: () => void;
    start() { this.state = "recording"; }
    stop() {
      this.state = "inactive";
      this.ondataavailable?.({ data: new Blob(["synthetic"]) });
      this.onstop?.();
    }
  });
  authorized = false;
  volume = 0;
  vi.spyOn(store, "request").mockResolvedValue({ type: "transcript", data: { text: "早安" } });
  useLoki.setState({ link: "online", status: { can_hear: true } as never, notice: null });
  useAudio.setState({ local: true, wake: true });
  mockIPC(command => {
    if (command === "get_quick_wake") return 0;
    if (command === "claim_quick_listen") {
      const canStart = authorized;
      authorized = false;
      return canStart;
    }
    if (command === "helper_status") return { installed: true };
    if (command === "local_transcript") return local();
  }, { shouldMockEvents: true });
  render(<StrictMode><Quick /></StrictMode>);
  await advance(0);
});

afterEach(async () => {
  cleanup();
  usePrivacy.setState({ paused: false, epoch: -1 });
  await Promise.resolve();
  clearMocks();
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("rechecks a cold opening once the first native privacy snapshot permits recording", async () => {
  cleanup();
  await advance(0);
  usePrivacy.setState({ paused: true, epoch: -1 });
  authorized = true;
  render(<StrictMode><Quick /></StrictMode>);
  await advance(0);
  await signal("quick-shown");
  await signal("quick-listen-ready");
  expect(mic).not.toHaveBeenCalled();
  expect(authorized).toBe(true);
  act(() => usePrivacy.setState({ paused: false, epoch: 0 }));
  await advance(0);
  expect(mic).toHaveBeenCalledOnce();
  expect(useHearing.getState().automatic).toBe(true);
});

it("requires a fresh opening after a real pause and ignores shortcut presses while paused", async () => {
  act(() => usePrivacy.setState({ paused: true, epoch: 1 }));
  authorized = true;
  await signal("quick-shown");
  await signal("quick-talk", true);
  await signal("quick-listen-ready");
  act(() => usePrivacy.setState({ paused: false, epoch: 2 }));
  await signal("quick-listen-ready");
  expect(mic).not.toHaveBeenCalled();
  await signal("quick-shown");
  await signal("quick-listen-ready");
  expect(mic).toHaveBeenCalledOnce();
  await signal("quick-talk", false);
  expect(useHearing.getState().phase).toBe("listening");
  act(() => usePrivacy.setState({ paused: true, epoch: 3 }));
  expect(stop).toHaveBeenCalledOnce();
  expect(local).not.toHaveBeenCalled();
  expect(store.request).not.toHaveBeenCalled();
  expect(sendQuick).not.toHaveBeenCalled();
});

it("uses a fresh acknowledgement once and finishes the follow-up with host dictation", async () => {
  await signal("quick-shown");
  await signal("quick-listen-ready");
  expect(mic).not.toHaveBeenCalled();
  authorized = true;
  await signal("quick-listen-ready");
  await signal("quick-listen-ready");
  expect(mic).toHaveBeenCalledOnce();
  expect(screen.getByText(/正在聽，停頓後送出/)).toBeTruthy();
  volume = 0.1;
  await advance(400);
  volume = 0;
  await advance(1200);
  expect(stop).toHaveBeenCalledOnce();
  expect(local).not.toHaveBeenCalled();
  expect(store.request).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ type: "transcript.get" }), 70_000);
  expect(sendQuick).toHaveBeenCalledExactlyOnceWith("早安");
  expect(useHearing.getState().phase).toBe("idle");
});

it("keeps a pre-existing draft, and a manual shortcut still waits for key-up", async () => {
  fireEvent.change(field(), { target: { value: "草稿" } });
  await signal("quick-shown");
  authorized = true;
  await signal("quick-listen-ready");
  volume = 0.1;
  await advance(300);
  volume = 0;
  await advance(1200);
  expect(field().value).toBe("草稿 早安");
  await signal("quick-talk", true);
  await advance(6500);
  expect(useHearing.getState()).toMatchObject({ phase: "listening", automatic: false });
  await signal("quick-talk", false);
  expect(field().value).toBe("草稿 早安 早安");
  expect(sendQuick).not.toHaveBeenCalled();
});

it("sends fresh wake audio without the draft, then a manual clip with the draft, without ASR", async () => {
  act(() => useLoki.setState({ status: { model: "Qwen/Qwen2.5-Omni-3B", can_hear: false } as never }));
  await advance(0);
  fireEvent.change(field(), { target: { value: "草稿" } });
  await signal("quick-shown");
  authorized = true;
  await signal("quick-listen-ready");
  volume = 0.1;
  await advance(400);
  volume = 0;
  await advance(1200);
  expect(sendQuick).toHaveBeenCalledExactlyOnceWith("", expect.objectContaining({ wake: true, audio: expect.stringMatching(/^UklG/) }));
  expect(field().value).toBe("草稿");
  await signal("quick-talk", true);
  await signal("quick-talk", false);
  expect(sendQuick).toHaveBeenLastCalledWith("草稿", expect.objectContaining({ wake: false, audio: expect.stringMatching(/^UklG/) }));
  expect(store.request).not.toHaveBeenCalled();
  expect(field().value).toBe("");
});

it("does not open a microphone for missing host ASR even with an old local preference", async () => {
  act(() => useLoki.setState({ status: { can_hear: false } as never }));
  await advance(0);
  authorized = true;
  await signal("quick-listen-ready");
  await signal("quick-talk", true);
  expect(mic).not.toHaveBeenCalled();
  expect(store.request).not.toHaveBeenCalled();
});

it.each(["blur", "quick-hidden", "quick-listen-disabled", "Escape"])("cancels on %s before sending audio", async event => {
  authorized = true;
  await signal("quick-listen-ready");
  expect(mic).toHaveBeenCalledOnce();
  if (event === "blur") fireEvent(window, new Event("blur"));
  else if (event === "Escape") fireEvent.keyDown(window, { key: "Escape" });
  else await signal(event);
  await advance(7000);
  expect(stop).toHaveBeenCalledOnce();
  expect(local).not.toHaveBeenCalled();
  expect(sendQuick).not.toHaveBeenCalled();
});
