import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { ServerConsole } from "./ServerConsole";

const command = vi.hoisted(() => vi.fn());
vi.mock("../../lib/platform", () => ({ serverCommand: command }));
afterEach(() => {
  cleanup();
  command.mockReset();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("runs a single Loki command and shows its response", async () => {
  command.mockResolvedValue(["manager-id  tablet", null]);
  const changed = vi.fn();
  render(<ServerConsole onChanged={changed} />);
  fireEvent.click(screen.getByText("device list"));
  fireEvent.click(screen.getByText("執行"));
  expect((await screen.findByRole("status")).textContent).toContain("manager-id");
  expect(command).toHaveBeenCalledWith("device list");
  expect(changed).not.toHaveBeenCalled();
});

it("does not grant permission when the owner declines", () => {
  vi.stubGlobal("confirm", vi.fn(() => false));
  render(<ServerConsole onChanged={vi.fn()} />);
  fireEvent.change(screen.getByRole("textbox"), {
    target: { value: "loki-server config set server.settings_device admin-id" },
  });
  fireEvent.click(screen.getByText("執行"));
  expect(window.confirm).toHaveBeenCalledOnce();
  expect(command).not.toHaveBeenCalled();
});
