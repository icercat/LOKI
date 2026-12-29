import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { DreamChange } from "../../protocol/DreamChange";
import type { ServerMessage } from "../../protocol/ServerMessage";

const request = vi.hoisted(() => vi.fn());
vi.mock("../../state/store", async (original) => ({
  ...(await original<typeof import("../../state/store")>()),
  request,
}));
const { useLoki } = await import("../../state/store");
const { Memories } = await import("./Memories");
const initial = useLoki.getState();

const memory = (text: string) => ({ id: text, text, created_at: 0 });
const change = (over: Partial<DreamChange>): DreamChange => ({
  id: "x",
  kind: "added",
  at: 0,
  memory: memory("養了貓"),
  others: [],
  because: "我家的貓",
  ...over,
});
let changes: DreamChange[];

beforeEach(() => {
  changes = [];
  request.mockImplementation(async ({ type }): Promise<ServerMessage> => {
    if (type !== "memory.list") return { type: "ok" };
    const items = [memory("對花生過敏")];
    return { type, data: { items, exchanges: 1, source: "lexical", changes, can_dream: true } };
  });
  useLoki.setState({
    ...initial, link: "online",
    session: { mode: "embedded", url: "ws://localhost:25654", device_name: "test", token: "", error: null },
    welcome: { owner: true, can_configure: false, host_name: "本機", device_name: "test" },
  }, true);
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const open = () => render(<Memories dream={{ enabled: true, idle_minutes: 30 }} onApplied={vi.fn()} />);
const news = (report: { added: number; merged: number; conflicts: number } | null) =>
  act(async () => useLoki.setState(({ dreams }) => ({ dreams: { count: dreams.count + 1, report } })));

it("tells what a dream did, and shows that it is going on", async () => {
  open();
  fireEvent.click(await screen.findByRole("button", { name: "現在整理" }));
  expect(await screen.findByRole("button", { name: "整理中" })).toHaveProperty("disabled", true);
  expect(request).toHaveBeenCalledWith({ type: "dream.start" });
  changes = [change({})];
  await news({ added: 1, merged: 0, conflicts: 0 });
  expect(screen.getByRole("status").textContent).toBe("記下 1 件事");
  expect(await screen.findByText("因為你說過「我家的貓」")).toBeTruthy();
  await news(null);
  expect(screen.getByRole("status").textContent).toContain("沒有整理完");
});

it("takes a change back", async () => {
  changes = [change({ kind: "merged", others: [memory("a"), memory("b")], because: "" })];
  open();
  expect(await screen.findByText("合併自「a」「b」")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "復原：養了貓" }));
  expect(request).toHaveBeenCalledWith({ type: "dream.undo", data: { change_id: "x" } });
  await screen.findByText("對花生過敏");
});

it("leaves it to the user which of two is right", async () => {
  changes = [change({ kind: "conflict", others: [memory("沒養貓")], because: "有沒有貓" })];
  open();
  fireEvent.click(await screen.findByRole("button", { name: "刪除記憶：沒養貓" }));
  expect(request).toHaveBeenCalledWith({ type: "memory.remove", data: { id: "沒養貓" } });
  fireEvent.click(screen.getByRole("button", { name: "都保留" }));
  expect(request).toHaveBeenCalledWith({ type: "dream.undo", data: { change_id: "x" } });
  await screen.findByText("對花生過敏");
});

it("says what goes with a merged memory before it is deleted", async () => {
  const merged = memory("對花生過敏");
  changes = [change({ kind: "merged", memory: merged, others: [memory("a"), memory("b")] })];
  open();
  fireEvent.click(await screen.findByRole("button", { name: "刪除記憶：對花生過敏" }));
  expect(screen.getByRole("alert").textContent).toContain("合併前的 2 則");
  expect(request).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "刪除" }));
  expect(request).toHaveBeenCalledWith({ type: "memory.remove", data: { id: merged.id } });
  await screen.findByText("記住的事");
});

it("shows the newest changes first and the others on request", async () => {
  changes = Array.from({ length: 11 }, (_, at) => change({ id: `${at}`, memory: memory(`第 ${at} 則`) }));
  open();
  fireEvent.click(await screen.findByRole("button", { name: "顯示較早的 3 項" }));
  expect(screen.getByText("第 10 則")).toBeTruthy();
});
