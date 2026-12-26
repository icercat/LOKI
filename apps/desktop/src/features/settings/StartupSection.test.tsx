import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { StartupSection } from "./StartupSection";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => { cleanup(); invoke.mockReset(); });

it("makes startup discoverable and preserves avatar only mode", async () => {
  invoke.mockResolvedValueOnce("off").mockResolvedValueOnce("main").mockResolvedValueOnce("avatar");
  render(<StartupSection />);
  const start = await screen.findByRole("switch", { name: "開機時啟動 Loki" });
  const avatar = screen.getByRole("switch", { name: "只顯示桌面角色" }) as HTMLButtonElement;
  expect(avatar.disabled).toBe(true);
  fireEvent.click(start);
  await waitFor(() => expect(avatar.disabled).toBe(false));
  fireEvent.click(avatar);
  await waitFor(() => expect(avatar.getAttribute("aria-checked")).toBe("true"));
  expect(invoke).toHaveBeenLastCalledWith("set_startup", { mode: "avatar" });
});

it("offers a retry if a startup item could not be read", async () => {
  invoke.mockRejectedValueOnce("登入項目衝突").mockResolvedValueOnce("avatar");
  render(<StartupSection />);
  await screen.findByRole("alert");
  fireEvent.click(screen.getByRole("button", { name: "重新讀取" }));
  expect((await screen.findByRole("switch", { name: "只顯示桌面角色" })).getAttribute("aria-checked")).toBe("true");
});
