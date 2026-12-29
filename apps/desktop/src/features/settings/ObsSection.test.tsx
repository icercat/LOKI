import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ObsSection } from "./ObsSection";

const api = vi.hoisted(() => ({
  invoke: vi.fn(),
  path: null as string | null,
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: api.invoke }));
vi.mock("../../avatar/Obs", () => ({ useObsSource: () => ({ path: api.path }) }));

const ready = { enabled: true, active: null, remaining_ms: 0, ready_in_ms: 0 };
const off = { ...ready, enabled: false };
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const toggle = () => screen.getByRole<HTMLButtonElement>("switch", { name: "觀眾惡作劇" });

async function open(status: object) {
  api.invoke.mockResolvedValueOnce(status);
  await act(async () => { render(<ObsSection />); });
}

async function click(control: HTMLButtonElement, status: object) {
  api.invoke.mockResolvedValueOnce(status);
  await act(async () => { fireEvent.click(control); });
}

beforeEach(() => {
  vi.useFakeTimers();
  api.path = "loki.lua";
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
});

it("hides the prank controls and makes no requests without the OBS source", () => {
  api.path = null;
  render(<ObsSection />);
  expect(screen.queryByRole("switch", { name: "觀眾惡作劇" })).toBeNull();
  expect(api.invoke).not.toHaveBeenCalled();
});

it.each([
  ["分身排排跳", "trio"],
  ["瞬移捉迷藏", "teleport"],
  ["倒掛探頭", "flip"],
])("plays %s only after opting in and clicking, with a separate stop", async (name, effect) => {
  await open(off);
  expect(toggle().getAttribute("aria-checked")).toBe("false");
  expect(screen.queryByRole("button", { name })).toBeNull();
  await click(toggle(), ready);
  expect(button("立即停止").disabled).toBe(true);
  await click(button(name), { ...ready, active: effect, remaining_ms: 4000, ready_in_ms: 10000 });
  expect(screen.getByRole("status").textContent).toContain(name);
  expect(button("立即停止").disabled).toBe(false);
  expect(button("分身排排跳").disabled).toBe(true);
  await click(button("立即停止"), { ...ready, ready_in_ms: 9000 });
  expect(button("立即停止").disabled).toBe(true);
  expect(button(name).disabled).toBe(true);
  expect(screen.getByRole("status").textContent).toContain("冷卻中");
  await click(toggle(), off);
  expect(screen.queryByRole("button", { name })).toBeNull();
  expect(api.invoke.mock.calls).toEqual([
    ["obs_prank", { request: { action: "status" } }],
    ["obs_prank", { request: { action: "enable" } }],
    ["obs_prank", { request: { action: "play", effect } }],
    ["obs_prank", { request: { action: "stop" } }],
    ["obs_prank", { request: { action: "disable" } }],
  ]);
});

it("restores the bridge countdown on reopening without replaying or polling", async () => {
  await open({ ...ready, active: "flip", remaining_ms: 1000, ready_in_ms: 7000 });
  expect(button("立即停止").disabled).toBe(false);
  expect(screen.getByRole("group", { name: "手動播放觀眾惡作劇" }).dataset.updateBusy).toBe("true");
  await act(() => vi.advanceTimersByTimeAsync(1000));
  expect(button("立即停止").disabled).toBe(true);
  expect(screen.getByRole("group", { name: "手動播放觀眾惡作劇" }).dataset.updateBusy).toBe("false");
  expect(button("瞬移捉迷藏").disabled).toBe(true);
  await act(() => vi.advanceTimersByTimeAsync(6000));
  expect(button("瞬移捉迷藏").disabled).toBe(false);
  expect(api.invoke).toHaveBeenCalledOnce();
});

it("keeps stop available if removing a live cue fails", async () => {
  await open({ ...ready, active: "trio", remaining_ms: 4000, ready_in_ms: 10000 });
  api.invoke.mockRejectedValueOnce("無法更新 OBS 角色狀態");
  await act(async () => { fireEvent.click(button("立即停止")); });
  expect(screen.getByRole("alert").textContent).toContain("無法更新 OBS 角色狀態");
  expect(button("立即停止").disabled).toBe(false);
  await click(toggle(), off);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(api.invoke).toHaveBeenLastCalledWith("obs_prank", { request: { action: "disable" } });
});
