import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { RemoteSettings } from "./RemoteSettings";

const request = vi.hoisted(() => vi.fn());
vi.mock("../../state/store", () => ({
  request,
  useLoki: () => "書房",
}));

afterEach(() => {
  cleanup();
  request.mockReset();
});

it("sends the edited section with its original content and keeps edits on conflict", async () => {
  const previous = 'kind = "scripted"';
  request.mockResolvedValueOnce({ type: "settings.value", data: { section: "model", text: previous } });
  request.mockRejectedValueOnce(new Error("設定已被修改"));
  render(<RemoteSettings />);
  const field = await screen.findByDisplayValue(previous);
  const text = 'kind = "ollama"';
  fireEvent.change(field, { target: { value: text } });
  fireEvent.click(screen.getByText("儲存到伺服器"));
  expect((await screen.findByRole("alert")).textContent).toBe("設定已被修改");
  expect(request).toHaveBeenLastCalledWith({ type: "settings.set", data: { section: "model", previous, text } });
  expect(screen.getByDisplayValue(text)).toBe(field);
  expect(screen.getByText("重新啟動伺服器").hasAttribute("disabled")).toBe(true);
});
