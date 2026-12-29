import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useTheme } from "../lib/theme";
import type { TurnStatus } from "../protocol/TurnStatus";
import { QUIET } from "./activity";
import { useObsPose } from "./Obs";
import { usePose } from "./usePose";

const { character } = useTheme.getState();
afterEach(() => {
  cleanup();
  useTheme.setState({ character });
  clearMocks();
  vi.unstubAllGlobals();
});

it("keeps desktop and OBS on the active tool through leftover speech, then releases it", () => {
  const sent: unknown[] = [];
  mockIPC((command, data) => {
    if (command === "obs_pose") sent.push(data);
  });
  const channels = new Map<string, (data: unknown) => void>();
  vi.stubGlobal("BroadcastChannel", class {
    onmessage?: (event: { data: unknown }) => void;
    constructor(name: string) {
      channels.set(name, (data) => this.onmessage?.({ data }));
    }
    close() {}
  });
  const source = { path: "loki.lua" };
  const move = { row: 1, frames: 4, fps: 4, loop: true };
  const actions = { idle: move, talking: move, working: move, asking: move };
  useTheme.setState({ character: { ...character, actions: { ...actions, tool: move } } });
  const { result, rerender } = renderHook((status: TurnStatus) => {
    const turn = {
      id: "t", conversation_id: "c", position: 0, attempt: 1, status,
      user_text: "private", reply_text: "private", pending: null, error: null,
      device: "", usage: null, created_at: 0, finished_at: null,
    };
    const pose = usePose({ ...QUIET, turn });
    useObsPose(pose.action, source);
    return pose;
  }, { initialProps: "streaming" as TurnStatus });
  act(() => channels.get("loki-character-speech")?.({ text: "private", energy: 0.5 }));
  rerender("awaiting_approval");
  expect(result.current.action).toBe("asking");
  rerender("running_tool");
  expect(result.current).toMatchObject({ intent: "tool", action: "tool", talking: false });
  act(() => useTheme.setState({ character: { ...character, actions } }));
  expect(result.current).toMatchObject({ intent: "tool", action: "working" });
  act(() => channels.get("loki-character-speech")?.(null));
  rerender("cancelled");
  act(() => useTheme.setState({ character: { ...character, actions: { ...actions, tool: move } } }));
  act(() => channels.get("loki-character-events")?.({ type: "avatar.action", action: "tool" }));
  expect(result.current.action).toBe("idle");
  expect(sent).toEqual(["talking", "asking", "tool", "working", "idle"].map((pose) => ({ pose })));
});
