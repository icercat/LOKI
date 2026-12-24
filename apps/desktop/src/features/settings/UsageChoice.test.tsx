import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const platform = vi.hoisted(() => ({ telemetryStatus: vi.fn(), setTelemetry: vi.fn() }));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...platform,
}));
const { UsageChoice } = await import("./UsageChoice");

const show = async (offered: boolean, enabled = false) => {
  platform.telemetryStatus.mockResolvedValue({ offered, enabled, preview: '{ "day": "today" }' });
  const { container } = render(<UsageChoice />);
  await act(async () => undefined);
  return container;
};
const theSwitch = () => screen.getByRole("switch", { name: "傳送匿名使用統計，協助改善 Loki" });

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("shows nothing in a build that sends nothing", async () => {
  expect((await show(false)).innerHTML).toBe("");
});

it("is off until it is turned on", async () => {
  await show(true);
  expect(theSwitch().getAttribute("aria-checked")).toBe("false");
  expect(platform.setTelemetry).not.toHaveBeenCalled();
  platform.setTelemetry.mockResolvedValue({ offered: true, enabled: true, preview: "" });
  await act(async () => void fireEvent.click(theSwitch()));
  expect(platform.setTelemetry).toHaveBeenCalledWith(true);
  expect(theSwitch().getAttribute("aria-checked")).toBe("true");
});

it("shows the exact text, as it is by then", async () => {
  await show(true);
  expect(screen.queryByText(/"day"/)).toBeNull();
  platform.telemetryStatus.mockResolvedValue({ offered: true, enabled: false, preview: '{ "day": "later" }' });
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "看看會送出什麼" })));
  expect(screen.getByLabelText("會送出的內容").textContent).toBe('{ "day": "later" }');
});

it("stays on and says why when it could not be turned off", async () => {
  await show(true, true);
  platform.setTelemetry.mockRejectedValue("無法刪除統計");
  await act(async () => void fireEvent.click(theSwitch()));
  expect(screen.getByRole("alert").textContent).toBe("無法刪除統計");
  expect(theSwitch().getAttribute("aria-checked")).toBe("true");
});
