import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const hearing = vi.hoisted(() => ({
  startListening: vi.fn(),
  stopListening: vi.fn(),
  cancelListening: vi.fn(),
  loudness: () => 0,
}));
vi.mock("../state/hearing", async () => {
  const { create } = await import("zustand");
  return { ...hearing, useHearing: create(() => ({ phase: "idle" })) };
});

import { useHearing } from "../state/hearing";
import { useLoki } from "../state/store";
import { TalkButton } from "./TalkButton";

const button = () => screen.getByRole("button");
const press = (event: "pointerDown" | "pointerUp", timeStamp: number) => {
  const type = event === "pointerDown" ? "pointerdown" : "pointerup";
  const happened = new MouseEvent(type, { bubbles: true, button: 0 });
  Object.defineProperty(happened, "timeStamp", { value: timeStamp });
  fireEvent(button(), happened);
};

beforeEach(() => {
  vi.clearAllMocks();
  HTMLElement.prototype.setPointerCapture = vi.fn();
  useHearing.setState({ phase: "idle" });
  useLoki.setState({ link: "online", status: { can_hear: true } as never });
  render(<TalkButton onText={vi.fn()} />);
});
afterEach(cleanup);

it("listens for as long as it is held", () => {
  press("pointerDown", 1000);
  expect(hearing.startListening).toHaveBeenCalledOnce();
  press("pointerUp", 3000);
  fireEvent.click(button(), { detail: 1 });
  expect(hearing.stopListening).toHaveBeenCalledOnce();
  expect(hearing.startListening).toHaveBeenCalledOnce();
});

it("goes on after a short press until the next one", () => {
  press("pointerDown", 1000);
  press("pointerUp", 1100);
  fireEvent.click(button(), { detail: 1 });
  expect(hearing.stopListening).not.toHaveBeenCalled();
  useHearing.setState({ phase: "listening" });
  cleanup();
  render(<TalkButton onText={vi.fn()} />);
  press("pointerDown", 5000);
  press("pointerUp", 5100);
  expect(hearing.stopListening).toHaveBeenCalledOnce();
});

it("works from the keyboard and never listens once it is gone", () => {
  fireEvent.click(button(), { detail: 0 });
  expect(hearing.startListening).toHaveBeenCalledOnce();
  cleanup();
  expect(hearing.cancelListening).toHaveBeenCalled();
});
