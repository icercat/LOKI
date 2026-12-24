import { act, cleanup, renderHook } from "@testing-library/react";
import type { PointerEvent } from "react";
import { afterEach, expect, it, vi } from "vitest";

const platform = vi.hoisted(() => ({
  dragAvatar: vi.fn(async (_x: number, _y: number) => {}),
  haltAvatar: vi.fn(async () => {}),
}));
vi.mock("../lib/platform", () => platform);
const { useAvatarDrag } = await import("./useAvatarDrag");

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const capture = vi.fn();
const point = (x: number, buttons = 1) => ({
  pointerId: 5, isPrimary: true, button: 0, buttons,
  clientX: 21, clientY: 13, screenX: x, screenY: 100,
  currentTarget: { setPointerCapture: capture },
}) as unknown as PointerEvent<HTMLButtonElement>;

it("keeps the grab point during a drag, stops walking and suppresses the following click", async () => {
  const open = vi.fn();
  const { result } = renderHook(() => useAvatarDrag(open));
  act(() => result.current.handlers.onPointerDown(point(100)));
  expect(result.current.held).toBe(true);
  expect(capture).toHaveBeenCalledWith(5);
  expect(platform.haltAvatar).toHaveBeenCalledOnce();
  await act(async () => result.current.handlers.onPointerMove(point(118)));
  expect(platform.dragAvatar).toHaveBeenCalledWith(21, 13);
  act(() => result.current.handlers.onPointerUp(point(140, 0)));
  expect(result.current.held).toBe(false);
  result.current.handlers.onClick({ detail: 2 } as React.MouseEvent);
  expect(open).not.toHaveBeenCalled();
  result.current.handlers.onPointerMove(point(180));
  expect(platform.dragAvatar).toHaveBeenCalledOnce();
});

it("opens on the second click or a key, and forgets a cancelled press", () => {
  const open = vi.fn();
  const { result } = renderHook(() => useAvatarDrag(open));
  act(() => result.current.handlers.onPointerDown(point(100)));
  act(() => result.current.handlers.onPointerMove(point(102)));
  act(() => result.current.handlers.onPointerUp(point(102, 0)));
  result.current.handlers.onClick({ detail: 1 } as React.MouseEvent);
  expect(open).not.toHaveBeenCalled();
  result.current.handlers.onClick({ detail: 2 } as React.MouseEvent);
  expect(open).toHaveBeenCalledOnce();
  result.current.handlers.onClick({ detail: 3 } as React.MouseEvent);
  expect(open).toHaveBeenCalledOnce();
  result.current.handlers.onClick({ detail: 0 } as React.MouseEvent);
  expect(open).toHaveBeenCalledTimes(2);
  act(() => result.current.handlers.onPointerDown(point(100)));
  act(() => result.current.handlers.onPointerCancel(point(101)));
  act(() => result.current.handlers.onPointerMove(point(115)));
  expect(platform.dragAvatar).not.toHaveBeenCalled();
});
