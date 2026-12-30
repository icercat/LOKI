import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Session } from "../../lib/platform";
import { RequestError } from "../../lib/socket";
import { useLoki } from "../../state/store";
import { VramBudgetSection } from "./VramBudgetSection";

const io = vi.hoisted(() => ({ invoke: vi.fn(), request: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => false, invoke: io.invoke }));
vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(), isDesktop: true,
}));
vi.mock("../../state/store", async original => ({
  ...await original<typeof import("../../state/store")>(), request: io.request,
}));

const remote: Session = { mode: "remote", url: "wss://test/v1/ws", token: "", device_name: "test", error: null };
const admin = { owner: false, can_configure: true, device_id: "admin", host_name: "host", device_name: "test" };
const local = { reserve_mb: 0, free_mb: null, reason: null };
const low = { reserve_mb: 2048, free_mb: 475, reason: "伺服器可用 VRAM 僅剩 475 MiB，暫緩背景工作，稍後再試。" };
const reply = (value: unknown) => ({ type: "settings.form", data: { value } });
const panel = (name: string) => within(screen.getByRole("group", { name }));
const input = (name: string) => panel(name).getByRole<HTMLInputElement>("spinbutton");
const save = (name: string) => panel(name).getByRole("button", { name: /儲存/ });
const open = async () => {
  render(<VramBudgetSection />);
  expect(io.invoke).not.toHaveBeenCalled();
  expect(io.request).not.toHaveBeenCalled();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "設定預留量" })));
};

beforeEach(() => {
  useLoki.setState({ link: "online", session: remote, welcome: admin });
  io.invoke.mockResolvedValue(local);
  io.request.mockResolvedValue(reply(low));
});

afterEach(() => {
  cleanup();
  useLoki.setState(useLoki.getInitialState(), true);
  vi.resetAllMocks();
  vi.useRealTimers();
});

it.each(["內建伺服器", "伺服器"])("keeps the desktop and %s profiles independent and does not poll", async name => {
  vi.useFakeTimers();
  if (name === "內建伺服器") {
    useLoki.setState({ session: { ...remote, mode: "embedded" },
      welcome: { ...admin, owner: true, can_configure: false, device_id: undefined } });
  }
  await open();
  expect(input("本機").value).toBe("0");
  expect(panel("本機").getByRole("status").textContent).toContain("無法量測");
  expect(panel(name).getByRole("status").textContent).toContain(low.reason);
  await act(async () => { await vi.advanceTimersByTimeAsync(120_000); });
  expect(io.invoke).toHaveBeenCalledExactlyOnceWith("vram_budget", { value: { op: "read" } });
  expect(io.request).toHaveBeenCalledExactlyOnceWith({ type: "settings.form",
    data: { action: "vram_budget", value: { op: "read" } } });

  io.invoke.mockResolvedValue({ ...local, reserve_mb: 1024, free_mb: 1024 });
  fireEvent.change(input("本機"), { target: { value: "1024" } });
  await act(async () => fireEvent.click(save("本機")));
  expect(io.invoke).toHaveBeenLastCalledWith("vram_budget", { value: { op: "save", previous: 0, reserve_mb: 1024 } });
  expect(input(name).value).toBe("2048");
  io.request.mockResolvedValue(reply(local));
  fireEvent.change(input(name), { target: { value: "0" } });
  await act(async () => fireEvent.click(save(name)));
  expect(io.request).toHaveBeenLastCalledWith({ type: "settings.form",
    data: { action: "vram_budget", value: { op: "save", previous: 2048, reserve_mb: 0 } } });
  expect(panel(name).getByRole("status").textContent).toContain("已關閉");
  expect(input("本機").value).toBe("1024");
});

it("never requests a protected form as a regular client and rejects invalid amounts", async () => {
  useLoki.setState({ welcome: { ...admin, can_configure: false } });
  await open();
  expect(io.request).not.toHaveBeenCalled();
  expect(screen.queryByRole("group", { name: "伺服器" })).toBeNull();
  for (const value of ["", "-1", "1.5", "1048577"]) {
    fireEvent.change(input("本機"), { target: { value } });
    expect(save("本機")).toHaveProperty("disabled", true);
    expect(input("本機").getAttribute("aria-invalid")).toBe("true");
  }
  expect(io.invoke).toHaveBeenCalledTimes(1);
});

it("distinguishes unsupported and busy hosts and offers retry without blocking local edits", async () => {
  io.request.mockResolvedValueOnce(reply({})).mockRejectedValueOnce(new RequestError("busy", "busy"));
  await open();
  expect(screen.getByRole("alert").textContent).toContain("版本與管理權限");
  const retry = () => act(async () => fireEvent.click(panel("伺服器").getByRole("button", { name: "重新讀取" })));
  await retry();
  expect(screen.getByRole("alert").textContent).toContain("暫時忙碌");
  expect(input("本機").disabled).toBe(false);
  await retry();
  expect(input("伺服器").value).toBe("2048");
});

it("drops stale replies even after pairing to another host at the same URL", async () => {
  let finish!: (data: unknown) => void;
  io.request.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await open();
  io.request.mockResolvedValue(reply({ ...local, reserve_mb: 512 }));
  await act(async () => { useLoki.setState({ session: { ...remote } }); });
  await act(async () => { finish(reply(low)); });
  expect(input("伺服器").value).toBe("512");
  act(() => useLoki.setState({ welcome: { ...admin, can_configure: false } }));
  expect(screen.queryByRole("group", { name: "伺服器" })).toBeNull();
});
