import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Reply } from "./Reply";
import { reveal } from "./useFlow";

const show = (text: string, isDone: boolean) => (
  <Reply turnId="t" text={text} name="Loki" isLive={false} isDone={isDone} />
);

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

it("shows what is there at once, then the rest little by little", async () => {
  const { container, rerender } = render(show("早安。", false));
  const prose = () => container.querySelector(".prose")?.textContent ?? "";
  expect(prose()).toBe("早安。");
  expect(container.querySelector(".fresh")).toBeNull();

  const whole = `早安。${"今天天氣很好。".repeat(20)}`;
  rerender(show(whole, false));
  await wait(120);
  expect(prose().length).toBeGreaterThan(3);
  expect(prose().length).toBeLessThan(whole.length);
  expect(whole.startsWith(prose())).toBe(true);
  expect(container.querySelector(".fresh")).not.toBeNull();

  rerender(show(whole, true));
  await wait(1_500);
  expect(prose()).toBe(whole);
  await wait(400);
  expect(container.querySelector(".fresh")).toBeNull();
});

it("shows a finished reply whole", () => {
  const { container } = render(show("**早安**", true));
  expect(container.querySelector("strong")?.textContent).toBe("早安");
});

it("holds a component back until the words before it are out", () => {
  const parts = [
    { kind: "text" as const, text: "看圖：" },
    { kind: "ui" as const, components: [], isOpen: false },
    { kind: "text" as const, text: "完" },
  ];
  expect(reveal(parts, 2)).toEqual([{ kind: "text", text: "看圖" }]);
  expect(reveal(parts, 3)).toHaveLength(2);
  expect(reveal(parts, 4)).toEqual(parts);
});
