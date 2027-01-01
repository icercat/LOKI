import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { AvatarSettings } from "../../lib/platform";
import { type Theme, useTheme } from "../../lib/theme";
import { Settings } from "./Settings";

const shell = vi.hoisted(() => ({
  invoke: vi.fn(),
  themes: vi.fn<() => Promise<Theme[]>>(),
  choose: vi.fn(),
  load: vi.fn(),
  follow: vi.fn<(receive: (avatar: AvatarSettings) => void) => Promise<() => void>>(),
  stop: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", async original => ({
  ...await original<typeof import("@tauri-apps/api/core")>(),
  invoke: shell.invoke,
}));
vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(),
  isDesktop: true,
  loadSettings: shell.load,
  onAvatarChanged: shell.follow,
  onWatchChanged: async () => () => {},
}));
vi.mock("../../lib/theme", async original => ({
  ...await original<typeof import("../../lib/theme")>(),
  listThemes: shell.themes,
  chooseTheme: shell.choose,
}));
vi.mock("./HostSection", () => ({ HostSection: () => null }));
vi.mock("./PetMaker", () => ({ PetMaker: () => null }));
vi.mock("./ObsSection", () => ({ ObsSection: () => null }));
vi.mock("./PromptSyncSection", () => ({ PromptSyncSection: () => null }));

const initial: AvatarSettings = { shown: true, size: 150, roams: false, bounded: true };
const label = "只在目前螢幕走動";
const toggle = (name: string) => screen.getByRole<HTMLButtonElement>("switch", { name });
const checked = (name: string) => toggle(name).getAttribute("aria-checked");
async function tab(name: string) {
  const button = await screen.findByRole("button", { name });
  await act(async () => { fireEvent.click(button); });
}

beforeEach(() => {
  shell.themes.mockResolvedValue([]);
  shell.load.mockResolvedValue({ mode: "remote", avatar: initial });
  shell.follow.mockResolvedValue(shell.stop);
});
afterEach(() => {
  cleanup();
  localStorage.removeItem("loki.shape-shifting");
  localStorage.removeItem("loki.shape-options.v1");
  localStorage.removeItem("loki.shape-pace.v1");
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("keeps shape-shifting opt-in on this desktop without changing the theme or host", async () => {
  render(<Settings />);
  await tab("主題");
  expect(checked("變幻莫測")).toBe("false");
  fireEvent.click(toggle("變幻莫測"));
  await tab("主機與裝置");
  await tab("主題");
  expect(checked("變幻莫測")).toBe("true");
  fireEvent.click(toggle("變幻莫測"));
  expect(checked("變幻莫測")).toBe("false");
  expect(shell.invoke).not.toHaveBeenCalled();
});

it("defaults to one display even while still and saves it independently of work-area bounds", async () => {
  shell.follow.mockRejectedValueOnce(new Error("Events unavailable"));
  render(<Settings />);
  await tab("主題");
  expect(checked("四處走動")).toBe("false");
  expect(checked(label)).toBe("true");
  expect(toggle(label).disabled).toBe(false);
  expect(screen.getByText(/手動拖到另一個螢幕.*相鄰螢幕/)).toBeTruthy();

  const across = { ...initial, single_screen: false };
  shell.invoke.mockResolvedValueOnce(across);
  await act(async () => { fireEvent.click(toggle(label)); });
  expect(shell.invoke).toHaveBeenCalledWith("set_avatar", expect.objectContaining({
    singleScreen: false, bounded: true, roams: false,
  }));
  expect(shell.invoke.mock.calls[0]?.[1]).not.toHaveProperty("single_screen");
  expect(checked(label)).toBe("false");
  expect(checked("限制在螢幕內")).toBe("true");

  shell.invoke.mockResolvedValueOnce({ ...across, bounded: false });
  await act(async () => { fireEvent.click(toggle("限制在螢幕內")); });
  expect(shell.invoke).toHaveBeenLastCalledWith("set_avatar", expect.objectContaining({ bounded: false }));
  expect(shell.invoke.mock.calls.at(-1)?.[1]).not.toHaveProperty("singleScreen");
  await tab("主機與裝置");
  await tab("主題");
  expect(checked(label)).toBe("false");
  expect(checked("限制在螢幕內")).toBe("false");
  shell.invoke.mockResolvedValueOnce({ ...initial, bounded: false, single_screen: true });
  await act(async () => { fireEvent.click(toggle(label)); });
  expect(shell.invoke).toHaveBeenLastCalledWith("set_avatar", expect.objectContaining({ singleScreen: true }));
});

it("follows menu changes across tabs with one subscription and hides the option with the avatar", async () => {
  const { unmount } = render(<Settings />);
  await tab("主題");
  await tab("主機與裝置");
  const receive = shell.follow.mock.calls[0]![0];
  act(() => receive({ ...initial, single_screen: false }));
  await tab("主題");
  expect(checked(label)).toBe("false");
  act(() => receive({ ...initial, single_screen: true }));
  expect(checked(label)).toBe("true");
  act(() => receive({ ...initial, shown: false }));
  expect(screen.queryByRole("switch", { name: label })).toBeNull();
  expect(shell.follow).toHaveBeenCalledOnce();
  await act(async () => unmount());
  expect(shell.stop).toHaveBeenCalledOnce();
});

it("keeps a newer menu change when a previous size change returns late", async () => {
  render(<Settings />);
  await tab("主題");
  let finish!: (avatar: AvatarSettings) => void;
  shell.invoke.mockReturnValueOnce(new Promise<AvatarSettings>(resolve => { finish = resolve; }));
  fireEvent.change(screen.getByRole("slider", { name: "大小" }), { target: { value: "170" } });
  act(() => shell.follow.mock.calls[0]![0]({ ...initial, size: 170, single_screen: false }));
  await act(async () => finish({ ...initial, size: 170, single_screen: true }));
  expect(checked(label)).toBe("false");
});
it("previews six local forms, persists the taunt and removes disabled choices from the menu", async () => {
  render(<Settings />);
  await tab("主題");
  const menu = () => screen.getByRole<HTMLSelectElement>("combobox", { name: "嘲諷用造型" });
  expect(screen.queryByRole("group", { name: "變身造型" })).toBeNull();
  fireEvent.click(toggle("變幻莫測"));
  expect(menu().value).toBe("rabbit");
  expect(menu().options).toHaveLength(7);
  expect(screen.getByRole("group", { name: "變身造型" }).querySelectorAll(".shape-thumbnail")).toHaveLength(6);
  fireEvent.change(menu(), { target: { value: "owl" } });
  fireEvent.click(toggle("變幻莫測"));
  fireEvent.click(toggle("變幻莫測"));
  expect(menu().value).toBe("owl");
  fireEvent.click(toggle("夜巡鴞"));
  expect(menu().value).toBe("");
  expect(screen.queryByRole("option", { name: "夜巡鴞" })).toBeNull();
  for (const name of ["小黑球", "露尾巴", "狐狸原形", "冰霜兔", "霜焰幼龍"]) fireEvent.click(toggle(name));
  expect(menu().disabled).toBe(true);
  fireEvent.click(toggle("夜巡鴞"));
  expect(menu().value).toBe("");
  expect(menu().disabled).toBe(false);
  expect(shell.invoke).not.toHaveBeenCalled();
});

it.each([
  ["frostey-rabbit", "冰霜兔"],
  ["loki-night-owl", "夜巡鴞"],
  ["loki-frostfire", "霜焰幼龍"],
])("selects %s as a daily theme even with shape shifting off", async (id, name) => {
  const theme = { ...useTheme.getState().theme, id, name, built_in: true };
  shell.themes.mockResolvedValue([theme]);
  shell.choose.mockResolvedValue(null);
  render(<Settings />);
  await tab("主題");
  const choice = await screen.findByRole("radio", { name });
  expect(checked("變幻莫測")).toBe("false");
  expect(choice.querySelector("img")?.getAttribute("src")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "編輯" })).toBeNull();
  await act(async () => { fireEvent.click(choice); });
  expect(shell.choose).toHaveBeenCalledWith(id);
  expect(shell.invoke).not.toHaveBeenCalled();
});

it("remembers every idle pace independently from the master switch and selected taunt", async () => {
  localStorage.setItem("loki.shape-pace.v1", "unknown");
  render(<Settings />);
  await tab("主題");
  fireEvent.click(toggle("變幻莫測"));
  const pace = (name: string) => screen.getByRole("radio", { name });
  expect(pace("自然").getAttribute("aria-checked")).toBe("true");
  for (const [name, interval] of [
    ["活潑", "20～45 秒"], ["自然", "1～2 分鐘"], ["偶爾", "3～5 分鐘"], ["僅對話", "只在鬥嘴"],
  ] as const) {
    fireEvent.click(pace(name));
    expect(pace(name).getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText(new RegExp(interval))).toBeTruthy();
  }
  fireEvent.click(toggle("變幻莫測"));
  fireEvent.click(toggle("變幻莫測"));
  expect(pace("僅對話").getAttribute("aria-checked")).toBe("true");
  expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "嘲諷用造型" }).value).toBe("rabbit");
  expect(shell.invoke).not.toHaveBeenCalled();
});

it("reports the local preview result and explains when there is no alternate form", async () => {
  const send = vi.fn();
  class Channel {
    onmessage?: (event: { data: unknown }) => void;
    postMessage(value: { id: string; kind: string }) {
      send(value);
      this.onmessage?.({ data: { kind: "shown", id: value.id } });
    }
    close() {}
  }
  vi.stubGlobal("BroadcastChannel", Channel);
  render(<Settings />);
  await tab("主題");
  fireEvent.click(toggle("變幻莫測"));
  const preview = () => screen.getByRole<HTMLButtonElement>("button", { name: "立即變身" });
  fireEvent.click(preview());
  expect(send).toHaveBeenCalledWith({ kind: "preview", id: expect.any(String) });
  expect(screen.getByText(/桌面角色已變身/)).toBeTruthy();
  for (const name of ["小黑球", "露尾巴", "冰霜兔", "霜焰幼龍", "夜巡鴞"]) fireEvent.click(toggle(name));
  expect(preview().disabled).toBe(true);
  expect(screen.getByText(/只開啟了日常造型/)).toBeTruthy();
  fireEvent.click(toggle("冰霜兔"));
  expect(preview().disabled).toBe(false);
  act(() => shell.follow.mock.calls[0]![0]({ ...initial, shown: false }));
  expect(preview().disabled).toBe(true);
  expect(screen.getByText(/請先開啟「顯示在桌面上」/)).toBeTruthy();
  expect(shell.invoke).not.toHaveBeenCalled();
});
