import { act, cleanup, fireEvent, render, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { sendMessage } from "../../state/store";
import { clearDiagnostics, useDiagnostics } from "../../state/diagnostics";
import { Reply } from "./Reply";

vi.mock("../../state/store", () => ({ sendMessage: vi.fn(async () => true) }));

afterEach(() => {
  cleanup();
  clearDiagnostics();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

const show = (text: string, isDone: boolean, isLive = isDone) => (
  <Reply turnId="dinner" name="Loki" text={text} isDone={isDone} isLive={isLive} />
);

it.each([
  ["今晚我推薦 **一碗咖哩飯**。", "還有其他口味。", "你決定就好"],
  ["你剛看過這份菜單。", "再挑一次吧。", "讓狐狸決定"],
])("finishes %s with six working choices even when animation frames stop", async (first, last, pick) => {
  vi.stubGlobal("requestAnimationFrame", () => 1);
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  const prompt = "今晚想吃哪一種？";
  const options = ["火鍋", "炸物", "沙拉", "牛排", "三明治", pick];
  const block = JSON.stringify({ type: "choices", prompt, options });
  const whole = [first, "", last, "", "```ui", block, "```"].join("\n");
  const { rerender, container, getByRole } = render(show(first.slice(0, 2), false));
  rerender(show(whole.slice(0, -15), false));
  rerender(show(whole, true));
  expect(container.querySelector(".prose")?.textContent).toBe(first.replaceAll("**", "") + "\n" + last);
  const group = getByRole("group", { name: prompt });
  const buttons = within(group).getAllByRole("button");
  expect(buttons.map((button) => button.textContent)).toEqual(options);
  expect(buttons.every((button) => !button.hasAttribute("disabled"))).toBe(true);
  expect(container.textContent).not.toContain("options");
  expect(sendMessage).not.toHaveBeenCalled();
  await act(async () => fireEvent.click(within(group).getByRole("button", { name: pick })));
  expect(vi.mocked(sendMessage).mock.calls).toEqual([[pick]]);
  rerender(show(whole, true, false));
  expect(buttons.every((button) => button.hasAttribute("disabled"))).toBe(true);
});

it("shows each update immediately with reduced motion", () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  const { container, rerender } = render(show("", false));
  for (const text of ["今晚", "今晚我投", "今晚我投咖哩飯。"]) {
    rerender(show(text, false));
    expect(container.querySelector(".prose")?.textContent).toBe(text);
  }
});

it("keeps showing incoming words if the WebView suspends animation frames", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("requestAnimationFrame", () => 1);
  const { container, rerender } = render(show("今晚", false));
  rerender(show("今晚來做飯", false));
  await act(() => vi.advanceTimersByTimeAsync(550));
  expect(container.querySelector(".prose")?.textContent).toBe("今晚來做飯");
  rerender(show("今晚來做飯吧。", false));
  expect(container.querySelector(".prose")?.textContent).toBe("今晚來做飯吧。");
  expect(useDiagnostics.getState().filter(e => e.summary.includes("動畫停滯"))).toHaveLength(1);
});

it("handles a live change of the Windows animation preference without rewinding", () => {
  const media = Object.assign(new EventTarget(), { matches: false });
  vi.stubGlobal("matchMedia", () => media);
  const { container, rerender } = render(show("今晚", false));
  rerender(show("今晚來做飯", false));
  const change = (matches: boolean) => act(() => {
    media.matches = matches;
    media.dispatchEvent(new Event("change"));
  });
  change(true);
  expect(container.querySelector(".prose")?.textContent).toBe("今晚來做飯");
  change(false);
  expect(container.querySelector(".prose")?.textContent).toBe("今晚來做飯");
  rerender(show("今晚來做飯吧。", true));
  expect(container.querySelector(".prose")?.textContent).toBe("今晚來做飯吧。");
});
