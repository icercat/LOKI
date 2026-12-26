import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ObsSection } from "../features/settings/ObsSection";
import { ObsFallback, useObsPose } from "./Obs";

const api = vi.hoisted(() => ({
  invoke: vi.fn(),
  activity: vi.fn(),
  shown: true,
  path: null as string | null,
  change: (_: { payload: string | null }) => {},
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: api.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_event: string, handler: typeof api.change) => {
    api.change = handler;
    return () => {};
  },
}));
vi.mock("../lib/platform", () => ({ isDesktop: true }));
vi.mock("./useActivity", () => ({
  useActivity: api.activity,
  useAvatar: () => ({ shown: api.shown }),
}));

beforeEach(() => {
  api.shown = true;
  api.path = null;
  api.invoke.mockImplementation(async (call: string, args?: { enabled: boolean }) => {
    if (call === "obs_set") {
      api.path = args?.enabled ? "C:/Loki/obs/loki.lua" : null;
      api.change({ payload: api.path });
    }
    return api.path;
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
});

it("shows the script path and can stop sharing", async () => {
  render(<ObsSection />);
  const toggle = screen.getByRole("switch") as HTMLButtonElement;
  await waitFor(() => expect(toggle.disabled).toBe(false));
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  fireEvent.click(toggle);
  expect(await screen.findByText("C:/Loki/obs/loki.lua")).toBeTruthy();
  expect(api.invoke).toHaveBeenCalledWith("obs_set", { enabled: true });
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("false"));
  expect(screen.queryByText("C:/Loki/obs/loki.lua")).toBeNull();
});

it("only renews an active pose and stops immediately when disabled", async () => {
  vi.useFakeTimers();
  const source = { path: "loki.lua" };
  const { rerender } = renderHook(({ pose, on }) => useObsPose(pose, on ? source : undefined),
    { initialProps: { pose: "idle", on: false } });
  expect(api.invoke).not.toHaveBeenCalled();
  rerender({ pose: "idle", on: true });
  await act(() => vi.advanceTimersByTimeAsync(5000));
  expect(api.invoke).toHaveBeenCalledOnce();
  rerender({ pose: "talking", on: true });
  await act(() => vi.advanceTimersByTimeAsync(5000));
  expect(api.invoke).toHaveBeenCalledTimes(4);
  rerender({ pose: "talking", on: false });
  await act(() => vi.advanceTimersByTimeAsync(5000));
  expect(api.invoke).toHaveBeenCalledTimes(4);
});

it("only takes over a hidden character and never sends private words", async () => {
  api.path = "loki.lua";
  api.activity.mockReturnValue({ activity: {
    gesture: null, dream: null, turn: { status: "streaming", reply_text: "private", pending: null },
  } });
  const { rerender, container } = render(<ObsFallback />);
  await act(async () => {});
  expect(api.activity).not.toHaveBeenCalled();
  api.shown = false;
  rerender(<ObsFallback />);
  await waitFor(() => expect(api.invoke).toHaveBeenCalledWith("obs_pose", { pose: "talking" }));
  expect(JSON.stringify(api.invoke.mock.calls)).not.toContain("private");
  expect(container.childNodes).toHaveLength(0);
});
