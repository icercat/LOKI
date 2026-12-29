import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Session, WatchSettings } from "../../lib/platform";
import { RequestError } from "../../lib/socket";
import { useAudio } from "../../state/audioOptions";
import { useLoki } from "../../state/store";
import type { StressSnapshot } from "../../state/stress";
import { Settings } from "./Settings";
import { StressSection } from "./StressSection";

// Neither transport can reach a real GPU, model service or paired device.
const io = vi.hoisted(() => ({
  invoke: vi.fn(), request: vi.fn(), server: vi.fn(), settings: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => false, invoke: io.invoke }));
vi.mock("../../state/store", async original => ({
  ...await original<typeof import("../../state/store")>(), request: io.request,
}));
vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(),
  isDesktop: true, loadSettings: io.settings,
  onAvatarChanged: async () => () => {}, onWatchChanged: async () => () => {},
}));
vi.mock("./HostSection", () => ({ HostSection: () => null }));
vi.mock("./ModelSection", () => ({ ModelSection: () => null }));
vi.mock("./UpdateSection", () => ({ UpdateCountdown: () => null, UpdateSection: () => null }));

const local: Session = { mode: "embedded", url: "ws://127.0.0.1:12345", device_name: "test", token: "", error: null };
const remote: Session = { ...local, mode: "remote", url: "wss://one.test/v1/ws", token: "not-for-stress" };
const admin = { owner: false, can_configure: true, device_id: "one", host_name: "測試主機", device_name: "test" };
const watch: WatchSettings = {
  enabled: true, every_minutes: 5, host: remote.url, model: "vision-a", service: "private-endpoint",
};
const sample: StressSnapshot = {
  active: true, vram: { card: "GPU A", used_mb: 4096, total_mb: 8192, free_mb: 3800 },
  min_free_mb: 0, peak_used_mb: 8180,
  models: [
    { role: "聊天、指令審查", name: "Alpha", state: "ready", detail: "", vram_mb: 1536, source: "ollama" },
    { role: "朗讀", name: "Beta", state: "ready", detail: "", vram_mb: 480, source: "process" },
    { role: "聽寫", name: "Gamma", state: "ready", detail: "", vram_mb: 0, source: "delta" },
    { role: "記憶向量", name: "Delta", state: "skipped", detail: "非本機服務", vram_mb: null, source: null },
    { role: "看圖", name: "Eyes", state: "failed", detail: "記憶體不足", vram_mb: null, source: null },
  ],
};
const empty: StressSnapshot = { active: true, vram: null, min_free_mb: null, peak_used_mb: null, models: [] };
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const section = () => screen.getByRole("region", { name: "VRAM 壓力測試" });
const tick = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const start = async () => {
  fireEvent.click(button("開始測試"));
  await tick();
};
const pair = () => useLoki.setState({ session: remote, welcome: admin });
const localOps = () => io.invoke.mock.calls.map(([, args]) => args.value.op);
const serverOps = () => io.server.mock.calls.map(([command]) => command.op);

beforeEach(() => {
  vi.useFakeTimers();
  useLoki.setState({ session: local, link: "online", settingsOpen: true });
  useAudio.setState({ local: true, wake: false, system: true });
  io.settings.mockImplementation(async () => ({ mode: useLoki.getState().session?.mode, watch }));
  io.invoke.mockImplementation(async (_name, { value }) => ({ ...sample, active: value.op !== "stop" }));
  io.server.mockImplementation(async value => ({ ...empty, active: value.op !== "stop" }));
  io.request.mockImplementation(async message => {
    if (message.type === "settings.get") return { type: "settings.value", data: { text: "" } };
    if (message.type !== "settings.form") throw new Error("Unexpected request");
    const { action, value } = message.data;
    if (action === "read") return { type: "settings.form", data: { value: { watch: { ...watch, model: "wrong" } } } };
    if (action !== "vram_stress") throw new Error("Unexpected form");
    return { type: "settings.form", data: { value: await io.server(value) } };
  });
});

afterEach(async () => {
  cleanup();
  await tick();
  useLoki.setState(useLoki.getInitialState(), true);
  useAudio.setState(useAudio.getInitialState(), true);
  vi.useRealTimers();
  vi.resetAllMocks();
});

it.each(["embedded", "paired"])("offers only the local test to %s without exposing protected forms", async mode => {
  if (mode === "paired") useLoki.setState({ session: remote, welcome: { ...admin, can_configure: false } });
  render(<Settings />);
  await tick();
  fireEvent.click(button("進階設定"));
  await tick(6000);
  expect(screen.queryByLabelText("設定區段")).toBeNull();
  expect(screen.getAllByRole("article")).toHaveLength(1);
  expect(section().textContent).toContain(mode === "paired" ? "僅測試本機" : "內建伺服器");
  expect(io.invoke).not.toHaveBeenCalled();
  await start();
  expect(io.invoke).toHaveBeenCalledExactlyOnceWith("vram_stress", { value: {
    op: "start", id: expect.any(String), local_hearing: true, wake: false, system_voice: true,
  } });
  expect(section().getAttribute("data-update-busy")).toBe("true");
  fireEvent.click(button("主機與裝置"));
  await tick();
  expect(localOps()).toEqual(["start", "stop"]);
  expect(io.request).not.toHaveBeenCalled();
});

it("shows board snapshots separately from attributed usage, including zero, unknown and partial loads", async () => {
  render(<StressSection />);
  await start();
  const board = screen.getByRole("article", { name: "本機" });
  expect(board.textContent).toContain("GPU A");
  expect(board.textContent).toContain("目前可用3.71 GiB（3,800 MiB）");
  expect(board.textContent).toContain("觀測最低可用0 MiB");
  expect(board.textContent).toContain("觀測使用峰值7.99 GiB（8,180 MiB）");
  expect(board.textContent).toContain("模型未全數載入");
  const row = (name: string) => within(board).getByText(name).closest("li")!.textContent;
  expect(row("Alpha")).toContain("聊天、指令審查");
  expect(row("Alpha")).toContain("1.5 GiB（1,536 MiB）Ollama");
  expect(row("Beta")).toContain("480 MiB程序");
  expect(row("Gamma")).toContain("0 MiB載入差額估算");
  expect(row("Delta")).toMatch(/已略過.*無法量測.*非本機服務/);
  expect(row("Eyes")).toMatch(/載入失敗.*無法量測.*記憶體不足/);
  expect(section().textContent).toContain("OBS");
  expect(section().textContent).toContain("不保證");
  fireEvent.click(button("停止測試"));
  await tick(6000);
  expect(localOps()).toEqual(["start", "stop"]);
  expect(section().getAttribute("data-update-busy")).toBe("false");
  expect(board.textContent).toContain("上次可用");
});

it("places the test below remote admin settings and polls both sides with one fresh id", async () => {
  pair();
  render(<StrictMode><Settings /></StrictMode>);
  await tick();
  fireEvent.click(button("進階設定"));
  await tick();
  expect(screen.getByLabelText("設定區段").compareDocumentPosition(section()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(io.server).not.toHaveBeenCalled();
  expect(screen.getAllByRole("article")).toHaveLength(2);
  useAudio.setState({ local: false, wake: true, system: false });
  await start();
  const { id } = io.invoke.mock.calls[0]![1].value;
  expect(io.invoke).toHaveBeenCalledExactlyOnceWith("vram_stress", { value: {
    op: "start", id, local_hearing: false, wake: true, system_voice: false,
  } });
  expect(io.server).toHaveBeenCalledExactlyOnceWith({ op: "start", id, vision_model: "vision-a" });
  expect(screen.getByRole("article", { name: "伺服器" }).textContent).toContain("沒有顯示卡資料");
  await tick(2999);
  expect(serverOps()).toEqual(["start"]);
  await tick(1);
  expect(io.server).toHaveBeenLastCalledWith({ op: "poll", id });
  expect(io.invoke).toHaveBeenLastCalledWith("vram_stress", { value: { op: "poll", id } });
  fireEvent.click(button("停止測試"));
  await tick(6000);
  expect(io.server).toHaveBeenLastCalledWith({ op: "stop", id });
  expect(io.invoke).toHaveBeenLastCalledWith("vram_stress", { value: { op: "stop", id } });
  await start();
  expect(io.server.mock.calls.at(-1)![0].id).not.toBe(id);
});

it.each([
  [{ enabled: false, game: true }, null],
  [{ local_vision: true }, null],
  [{ host: "wss://other.test/v1/ws" }, null],
  [{ game: true, model: "" }, ""],
  [{ game: true, model: "game-vision" }, "game-vision"],
] as const)("limits the server vision override using saved settings %o", async (change, expected) => {
  pair();
  render(<StressSection watch={{ ...watch, ...change }} />);
  await start();
  expect(io.server).toHaveBeenCalledExactlyOnceWith({ op: "start", id: expect.any(String), vision_model: expected });
});

it("keeps local readings live when an old server rejects the form", async () => {
  pair();
  io.server.mockRejectedValueOnce(new RequestError("settings_failed", "private diagnostic"));
  render(<StressSection watch={watch} />);
  await start();
  await tick(6000);
  expect(localOps()).toEqual(["start", "poll", "poll"]);
  expect(serverOps()).toEqual(["start"]);
  expect(screen.getByRole("alert").textContent).toContain("舊版");
  expect(section().textContent).not.toContain("private diagnostic");
});

it("still tests the server on local failure and stops polling an expired session", async () => {
  pair();
  io.invoke.mockRejectedValueOnce("private diagnostic");
  io.server.mockResolvedValueOnce(sample).mockResolvedValueOnce({ ...empty, active: false });
  render(<StressSection watch={watch} />);
  await start();
  expect(screen.getByRole("alert").textContent).toContain("本機");
  expect(section().textContent).not.toContain("private diagnostic");
  await tick(9000);
  expect(serverOps()).toEqual(["start", "poll"]);
  expect(localOps()).toEqual(["start"]);
  expect(button("開始測試").disabled).toBe(false);
  expect(section().getAttribute("data-update-busy")).toBe("false");
  expect(screen.getByRole("article", { name: "伺服器" }).textContent).toContain("最後觀測");
});

it("stops after a slow start and keeps the updater blocked through cleanup", async () => {
  let finish!: (value: StressSnapshot) => void;
  io.invoke.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  render(<StressSection />);
  await start();
  fireEvent.click(button("停止測試"));
  await tick(6000);
  expect(localOps()).toEqual(["start"]);
  expect(section().getAttribute("data-update-busy")).toBe("true");
  finish(sample);
  await tick(6000);
  expect(localOps()).toEqual(["start", "stop"]);
  expect(section().getAttribute("data-update-busy")).toBe("false");
});

it("keeps the two boards separate and follows loading, eviction and missing measurements", async () => {
  pair();
  const model = { role: "看圖", name: "Vision", detail: "", vram_mb: null, source: null };
  io.server.mockResolvedValueOnce({
    ...empty, vram: { card: "GPU B", total_mb: 4096, used_mb: 3200, free_mb: 810 },
    models: [{ ...model, state: "queued" }],
  }).mockResolvedValueOnce({ ...empty, models: [{ ...model, state: "loading" }] })
    .mockResolvedValueOnce({
      ...empty, min_free_mb: 71, peak_used_mb: 4000,
      models: [{ ...model, state: "evicted", detail: "常駐清單已找不到模型" }],
    });
  render(<StressSection watch={watch} />);
  await start();
  const server = screen.getByRole("article", { name: "伺服器" });
  expect(server.textContent).toContain("GPU B");
  expect(server.textContent).toContain("810 MiB");
  expect(server.textContent).toContain("排隊中");
  await tick(3000);
  expect(server.textContent).toContain("載入中");
  await tick(3000);
  expect(server.textContent).toContain("常駐清單已找不到模型");
  expect(server.textContent).toContain("目前可用無資料");
  expect(server.textContent).toContain("觀測最低可用71 MiB");
  expect(server.textContent).toContain("無法量測");
  expect(screen.getByRole("article", { name: "本機" }).textContent).toContain("GPU A");
});

it("resumes polling on the same pairing only within the lease and never restarts automatically", async () => {
  pair();
  render(<StressSection watch={watch} />);
  await start();
  const id = io.server.mock.calls[0]![0].id;
  act(() => useLoki.setState({ link: "offline" }));
  await tick(6000);
  expect(screen.getByRole("alert").textContent).toContain("暫時失聯");
  expect(serverOps()).toEqual(["start"]);
  act(() => useLoki.setState({ link: "online", welcome: { ...admin } }));
  await tick(3000);
  expect(io.server).toHaveBeenLastCalledWith({ op: "poll", id });
  act(() => useLoki.setState({ link: "offline" }));
  await tick(60_000);
  expect(screen.getByRole("alert").textContent).toContain("60 秒");
  act(() => useLoki.setState({ link: "online" }));
  await tick(6000);
  expect(serverOps()).toEqual(["start", "poll"]);
  expect(localOps().at(-1)).toBe("poll");
});

it("discards an old start response after replacing the connection even at the same URL", async () => {
  pair();
  let finish!: (snapshot: StressSnapshot) => void;
  io.server.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  render(<StressSection watch={watch} />);
  await start();
  const old = io.server.mock.calls[0]![0].id;
  act(() => useLoki.setState({ session: { ...remote, token: "different-session" } }));
  await tick();
  await start();
  finish(sample);
  await tick(3000);
  expect(serverOps()).toEqual(["start", "start", "poll"]);
  expect(io.server.mock.calls.slice(1).every(([cmd]) => cmd.id !== old)).toBe(true);
  expect(screen.getByRole("article", { name: "伺服器" }).textContent).not.toContain("GPU A");
});

it("never overlaps polls and orders release after a pending request on unmount", async () => {
  pair();
  const view = render(<StressSection watch={watch} />);
  await start();
  let finish!: (snapshot: StressSnapshot) => void;
  io.server.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await tick(12000);
  expect(serverOps()).toEqual(["start", "poll"]);
  expect(localOps()).toHaveLength(5);
  view.unmount();
  finish(sample);
  await tick(9000);
  expect(serverOps()).toEqual(["start", "poll", "stop"]);
  expect(localOps().at(-1)).toBe("stop");
});

it.each(["switch", "revoke", "close", "pagehide"])("ends the run on %s and never hands the id to another host", async change => {
  pair();
  render(<StressSection watch={watch} />);
  await start();
  act(() => {
    if (change === "switch") useLoki.setState({ session: { ...remote, url: "wss://two.test" } });
    if (change === "revoke") useLoki.setState({ welcome: { ...admin, can_configure: false } });
    if (change === "close") useLoki.setState({ settingsOpen: false });
    if (change === "pagehide") window.dispatchEvent(new Event("pagehide"));
  });
  await tick(6000);
  expect(localOps()).toEqual(["start", "stop"]);
  expect(serverOps()).toEqual(change === "close" || change === "pagehide" ? ["start", "stop"] : ["start"]);
  expect(section().getAttribute("data-update-busy")).toBe("false");
});
