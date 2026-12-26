import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Settings } from "./Settings";

const state = vi.hoisted(() => ({
  session: { mode: "remote", url: "wss://example.test" },
  welcome: { can_configure: true, device_id: "test-id", host_name: "書房" },
}));
const request = vi.hoisted(() => vi.fn());
const lookNow = vi.hoisted(() => vi.fn());
const loadLastLook = vi.hoisted(() => vi.fn(async (): Promise<unknown> => null));
const setWatch = vi.hoisted(() => vi.fn(async (watch: object) => ({ ...watch, host: "wss://example.test" })));
vi.mock("../../state/store", async (original) => ({
  ...await original<typeof import("../../state/store")>(),
  useLoki: Object.assign((select: (s: typeof state) => unknown) => select(state), { subscribe: () => () => {}, getState: () => state }),
  request,
}));
vi.mock("../../lib/platform", async (original) => ({
  ...await original<typeof import("../../lib/platform")>(),
  isDesktop: true,
  loadSettings: async () => ({
    mode: "remote",
    remote_url: "wss://example.test",
    avatar: { shown: true, size: 150, roams: true },
    watch: { enabled: false, every_minutes: 5, model: "", service: "", host: "" },
  }),
  loadLastLook,
  lookNow,
  onLooked: async () => () => undefined,
  onWatchChanged: async () => () => undefined,
  gameWindows: async () => [[[42, 7], "Trial Game"]],
  setWatch,
}));

afterEach(() => {
  cleanup();
  setWatch.mockClear();
  lookNow.mockReset();
  loadLastLook.mockClear();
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

it("lets a remote desktop watch its own screen with the server's model", async () => {
  const forms = {
    model: { kind: "openai_compatible", model: "eyes", base_url: "http://127.0.0.1:11434/v1", key_url: null },
  };
  request.mockResolvedValue({ type: "settings.form", data: { value: forms } });
  render(<Settings />);
  expect(await screen.findByText("伺服器 · 書房")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  expect(await screen.findByText(/截圖會傳給伺服器 書房 上的 eyes/)).toBeTruthy();
  expect(screen.getByRole("switch", { name: /定時看螢幕/ }).getAttribute("aria-checked")).toBe("false");
  fireEvent.click(screen.getByRole("switch", { name: /定時看螢幕/ }));
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({
    enabled: true, service: "http://127.0.0.1:11434/v1",
  })));
  await waitFor(() => expect(screen.getByRole("switch", { name: /定時看螢幕/ }).getAttribute("aria-checked")).toBe("true"));
});

it("explains how the connected device gets permission and never requests protected data", async () => {
  state.welcome.can_configure = false;
  render(<Settings />);
  await waitFor(() => expect(screen.getByText(/server.settings_device test-id/)).toBeTruthy());
  expect(screen.queryByRole("button", { name: "模型" })).toBeNull();
  expect(request).not.toHaveBeenCalledWith(expect.objectContaining({ type: "settings.form" }), expect.anything());
});

it("requires a new opt-in for a selected game and sends the chosen style", async () => {
  const model = { kind: "openai_compatible", model: "eyes", base_url: "http://localhost/v1", key_url: null };
  request.mockResolvedValue({ type: "settings.form", data: { value: { model } } });
  render(<Settings />);
  await screen.findByText("伺服器 · 書房");
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  const normal = await screen.findByRole("checkbox", { name: "偶爾說話" }) as HTMLInputElement;
  expect(normal.checked).toBe(true);
  expect(normal.disabled).toBe(true);
  fireEvent.click(screen.getByRole("checkbox", { name: "嘴我一下" }));
  await waitFor(() => expect(normal.disabled).toBe(false));
  fireEvent.click(screen.getByRole("checkbox", { name: "給建議" }));
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({
    commentary: ["normal", "roast", "helpful"],
  })));
  fireEvent.click(normal);
  await waitFor(() => expect(normal.checked).toBe(false));
  fireEvent.click(screen.getByRole("switch", { name: "遊戲吐槽" }));
  fireEvent.click(await screen.findByText("重新整理視窗清單"));
  await screen.findByText("Trial Game");
  fireEvent.change(screen.getByLabelText("遊戲視窗"), { target: { value: "42:7" } });
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({
    game: true, target: [42, 7], enabled: false, commentary: ["roast", "helpful"],
  })));
  fireEvent.click(screen.getByRole("switch", { name: /定時看螢幕/ }));
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({
    game: true, target: [42, 7], enabled: true, commentary: ["roast", "helpful"],
  })));
});

it("separates an empty manual reply from an automatic reply below the threshold", async () => {
  const model = { kind: "openai_compatible", model: "eyes", base_url: "http://127.0.0.1:11434/v1", key_url: null };
  request.mockResolvedValue({ type: "settings.form", data: { value: { model } } });
  const look = { at: Date.now(), took_ms: 24300, picture: null };
  const debug = { route: "server", model: "eyes", frames: 1, capture_ms: 32, request_ms: 24268 };
  loadLastLook.mockResolvedValueOnce({
    ...look, outcome: { kind: "quiet" },
    debug: { ...debug, manual: false, report: { decision: "below_threshold", characters: 14, score: 2, threshold: 4 } },
  });
  lookNow.mockResolvedValueOnce({
    ...look, outcome: { kind: "failed", text: "模型回傳了空白正文，請確認模型支援看圖。" },
    debug: { ...debug, manual: true, report: { decision: "empty", characters: 0, receipt: { model: "eyes", jpeg_bytes: 3000, model_ms: 24040 } } },
  });
  render(<Settings />);
  await screen.findByText("伺服器 · 書房");
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  fireEvent.click(await screen.findByText("查看診斷 · 自動 · Server"));
  expect(screen.getByText("模型回覆未達主動搭話門檻")).toBeTruthy();
  expect(screen.getByText(/2 \/ 10\s+搭話門檻 4/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "現在看一次" }));
  expect(await screen.findByText(/模型回傳了空白正文/)).toBeTruthy();
  expect(screen.getByText("查看診斷 · 手動 · Server")).toBeTruthy();
  expect(screen.getByText(/24\.3 秒/)).toBeTruthy();
  expect(screen.getByText(/24268 ms/)).toBeTruthy();
  expect(screen.getByText(/Server 已收到 3,000 位元組的截圖，模型服務在 24040 ms 後回應/)).toBeTruthy();
  expect(screen.getByText(/正文\s+0 字/)).toBeTruthy();
  expect(screen.queryByText(/搭話門檻 4/)).toBeNull();
});

it("probes a model only on request and reuses the verified labels in the screen selector", async () => {
  const model = { kind: "openai_compatible", model: "eyes", base_url: "http://127.0.0.1:11434/v1", key_url: null };
  const measured = vi.fn();
  request.mockImplementation(async ({ data }) => {
    const answer = (value: unknown) => ({ type: "settings.form", data: { value } });
    if (data.action === "models") return answer(["eyes", "second"]);
    if (data.action === "capabilities") return answer({
      eyes: { capabilities: ["vision", "tools"], vram: null, digest: "local-rev" },
      second: { capabilities: [], vram: null, error: 500 },
    });
    if (data.action === "probe_model") {
      measured(data.value);
      return answer({ verified: ["vision", "tools"], issues: { video: "HTTP 400" }, elapsed_ms: 2300 });
    }
    return answer({ model });
  });
  render(<Settings />);
  await screen.findByText("伺服器 · 書房");
  expect(await screen.findByText(/eyes.*宣告 看圖 · 工具/, {}, { timeout: 4000 })).toBeTruthy();
  expect(measured).not.toHaveBeenCalled();
  expect(screen.getByText(/second.*讀取失敗 HTTP 500/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "實測這個模型" }));
  expect(await screen.findByText(/eyes.*實測 看圖 · 工具.*未確認 影片/)).toBeTruthy();
  expect(measured).toHaveBeenCalledWith(expect.objectContaining({ model: "eyes", base_url: model.base_url, embedding: false }));
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  expect(await screen.findByText(/沿用聊天模型.*eyes.*實測 看圖 · 工具/, {}, { timeout: 4000 })).toBeTruthy();
  expect(measured).toHaveBeenCalledTimes(1);
}, 12000);
