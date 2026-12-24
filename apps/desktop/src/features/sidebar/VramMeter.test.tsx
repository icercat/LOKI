import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { useLoki } from "../../state/store";
import { VramMeter } from "./VramMeter";

const fill = (used_mb: number) =>
  useLoki.setState({ status: { vram: { card: "card", used_mb, total_mb: 32_607 } } as never });

afterEach(() => {
  cleanup();
  useLoki.setState({ status: null });
});

it("shows how full the card is, and says when it is tight", () => {
  fill(16_384);
  const { unmount } = render(<VramMeter />);
  expect(screen.getByRole("meter").getAttribute("aria-valuetext")).toBe("16.0 / 32 GB");
  unmount();
  fill(31_000);
  render(<VramMeter />);
  screen.getByText("顯示記憶體快滿了");
});

it("is not there without a card that can be asked", () => {
  useLoki.setState({ status: {} as never });
  const { container } = render(<VramMeter />);
  expect(container.childElementCount).toBe(0);
});
