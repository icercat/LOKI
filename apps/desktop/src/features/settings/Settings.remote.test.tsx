import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Settings } from "./Settings";

const state = vi.hoisted(() => ({
  session: { mode: "remote", url: "wss://example.test" },
  welcome: { can_configure: true, device_id: "test-id", host_name: "書房" },
}));
const request = vi.hoisted(() => vi.fn());
vi.mock("../../state/store", async (original) => ({
  ...await original<typeof import("../../state/store")>(),
  useLoki: Object.assign((select: (s: typeof state) => unknown) => select(state), { subscribe: () => () => {}, getState: () => state }),
  request,
}));
vi.mock("../../lib/platform", async (original) => ({
  ...await original<typeof import("../../lib/platform")>(),
  isDesktop: true,
  loadSettings: async () => ({ mode: "remote", remote_url: "wss://example.test" }),
}));

afterEach(() => {
  cleanup();
  request.mockReset();
  state.welcome.can_configure = true;
});

it("shows the same host forms to an authorized remote desktop", async () => {
  const forms = {
    model: { kind: "scripted", model: "", base_url: "", key_url: null },
    files: { folders: ["/srv/data"], write: false },
  };
  request.mockResolvedValue({ type: "settings.form", data: { value: forms } });
  render(<Settings />);
  expect(await screen.findByText("伺服器 · 書房")).toBeTruthy();
  for (const name of ["模型", "記憶", "語音", "搜尋", "檔案", "執行指令", "看螢幕", "主機與裝置"]) {
    expect(screen.getByRole("button", { name })).toBeTruthy();
  }
  fireEvent.click(screen.getByRole("button", { name: "檔案" }));
  expect(await screen.findByText("/srv/data")).toBeTruthy();
  expect(screen.getByRole("textbox")).toBeTruthy();
});

it("explains how the connected device gets permission and never requests protected data", async () => {
  state.welcome.can_configure = false;
  render(<Settings />);
  await waitFor(() => expect(screen.getByText(/server.settings_device test-id/)).toBeTruthy());
  expect(screen.queryByRole("button", { name: "模型" })).toBeNull();
  expect(request).not.toHaveBeenCalledWith(expect.objectContaining({ type: "settings.form" }), expect.anything());
});
