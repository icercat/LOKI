import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import * as platform from "../../lib/platform";
import { useLoki } from "../../state/store";
import { VramMeter } from "./VramMeter";

const fill = (used_mb: number) =>
  useLoki.setState({ status: { vram: { card: "card", used_mb, total_mb: 32_607 } } as never });

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  useLoki.setState({ status: null, session: null });
});

it("shows a small local Radeon and a remote server independently", async () => {
  vi.spyOn(platform, "isDesktop", "get").mockReturnValue(true);
  vi.spyOn(platform, "localVram").mockResolvedValue({ card: "AMD Radeon", used_mb: 91, total_mb: 384 });
  useLoki.setState({ session: { mode: "remote" } as never });
  fill(1024);
  render(<VramMeter />);
  const local = await screen.findByRole("meter", { name: "本機 VRAM" });
  expect(local.getAttribute("aria-valuetext")).toBe("91 / 384 MiB");
  expect(screen.getByRole("meter", { name: "伺服器 VRAM" }).getAttribute("aria-valuetext")).toBe("1.0 / 32 GB");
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
