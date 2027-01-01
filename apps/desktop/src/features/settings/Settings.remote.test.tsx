import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Settings } from "./Settings";
import { version as clientVersion } from "../../../package.json";
import type { WatchSettings } from "../../lib/platform";

const state = vi.hoisted(() => ({
  gameWithoutWindow: false,
  changed: null as ((watch: WatchSettings) => void) | null,
  link: "online",
  turns: [],
  status: { version: "0.2.97" },
  session: { mode: "remote", url: "wss://example.test" },
  welcome: { can_configure: true, device_id: "test-id", host_name: "書房" },
}));
const request = vi.hoisted(() => vi.fn());
const lookNow = vi.hoisted(() => vi.fn());
const onLooked = vi.hoisted(() => vi.fn(async (_handler: (look: unknown) => void) => () => undefined));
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
  gpuReport: async () => ({ nvml: null, windows: [], problem: null }),
  loadSettings: async () => ({
    mode: "remote",
    remote_url: "wss://example.test",
    avatar: { shown: true, size: 150, roams: true },
    voice: { kind: "off", base_url: "" },
    watch: { enabled: false, game: state.gameWithoutWindow, target: null, every_minutes: 5, model: "", service: "", host: "" },
  }),
  helperStatus: async () => ({ offered: true, installed: false, bytes: 514555811, bytes_here: 0, installing: false, vram_mb: 0, problem: null }),
  loadLastLook,
  lookNow,
  onLooked,
  onWatchChanged: async (changed: (watch: WatchSettings) => void) => {
    state.changed = changed;
    return () => { if (state.changed === changed) state.changed = null; };
  },
  gameWindows: async () => [[[42, 7], "Trial Game"]],
  setWatch,
}));

afterEach(() => {
  cleanup();
  setWatch.mockClear();
  lookNow.mockReset();
  onLooked.mockClear();
  loadLastLook.mockClear();
  request.mockReset();
  state.welcome.can_configure = true;
  state.link = "online";
  state.gameWithoutWindow = false;
});

it.each(["game", "desktop"])("lets a user recover the watch switch after losing a game handle (%s)", async scope => {
  state.gameWithoutWindow = true;
  request.mockResolvedValue({ type: "settings.form", data: { value: {
    model: { kind: "openai_compatible", model: "vision", base_url: "http://127.0.0.1:11434/v1", key_url: null },
  } } });
  const { unmount } = render(<Settings />);
  await screen.findByText("伺服器 · 書房");
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  const toggle = () => screen.getByRole<HTMLButtonElement>("switch", { name: /定時看螢幕/ });
  expect(toggle().disabled).toBe(false);
  fireEvent.click(toggle());
  expect(screen.getByRole("button", { name: "開啟遊戲查看" }).hasAttribute("disabled")).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(setWatch).not.toHaveBeenCalled();
  fireEvent.click(toggle());
  if (scope === "game") {
    const picker = screen.getByLabelText("只看指定的遊戲視窗");
    await waitFor(() => expect(picker.textContent).toContain("Trial Game"));
    fireEvent.change(picker, { target: { value: "42:7" } });
    expect(setWatch).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "開啟遊戲查看" }));
  } else {
    fireEvent.click(screen.getByRole("button", { name: "改看整個桌面並開啟" }));
  }
  await waitFor(() => expect(toggle().getAttribute("aria-checked")).toBe("true"));
  expect(setWatch).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    enabled: true, game: scope === "game", target: scope === "game" ? [42, 7] : null,
    service: "http://127.0.0.1:11434/v1", host: "wss://example.test",
  }));
  const saved = setWatch.mock.calls[0]![0] as WatchSettings;
  act(() => state.changed?.(saved));
  fireEvent.click(screen.getByRole("button", { name: "模型" }));
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  expect(toggle().getAttribute("aria-checked")).toBe("true");
  fireEvent.click(toggle());
  await waitFor(() => expect(toggle().getAttribute("aria-checked")).toBe("false"));
  expect(setWatch).toHaveBeenLastCalledWith(expect.objectContaining({ enabled: false }));
  unmount();
});

it("keeps the local release visible and distinguishes the connected server without admin access", async () => {
  state.welcome.can_configure = false;
  const { rerender } = render(<Settings />);
  expect(screen.getByTitle("Loki 用戶端版本").textContent).toBe("v" + clientVersion);
  expect(await screen.findByText("已連線的伺服器版本 v0.2.97")).toBeTruthy();
  state.link = "offline";
  rerender(<Settings />);
  expect(screen.queryByText(/已連線的伺服器版本/)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "語音" }));
  expect(screen.getByTitle("Loki 用戶端版本").textContent).toBe("v" + clientVersion);
});

it("allows an ordinary client to open local diagnostics without server administration", async () => {
  state.welcome.can_configure = false;
  try {
    render(<Settings />);
    fireEvent.click(await screen.findByRole("button", { name: "除錯主控台" }));
    expect(await screen.findByText("Debug Console")).toBeTruthy();
    expect(await screen.findByText("更新本機讀數")).toBeTruthy();
    expect(screen.queryByText(/變更會影響這台伺服器/)).toBeNull();
  } finally {
    state.welcome.can_configure = true;
  }
});

it("saves custom model limits on the authorized remote host only and requests a restart", async () => {
  const limits = { context_tokens: 32768, max_output_tokens: 2048 };
  const model = { kind: "openai_compatible", model: "test", base_url: "http://127.0.0.1:11434/v1",
    key_url: null, limits, token_defaults: { openai_compatible: limits } };
  const next = { ...limits, max_output_tokens: 4096 };
  request.mockImplementation(async ({ data }) => {
    const value = data.action === "models" ? ["test"] : data.action === "capabilities" ? {}
      : { model: data.action === "save" ? { ...model, limits: next } : model };
    return { type: "settings.form", data: { value } };
  });
  render(<Settings />);
  const output = await screen.findByLabelText<HTMLInputElement>(/輸出上限/);
  fireEvent.change(output, { target: { value: "4096" } });
  const submit = screen.getByRole<HTMLButtonElement>("button", { name: "套用" });
  await waitFor(() => expect(submit.disabled).toBe(false));
  fireEvent.click(submit);
  await screen.findByText("重新啟動套用");
  expect(request).toHaveBeenCalledWith({ type: "settings.form", data: {
    action: "save", value: { section: "model", previous: model, change: {
      kind: model.kind, base_url: model.base_url, model: model.model, api_key: null, limits: next,
    } },
  } }, expect.anything());
  expect(output.value).toBe("4096");
});

it("shows the same host forms to an authorized remote desktop", async () => {
  const forms = {
    model: { kind: "scripted", model: "", base_url: "", key_url: null },
    files: { folders: ["/srv/data"], write: false },
  };
  request.mockResolvedValue({ type: "settings.form", data: { value: forms } });
  render(<Settings />);
  expect(await screen.findByText("伺服器 · 書房")).toBeTruthy();
  for (const name of ["模型", "記憶與知識", "語音", "搜尋", "檔案", "執行指令", "看螢幕", "主機與裝置"]) {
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
  expect(screen.getByRole("button", { name: "直播聊天室" })).toBeTruthy();
  expect(request).not.toHaveBeenCalledWith(expect.objectContaining({ type: "settings.form" }), expect.anything());
});

it("shows pairing instructions and all grant commands even without a device ID", async () => {
  state.welcome.can_configure = false;
  const previous = state.link;
  state.link = "refused";
  try {
    render(<Settings />);
    expect(await screen.findByText("device list")).toBeTruthy();
    expect(screen.getByText("config set server.settings_device 裝置ID")).toBeTruthy();
    expect(screen.getByText("restart")).toBeTruthy();
    expect(screen.getByText(".\\loki-server.exe device list")).toBeTruthy();
    expect(screen.getByText("如何取得 Loki 配對權杖？")).toBeTruthy();
    expect(screen.queryByText(/server.settings_device test-id/)).toBeNull();
    expect(screen.queryByText(/請更新伺服器至 0.3.2/)).toBeNull();
  } finally {
    state.link = previous;
  }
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
  fireEvent.change(screen.getByLabelText("辨識遊戲"), { target: { value: "genshin" } });
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({
    game_title: "genshin", target: [42, 7], enabled: false,
  })));
  fireEvent.click(screen.getByRole("switch", { name: /定時看螢幕/ }));
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({
    game: true, game_title: "genshin", target: [42, 7], enabled: true, commentary: ["roast", "helpful"],
  })));
});

it("separates an empty manual reply from an automatic reply below the threshold", async () => {
  const model = { kind: "openai_compatible", model: "eyes", base_url: "http://127.0.0.1:11434/v1", key_url: null };
  request.mockResolvedValue({ type: "settings.form", data: { value: { model } } });
  const look = { at: Date.now(), took_ms: 24300, picture: null };
  const debug = { route: "server", model: "eyes", frames: 1, capture_ms: 32, request_ms: 24268, captured_at: look.at, picture_id: "75abc", previous_picture_id: "887bc" };
  loadLastLook.mockResolvedValueOnce({
    ...look, outcome: { kind: "quiet" },
    debug: { ...debug, manual: false, report: { decision: "below_threshold", characters: 14, score: 2, threshold: 4 } },
  });
  lookNow.mockResolvedValueOnce({
    ...look, outcome: { kind: "failed", text: "模型回傳了空白正文，請確認模型支援看圖。" },
    debug: { ...debug, manual: true, report: { decision: "empty", characters: 0, receipt: { model: "eyes", jpeg_bytes: 3000, picture_id: "75abc", model_ms: 24040 } } },
  });
  render(<Settings />);
  await screen.findByText("伺服器 · 書房");
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  fireEvent.click(await screen.findByText("查看診斷 · 自動 · Server"));
  expect(screen.getByText("模型回覆未達主動搭話門檻")).toBeTruthy();
  expect(screen.getByText(/2 \/ 10\s+搭話門檻 4/)).toBeTruthy();
  expect(screen.getByText("2 / 10 分")).toBeTruthy();
  expect(screen.getByText("本次門檻 4 分")).toBeTruthy();
  const cutoff = screen.getByRole("combobox", { name: "主動搭話門檻" });
  fireEvent.change(cutoff, { target: { value: "0" } });
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({ threshold: 0 })));
  fireEvent.change(cutoff, { target: { value: "10" } });
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({ threshold: 10 })));
  fireEvent.change(cutoff, { target: { value: "auto" } });
  await waitFor(() => expect(setWatch).toHaveBeenCalledWith(expect.objectContaining({ threshold: null })));
  fireEvent.click(screen.getByRole("button", { name: "現在看一次" }));
  expect(await screen.findByText(/模型回傳了空白正文/)).toBeTruthy();
  expect(screen.getByText("查看診斷 · 手動 · Server")).toBeTruthy();
  expect(screen.getByText(/24\.3 秒/)).toBeTruthy();
  expect(screen.getByText(/24268 ms/)).toBeTruthy();
  expect(screen.getByText(/Server 已收到 3,000 位元組的截圖，模型服務在 24040 ms 後回應/)).toBeTruthy();
  expect(screen.getByText(/正文\s+0 字/)).toBeTruthy();
  expect(screen.getByText(/Server 圖片.*與本次截圖一致/)).toBeTruthy();
  expect(screen.getByText(/上次圖片.*兩張內容不同/)).toBeTruthy();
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

it("offers the local wake model on remote clients without settings access", async () => {
  state.welcome.can_configure = false;
  render(<Settings />);
  fireEvent.click(await screen.findByRole("button", { name: "語音" }));
  expect(await screen.findByRole("button", { name: "下載本機喚醒元件（515 MB）" })).toBeTruthy();
  expect(screen.getByRole<HTMLButtonElement>("switch", { name: "喂 Loki" }).disabled).toBe(true);
  expect(screen.queryByRole("radio", { name: "ChatGPT" })).toBeNull();
  expect(request).not.toHaveBeenCalledWith(expect.objectContaining({ type: "settings.form" }), expect.anything());
});

it("keeps the current preview when the previous D drive result loads late", async () => {
  const model = { kind: "openai_compatible", model: "eyes", base_url: "http://127.0.0.1:11434/v1" };
  request.mockResolvedValue({ type: "settings.form", data: { value: { model } } });
  let finish = () => {};
  loadLastLook.mockImplementationOnce(() => new Promise((resolve) => {
    finish = () => resolve({ at: 1000, took_ms: 5, picture: "old", outcome: { kind: "said", text: "D 槽還有 150 GB" } });
  }));
  render(<Settings />);
  await screen.findByText("伺服器 · 書房");
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  await waitFor(() => expect(onLooked).toHaveBeenCalled());
  const receive = onLooked.mock.calls[0]![0];
  act(() => receive({ at: 2000, took_ms: 2, picture: "new", outcome: { kind: "unchanged" } }));
  await act(async () => { finish(); });
  expect(screen.getByAltText("本次擷取的畫面，未送模型").getAttribute("src")).toBe("new");
  expect(screen.queryByText(/150 GB/)).toBeNull();
  expect(screen.getByText(/已更新預覽，未送模型/)).toBeTruthy();
});

it("saves the host's screen memory preference separately from device capture", async () => {
  const model = { kind: "scripted", model: "", base_url: "" };
  let enabled = false;
  request.mockImplementation(async ({ data }) => {
    if (data.action !== "remark_memory") return { type: "settings.form", data: { value: { model } } };
    if (data.value) {
      expect(data.value.previous).toBe(enabled);
      enabled = data.value.enabled;
    }
    return { type: "settings.form", data: { value: { available: true, enabled } } };
  });
  render(<Settings />);
  await screen.findByText("伺服器 · 書房");
  fireEvent.click(screen.getByRole("button", { name: "看螢幕" }));
  const toggle = await screen.findByRole<HTMLButtonElement>("switch", { name: "將主動搭話寫入長期記憶" });
  await waitFor(() => expect(toggle.disabled).toBe(false));
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("true"));
  expect(enabled).toBe(true);
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("false"));
  expect(enabled).toBe(false);
  expect(setWatch).not.toHaveBeenCalled();
});

it("keeps screen memory read-only without permission and never requests protected data", async () => {
  state.welcome.can_configure = false;
  render(<Settings />);
  fireEvent.click(await screen.findByRole("button", { name: "看螢幕" }));
  const toggle = await screen.findByRole<HTMLButtonElement>("switch", { name: "將主動搭話寫入長期記憶" });
  expect(toggle.disabled).toBe(true);
  expect(request).not.toHaveBeenCalledWith(expect.objectContaining({ type: "settings.form" }), expect.anything());
});

it("saves compression immediately on the remote host without restarting or editing the model", async () => {
  const before = { enabled: true, threshold: 80 };
  const next = { enabled: true, threshold: 65 };
  request.mockImplementation(async ({data}) => ({type: "settings.form", data: { value:
    data.action === "context_compression" ? data.value?.next ?? before :
    { model: { kind: "scripted", model: "", base_url: "", key_url: null } },
  }}));
  render(<Settings />);
  const slider = await screen.findByRole<HTMLInputElement>("slider", { name: "壓縮門檻" });
  expect(slider.value).toBe("80");
  fireEvent.change(slider, { target: { value: "65" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存壓縮設定" }));
  await screen.findByText(/下一次建立上下文時生效/);
  expect(request).toHaveBeenCalledWith({ type: "settings.form", data: {
    action: "context_compression", value: { previous: before, next },
  } }, expect.anything());
  fireEvent.click(screen.getByRole("switch", { name: "自動壓縮長對話" }));
  expect(screen.queryByRole("slider", { name: "壓縮門檻" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "儲存壓縮設定" }));
  await screen.findByText(/下一次建立上下文時生效/);
  expect(request).toHaveBeenCalledWith({ type: "settings.form", data: {
    action: "context_compression", value: { previous: next, next: { ...next, enabled: false } },
  } }, expect.anything());
  expect(screen.queryByText("重新啟動套用")).toBeNull();
});
