import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { clock } from "../../lib/format";
import { PromptSyncSection } from "./PromptSyncSection";

const app = vi.hoisted(() => ({
  desktop: true,
  session: { mode: "remote", url: "wss://example.test/v1/ws?token=private" },
  welcome: { can_configure: true, host_name: "書房" },
  theme: { id: "fox", built_in: false, personality: "private personality" },
  view: vi.fn(),
  sync: vi.fn(),
  open: vi.fn(),
}));
vi.mock("../../lib/platform", () => ({
  get isDesktop() { return app.desktop; },
  openDataFolder: app.open,
}));
vi.mock("../../lib/theme", () => ({
  useTheme: (select: (state: typeof app) => unknown) => select(app),
}));
vi.mock("../../state/store", () => ({
  useLoki: (select: (state: typeof app) => unknown) => select(app),
}));
vi.mock("../../state/promptSync", () => ({ usePromptSync: app.view, syncPrompts: app.sync }));

const idle = { enabled: false, busy: false, status: "idle", message: "", backup: null, updatedAt: null };
const synced = { ...idle, enabled: true, status: "ok", backup: "snapshot-42", updatedAt: 1_800_000_000_000 };
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const replace = "以這台電腦的版本取代";

beforeEach(() => {
  app.desktop = true;
  app.session = { mode: "remote", url: "wss://example.test/v1/ws?token=private" };
  app.welcome = { can_configure: true, host_name: "書房" };
  app.theme = { id: "fox", built_in: false, personality: "private personality" };
  app.view.mockReturnValue(idle);
  app.open.mockResolvedValue(undefined);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("only inspects on open and when the current theme or session changes", () => {
  const { container, rerender } = render(<PromptSyncSection />);
  expect(app.sync.mock.calls).toEqual([["inspect"]]);
  expect(screen.getByText(/「編輯」.*「個性」/)).toBeTruthy();
  expect(container.textContent).not.toContain("private");
  expect(screen.queryByRole("textbox")).toBeNull();
  rerender(<PromptSyncSection />);
  app.theme = { ...app.theme, id: "owl" };
  rerender(<PromptSyncSection />);
  app.session = { ...app.session };
  rerender(<PromptSyncSection />);
  expect(app.sync.mock.calls).toEqual([["inspect"], ["inspect"], ["inspect"]]);
});

it("uses the paired host, requires opt-in, and shows the last update and backup", () => {
  const { rerender } = render(<PromptSyncSection />);
  const toggle = screen.getByRole("switch", { name: /書房/ });
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(screen.getByText(/每輪對話前.*先備份.*所有連線裝置/)).toBeTruthy();
  expect(screen.getByText(/清空伺服器的額外指示.*遠端伺服器/)).toBeTruthy();
  expect(button("立即同步").disabled).toBe(true);
  expect(screen.queryByRole("button", { name: replace })).toBeNull();
  fireEvent.click(toggle);
  app.view.mockReturnValue(synced);
  rerender(<PromptSyncSection />);
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  expect(screen.getByRole("status").textContent).toContain("已同步");
  expect(screen.getByText(/上次更新/).textContent).toContain(clock(synced.updatedAt));
  expect(screen.getByText("snapshot-42")).toBeTruthy();
  fireEvent.click(button("立即同步"));
  fireEvent.click(toggle);
  expect(app.sync.mock.calls).toEqual([["inspect"], ["enable"], ["now"], ["disable"]]);
});

it("only overwrites a conflict after confirming the target, both files and the backup", () => {
  const confirm = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true);
  vi.stubGlobal("confirm", confirm);
  app.view.mockReturnValue({ ...synced, status: "conflict", message: "伺服器已有其他修改" });
  render(<PromptSyncSection />);
  expect(screen.getByRole("alert").textContent).toContain("伺服器已有其他修改");
  expect(screen.queryByRole("button", { name: "立即同步" })).toBeNull();
  fireEvent.click(button(replace));
  expect(confirm).toHaveBeenCalledWith(expect.stringMatching(/書房.*personality\.md.*system_prompt\.md[\s\S]*備份.*所有連線裝置/));
  expect(app.sync.mock.calls).toEqual([["inspect"]]);
  fireEvent.click(button(replace));
  expect(app.sync.mock.calls).toEqual([["inspect"], ["overwrite"]]);
});

it("blocks concurrent changes and explains errors and incompatible servers", () => {
  app.session.url = "ws://example.test/v1/ws";
  app.view.mockReturnValue({ ...synced, busy: true });
  const { rerender } = render(<PromptSyncSection />);
  expect(screen.getByText(/未加密/)).toBeTruthy();
  expect(screen.getByRole<HTMLButtonElement>("switch").disabled).toBe(true);
  expect(button("立即同步").disabled).toBe(true);
  app.view.mockReturnValue({ ...synced, status: "error", message: "備份失敗，已停止同步" });
  rerender(<PromptSyncSection />);
  expect(screen.getByRole("alert").textContent).toContain("備份失敗，已停止同步");
  app.view.mockReturnValue({ ...idle, status: "unsupported", message: "伺服器不支援同步" });
  rerender(<PromptSyncSection />);
  expect(screen.getByText(/0\.3\.17/)).toBeTruthy();
  expect(screen.getByRole<HTMLButtonElement>("switch").disabled).toBe(true);
  expect(button("立即同步").disabled).toBe(true);
  expect(app.sync.mock.calls).toEqual([["inspect"]]);
});

it("does not expose sync state or actions to a non-admin or a browser", () => {
  app.welcome.can_configure = false;
  app.view.mockReturnValue({ ...synced, status: "conflict", message: "管理員資訊" });
  const { container, rerender } = render(<PromptSyncSection />);
  expect(screen.getByText(/書房.*管理權限/)).toBeTruthy();
  expect(screen.queryByRole("switch")).toBeNull();
  expect(screen.queryByRole("button")).toBeNull();
  expect(container.textContent).not.toMatch(/snapshot-42|管理員資訊/);
  app.desktop = false;
  app.welcome.can_configure = true;
  rerender(<PromptSyncSection />);
  expect(container.textContent).toBe("");
  expect(app.sync).not.toHaveBeenCalled();
});

it("explains embedded refresh and opens only the local data folder", () => {
  app.session = { mode: "embedded", url: "ws://127.0.0.1/v1/ws" };
  app.theme.built_in = true;
  app.view.mockReturnValue(synced);
  render(<PromptSyncSection />);
  expect(screen.getByText(/personality\.md.*system_prompt\.md（選用）/)).toBeTruthy();
  expect(screen.getByText(/內建伺服器.*每輪對話前.*自動重新讀取/)).toBeTruthy();
  expect(screen.queryByRole("switch")).toBeNull();
  expect(screen.queryByText("snapshot-42")).toBeNull();
  fireEvent.click(button("開啟本機資料夾"));
  expect(app.open).toHaveBeenCalledOnce();
  expect(app.sync.mock.calls).toEqual([["inspect"]]);
});

it("distinguishes a loopback server and keeps local folder failures separate", async () => {
  app.session.url = "ws://127.0.0.1:25654/v1/ws";
  app.open.mockRejectedValueOnce(new Error("private path"));
  const { container } = render(<PromptSyncSection />);
  expect(container.textContent).not.toMatch(/未加密|遠端伺服器/);
  fireEvent.click(button("開啟本機資料夾"));
  expect((await screen.findByRole("alert")).textContent).toContain("無法開啟本機資料夾");
  expect(container.textContent).not.toContain("private path");
  expect(app.sync.mock.calls).toEqual([["inspect"]]);
});
