import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { openQuick } from "../lib/platform";
import { wakeReplies } from "../lib/wakeReplies";
import { Quick } from "./Quick";
import { sendQuick } from "./session";

vi.mock("./session", () => ({
  followHost: async () => {},
  resumeQuick: async () => {},
  sendQuick: vi.fn(),
}));
vi.mock("../ui/Sprite", () => ({ Sprite: () => null }));

const read = vi.fn<() => Promise<number | null>>();
const opens: unknown[] = [];
const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "訊息" });
const type = (value: string) => fireEvent.change(field(), { target: { value } });
const show = (index: number | null) => {
  read.mockResolvedValue(index);
  return act(() => emit("quick-shown"));
};

async function mount() {
  render(<StrictMode><Quick /></StrictMode>);
  await act(() => vi.advanceTimersByTimeAsync(0));
}

beforeEach(() => {
  vi.useFakeTimers();
  read.mockResolvedValue(null);
  mockIPC((command, args) => {
    if (command === "open_quick") opens.push(args);
    if (command === "get_quick_wake") return read();
  }, { shouldMockEvents: true });
});

afterEach(async () => {
  cleanup();
  await Promise.resolve(); // Let the page unsubscribe before removing the event mock.
  clearMocks();
  vi.useRealTimers();
  vi.clearAllMocks();
  opens.length = 0;
});

it("sends only a valid index and keeps ordinary openings argument-free", async () => {
  await openQuick();
  await openQuick(0);
  await openQuick(7);
  for (const invalid of [-1, 8, 0.5, NaN]) await openQuick(invalid);
  expect(opens).toEqual([{}, { wake: 0 }, { wake: 7 }, {}, {}, {}, {}]);
});

it("recovers a cold opening once in Strict Mode and expires the line after four seconds", async () => {
  read.mockResolvedValue(0);
  await mount();
  expect(read).toHaveBeenCalledOnce();
  expect(screen.getByRole("status").textContent).toBe(wakeReplies[0]);
  expect(field().value).toBe("");
  expect(screen.queryByRole("list")).toBeNull();
  await act(() => vi.advanceTimersByTimeAsync(4_000));
  expect(screen.queryByRole("status")).toBeNull();
  expect(sendQuick).not.toHaveBeenCalled();
});

it("keeps the draft and dismisses on editing, hiding or an ordinary opening", async () => {
  await mount();
  type("草稿");
  await show(7);
  expect(screen.getByRole("status").textContent).toBe(wakeReplies[7]);
  expect(field().value).toBe("草稿");
  type("草稿一");
  expect(screen.queryByRole("status")).toBeNull();
  await show(1);
  await act(() => emit("quick-hidden"));
  expect(screen.queryByRole("status")).toBeNull();
  await show(2);
  await show(null);
  expect(screen.queryByRole("status")).toBeNull();
  expect(field().value).toBe("草稿一");
  expect(sendQuick).not.toHaveBeenCalled();
});

it("ignores a delayed wake result after typing begins", async () => {
  await mount();
  let finish!: (index: number) => void;
  read.mockReturnValueOnce(new Promise<number>((resolve) => { finish = resolve; }));
  await act(() => emit("quick-shown"));
  type("你好");
  await act(async () => finish(0));
  expect(screen.queryByRole("status")).toBeNull();
  expect(field().value).toBe("你好");
});
