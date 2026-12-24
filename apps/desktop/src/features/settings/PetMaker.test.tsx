import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { PetView } from "../../state/pet";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", async (original) => ({
  ...(await original<typeof import("@tauri-apps/api/core")>()),
  invoke,
}));
const { PetMaker } = await import("./PetMaker");
const { petPrompt, usePet } = await import("../../state/pet");
const { useLoki } = await import("../../state/store");

const view = (values: Partial<PetView> = {}): PetView => ({
  state: "idle",
  problem: null,
  seconds: 0,
  ...values,
});
const move = { row: 0, frames: 1, fps: 1, loop: true };
let answers: Record<string, unknown>;

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command);
const show = async (onUsed?: () => void) => {
  render(<PetMaker onUsed={onUsed} />);
  await wait(0);
};
const describe = (value: string) =>
  fireEvent.change(screen.getByLabelText("角色的樣子"), { target: { value } });

beforeEach(() => {
  vi.useFakeTimers();
  answers = {
    codex_status: { state: "ready", models: [] },
    pet_status: view(),
    pet_draw: view({ state: "drawing" }),
    pet_cancel: view(),
    pet_import: view({ state: "done" }),
    pet_character: { frame: { width: 10, height: 10 }, actions: { idle: move }, source: "data:," },
    // Its error keeps the store from opening a real connection.
    pet_use: { mode: "embedded", url: "", token: "", device_name: "", error: "test" },
  };
  invoke.mockImplementation(async (command: string) => answers[command]);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
  usePet.setState({ view: null, appearance: "", drawn: "", character: null });
  useLoki.setState({ notice: null });
});

it("draws what was described, and uses it only when asked to", async () => {
  const onUsed = vi.fn();
  await show(onUsed);
  expect(button("讓 Codex 畫").disabled).toBe(true);
  describe(" 一隻松鼠 ");
  fireEvent.click(button("讓 Codex 畫"));
  await wait(0);
  expect(invoke).toHaveBeenCalledWith("pet_draw", { appearance: "一隻松鼠" });
  answers.pet_status = view({ state: "drawing", seconds: 65 });
  await wait(1_000);
  screen.getByText("1:05");
  answers.pet_status = view({ state: "done", seconds: 90 });
  await wait(1_000);
  expect(calls("pet_use")).toHaveLength(0);
  button("重畫");

  fireEvent.change(screen.getByLabelText("名稱"), { target: { value: "小栗" } });
  // The picture keeps the words it was drawn from.
  describe("一隻貓");
  fireEvent.click(button("用這個角色"));
  await wait(0);
  expect(invoke).toHaveBeenCalledWith("pet_use", { name: "小栗", appearance: "一隻松鼠" });
  expect(onUsed).toHaveBeenCalledOnce();
  expect(screen.queryByRole("button", { name: "用這個角色" })).toBeNull();
});

it("goes on while the page is closed, and can be cancelled", async () => {
  await show();
  describe("一隻松鼠");
  fireEvent.click(button("讓 Codex 畫"));
  await wait(0);
  cleanup();
  answers.pet_status = view({ state: "drawing", seconds: 30 });
  await wait(1_000);
  await show();
  screen.getByText("0:30");
  fireEvent.click(button("取消"));
  await wait(0);
  button("讓 Codex 畫");
  const looks = calls("pet_status").length;
  await wait(5_000);
  expect(calls("pet_status")).toHaveLength(looks);
});

it("says why it failed and lets the user try again", async () => {
  answers.pet_status = view({ state: "failed", problem: "額度用完了" });
  await show();
  expect(screen.getByRole("alert").textContent).toBe("額度用完了");
  describe("一隻松鼠");
  expect(button("讓 Codex 畫").disabled).toBe(false);
});

it("asks for a login first, and still offers other tools", async () => {
  answers.codex_status = { state: "signed_out" };
  await show();
  button("用 ChatGPT 登入");
  expect(screen.queryByRole("button", { name: "讓 Codex 畫" })).toBeNull();
  describe("一隻松鼠");
  const picture = new File(["x"], "a.png", { type: "image/png" });
  fireEvent.change(screen.getByLabelText("匯入圖片"), { target: { files: [picture] } });
  await wait(0);
  expect(calls("pet_import")).toHaveLength(1);
  button("用這個角色");
});

it("puts the description into the prompt as it is", () => {
  expect(petPrompt(" $& 松鼠 ")).toContain("Character: $& 松鼠.");
});
