import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Sprite } from "./Sprite";
import { setCharacterMotion } from "./motion";

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("resumes frames and mouth movement on opt-in and reacts to preference changes in another window", () => {
  vi.useFakeTimers();
  const media = Object.assign(new EventTarget(), { matches: true });
  vi.stubGlobal("matchMedia", () => media);
  const character = { source: "pet.png", frame: { width: 50, height: 50 },
    actions: { idle: { row: 0, fps: 5, frames: 3, loop: true } } };
  const { container } = render(<Sprite character={character} action="idle" height={50} mouth={1} />);
  const image = () => container.querySelector("img")?.style.transform;
  const still = image();
  act(() => { vi.advanceTimersByTime(250); });
  expect(image()).toBe(still);
  expect(container.querySelectorAll("img")).toHaveLength(1);
  act(() => setCharacterMotion(true));
  act(() => { vi.advanceTimersByTime(250); });
  expect(image()).not.toBe(still);
  expect(container.querySelectorAll("img")).toHaveLength(2);
  act(() => {
    localStorage.clear();
    window.dispatchEvent(new StorageEvent("storage"));
  });
  expect(image()).toBe(still);
  act(() => {
    media.matches = false;
    media.dispatchEvent(new Event("change"));
  });
  act(() => { vi.advanceTimersByTime(250); });
  expect(image()).not.toBe(still);
});
