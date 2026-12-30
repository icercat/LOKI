import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { Settings } from "../../lib/platform";
import { WatchSection } from "./WatchSection";

const invoke = vi.hoisted(() => vi.fn());
const listen = vi.hoisted(() => vi.fn());
const loadLastLook = vi.hoisted(() => vi.fn(async (): Promise<unknown> => null));
vi.mock("@tauri-apps/api/core", async (original) => ({
  ...await original<typeof import("@tauri-apps/api/core")>(), invoke,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(), isDesktop: true,
  onLooked: async () => () => {}, loadLastLook,
}));
vi.mock("./RemarkMemory", () => ({ RemarkMemory: () => null }));
vi.mock("./useModels", () => ({ useModels: () => ({ state: "idle" }) }));

const now = Date.now();
const less = { id: "first", kind: "less", game: null, at: now, until: now + 86_400_000 };
const wrong = { ...less, game: "hsr", kind: "wrong", id: "second" };
const settings = (host: string) => <WatchSection values={{
  mode: "remote", remote_url: host, model: { kind: "scripted" }, avatar: { shown: true },
  watch: { enabled: false, model: "", every_minutes: 5 },
} as Settings} />;

afterEach(() => {
  cleanup();
  invoke.mockReset();
  listen.mockReset();
  loadLastLook.mockClear();
});

it("undoes just one local preference and refreshes after a wrong report without reviving its preview", async () => {
  let changed!: (event: { payload: string }) => void;
  const stop = vi.fn();
  listen.mockImplementation(async (_, follow) => { changed = follow; return stop; });
  loadLastLook.mockResolvedValueOnce({ feedback_id: "offer", at: now, took_ms: 12, picture: "jpeg",
    outcome: { kind: "said", text: "我認錯了" } });
  invoke.mockResolvedValueOnce([less, wrong]).mockResolvedValueOnce(undefined)
    .mockResolvedValueOnce([wrong]).mockResolvedValueOnce([wrong, less]);
  const { unmount } = render(settings("one"));
  await screen.findByText("我認錯了");
  const undo = await screen.findByRole("button", { name: /復原「少聊這個」/ });
  fireEvent.click(undo);
  await waitFor(() => expect(screen.queryByText("少聊這個 · 桌面")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("undo_remark_preference", { id: "first" });
  expect(screen.getByText("這張看錯了 · 崩壞：星穹鐵道")).toBeTruthy();
  act(() => changed({ payload: "offer" }));
  await screen.findByText("少聊這個 · 桌面");
  expect(screen.queryByText("我認錯了")).toBeNull();
  unmount();
  await waitFor(() => expect(stop).toHaveBeenCalledOnce());
});

it("drops stale preferences from the previous host, including late events after cancellation", async () => {
  let late!: (rows: unknown[]) => void;
  const first = new Promise<unknown[]>(resolve => { late = resolve; });
  listen.mockResolvedValue(() => {});
  invoke.mockReturnValueOnce(first).mockResolvedValueOnce([wrong]);
  const { rerender } = render(settings("one"));
  const stale = listen.mock.calls[0]![1];
  rerender(settings("two"));
  await screen.findByText("這張看錯了 · 崩壞：星穹鐵道");
  await act(async () => { late([less]); stale({ payload: null }); });
  expect(screen.queryByText("少聊這個 · 桌面")).toBeNull();
  expect(invoke.mock.calls).toEqual([["remark_preferences"], ["remark_preferences"]]);
});
