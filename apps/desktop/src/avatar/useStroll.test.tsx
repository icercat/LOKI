import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setCharacterMotion } from "../ui/motion";

const platform = vi.hoisted(() => ({ walkAvatar: vi.fn(), haltAvatar: vi.fn() }));
vi.mock("../lib/platform", () => platform);
const { anywhere, useStroll } = await import("./useStroll");

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

beforeEach(() => {
  vi.clearAllMocks();
  vi.useFakeTimers();
  // Rests of the same length every time.
  vi.spyOn(Math, "random").mockReturnValue(0.5);
  platform.haltAvatar.mockResolvedValue(undefined);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  localStorage.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("respects reduced motion until the user opts in and still honors the roaming switch", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  platform.walkAvatar.mockResolvedValue({ gait: "walk", direction: 1, ms: 10_000 });
  const { rerender } = renderHook((free: boolean) => useStroll(free), { initialProps: true });
  await wait(4_000);
  expect(platform.walkAvatar).not.toHaveBeenCalled();
  act(() => setCharacterMotion(true));
  await wait(4_000);
  expect(platform.walkAvatar).toHaveBeenCalledOnce();
  rerender(false);
  expect(platform.haltAvatar).toHaveBeenCalledOnce();
  await wait(20_000);
  expect(platform.walkAvatar).toHaveBeenCalledOnce();
});

it("walks, rests and walks again", async () => {
  platform.walkAvatar.mockResolvedValue({ gait: "walk", direction: -1, ms: 1_000 });
  const { result } = renderHook(() => useStroll(true));
  expect(result.current).toBeNull();
  await wait(4_000);
  expect(result.current).toMatchObject({ gait: "walk", direction: -1 });
  await wait(1_000);
  expect(result.current).toBeNull();
  await wait(24_000);
  expect(platform.walkAvatar).toHaveBeenCalledTimes(2);
});

it("lands after a fall", async () => {
  platform.walkAvatar.mockResolvedValue({ gait: "fall", direction: 0, ms: 500 });
  const { result } = renderHook(() => useStroll(true));
  await wait(4_500);
  expect(result.current?.gait).toBe("land");
  await wait(320);
  expect(result.current).toBeNull();
});

it("cancels the current route when the screen limit changes and resumes after a rest", async () => {
  platform.walkAvatar.mockResolvedValue({ gait: "walk", direction: 1, ms: 30_000 });
  const { result, rerender } = renderHook(({ locked }) => useStroll(true, locked), {
    initialProps: { locked: false },
  });
  await wait(4_000);
  expect(result.current?.gait).toBe("walk");
  rerender({ locked: true });
  expect(platform.haltAvatar).toHaveBeenCalledOnce();
  expect(result.current).toBeNull();
  await wait(4_000);
  expect(platform.walkAvatar).toHaveBeenCalledTimes(2);
});

it("stops at once when it is wanted, even if it was about to set off", async () => {
  let setOff: (outing: object) => void = () => undefined;
  platform.walkAvatar.mockReturnValue(new Promise((resolve) => (setOff = resolve)));
  const { result, rerender } = renderHook(({ isFree }) => useStroll(isFree), {
    initialProps: { isFree: true },
  });
  await wait(4_000);
  rerender({ isFree: false });
  expect(platform.haltAvatar).toHaveBeenCalledTimes(1);
  await act(async () => setOff({ gait: "walk", direction: 1, ms: 1_000 }));
  expect(platform.haltAvatar).toHaveBeenCalledTimes(2);
  expect(result.current).toBeNull();
  await wait(60_000);
  expect(platform.walkAvatar).toHaveBeenCalledTimes(1);
});

it("never goes all the way", () => {
  for (const value of [0, 0.49, 0.5, 0.999]) {
    expect(Math.abs(anywhere(() => value))).toBeLessThan(0.81);
    expect(Math.abs(anywhere(() => value))).toBeGreaterThan(0.14);
  }
});
