import { cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useDrop, useNoStrayDrops } from "./useDrop";

const onFiles = vi.fn();
function Page() {
  useNoStrayDrops();
  const { isOver, target } = useDrop(onFiles);
  return (
    <>
      <main {...target}>{isOver ? "over" : "still"}</main>
      <aside>beside</aside>
    </>
  );
}
const file = new File(["a"], "a.txt");
const held = { types: ["Files"], files: [file], dropEffect: "" };

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("shows that files are held over it, and takes them", () => {
  render(<Page />);
  const main = screen.getByRole("main");
  fireEvent.dragOver(main, { dataTransfer: held });
  expect(main.textContent).toBe("over");
  fireEvent.dragLeave(main, { relatedTarget: null });
  expect(main.textContent).toBe("still");
  fireEvent.dragOver(main, { dataTransfer: held });
  fireEvent.drop(main, { dataTransfer: held });
  expect(main.textContent).toBe("still");
  expect(onFiles).toHaveBeenCalledWith([file]);
});

it("does not take words, and keeps a file beside it from opening", () => {
  render(<Page />);
  const main = screen.getByRole("main");
  fireEvent.dragOver(main, { dataTransfer: { types: ["text/plain"], files: [] } });
  expect(main.textContent).toBe("still");
  const beside = screen.getByText("beside");
  const stray = createEvent.drop(beside, { dataTransfer: held });
  fireEvent(beside, stray);
  expect(stray.defaultPrevented).toBe(true);
  expect(onFiles).not.toHaveBeenCalled();
});
