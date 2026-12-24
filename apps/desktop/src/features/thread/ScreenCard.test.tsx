import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { TurnView } from "../../protocol/TurnView";
import { ToolCard } from "./ToolCard";

const { captureScreens, answerTool } = vi.hoisted(() => ({
  captureScreens: vi.fn<() => Promise<string[]>>(),
  answerTool: vi.fn(async (..._: unknown[]) => ({ type: "ok" })),
}));
vi.mock("../../lib/platform", async (load) => ({
  ...(await load<object>()),
  isDesktop: true,
  captureScreens,
}));
vi.mock("../../state/store", async (load) => ({ ...(await load<object>()), answerTool }));

const turn = {
  id: "t",
  pending: {
    call_id: "c",
    name: "look_at_screen",
    arguments: { question: "測試為什麼沒過" },
    risk: null,
    doubt: null,
    may_last: false,
  },
} as unknown as TurnView;

const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const show = async () => {
  await act(async () => void render(<ToolCard turn={turn} />));
};

beforeEach(() => {
  document.body.innerHTML = "";
  vi.clearAllMocks();
});

it("sends the screen that was picked, and only with a yes", async () => {
  captureScreens.mockResolvedValue(["b25l", "dHdv"]);
  await show();
  screen.getByText(/測試為什麼沒過/);
  expect(answerTool).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("radio", { name: "螢幕 2" }));
  await act(async () => void fireEvent.click(button("允許")));
  expect(answerTool.mock.calls).toEqual([["t", "c", true, { picture: "dHdv" }]]);
});

it("sends nothing with a no", async () => {
  captureScreens.mockResolvedValue(["b25l"]);
  await show();
  await act(async () => void fireEvent.click(button("不允許")));
  expect(answerTool.mock.calls).toEqual([["t", "c", false, {}]]);
});

it("cannot be agreed to before there is a picture, and can be tried again", async () => {
  captureScreens.mockRejectedValueOnce("無法截取畫面").mockResolvedValue(["b25l"]);
  await show();
  expect(screen.getByRole("alert").textContent).toBe("無法截取畫面");
  expect(button("允許").disabled).toBe(true);
  await act(async () => void fireEvent.click(button("重新截圖")));
  expect(button("允許").disabled).toBe(false);
});
