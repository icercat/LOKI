import { afterEach, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: ipc.listen }));

afterEach(() => {
  vi.resetModules();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("starts closed, ignores stale IPC and rejects a picture queued before a pause", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  const { canUseCapture, followPrivacy, usePrivacy, setPrivacy } = await import("./privacy");
  const normal = { paused: false, epoch: 0, shortcut: true, saved: true };
  const paused = { ...normal, paused: true, epoch: 1 };
  expect(usePrivacy.getState().paused).toBe(true);
  ipc.listen.mockImplementation(async (_, cb) => { cb({ payload: paused }); });
  ipc.invoke.mockResolvedValueOnce(normal).mockResolvedValueOnce({ ...normal, epoch: 2 });
  await followPrivacy();
  expect(usePrivacy.getState().paused).toBe(true);
  expect(canUseCapture(1)).toBe(false);
  await setPrivacy(false);
  expect(ipc.invoke).toHaveBeenCalledWith("set_privacy", { paused: false });
  expect(canUseCapture(0)).toBe(false);
  expect(canUseCapture()).toBe(false);
  expect(canUseCapture(2)).toBe(true);
});
