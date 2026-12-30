import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Timer } from "../../genui/Timer";
import type { HostStatus } from "../../protocol/HostStatus";
import type { TurnView } from "../../protocol/TurnView";
import { useHearing } from "../../state/hearing";
import { useSpeech } from "../../state/speech";
import { useLoki } from "../../state/store";
import { followUpdateActivity, UpdateActivity } from "../../state/updateActivity";
import { VoiceSamples } from "./ReadingLanguage";
import { SearchSection } from "./SearchSection";
import { Settings } from "./Settings";
import { ToolsSection } from "./ToolsSection";
import { UpdateNotice, UpdateSection, type Snapshot } from "./UpdateSection";

const shell = vi.hoisted(() => ({
  desktop: true, invoke: vi.fn(), listen: vi.fn(), stop: vi.fn(), settings: vi.fn(), serverCall: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: shell.invoke, isTauri: () => false }));
vi.mock("@tauri-apps/api/event", () => ({ listen: shell.listen }));
vi.mock("./HostForms", async original => ({
  ...await original<typeof import("./HostForms")>(),
  serverCall: shell.serverCall,
}));
vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(),
  get isDesktop() { return shell.desktop; },
  loadSettings: shell.settings,
  findHosts: async () => [],
  previewLocalVoice: () => new Promise(() => {}),
  onAvatarChanged: async () => () => {},
  onWatchChanged: async () => () => {},
}));

const idle: Snapshot = {
  current: "0.3.19", available: null, automatic: true, rapid_checks: false, channel: "stable", phase: "idle",
  reason: null, last_checked: null, install_at: null, snooze_until: null, supported: true,
};
const ready: Snapshot = { ...idle, phase: "ready", available: "0.3.20" };
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const listener = (event: string) => shell.listen.mock.calls.findLast(([name]) => name === event)![1];
const changed = (payload: Snapshot) => act(() => { listener("update-changed")({ payload }); });
let stopActivity: (() => void) | undefined;

beforeEach(() => {
  shell.desktop = true;
  vi.stubGlobal("navigator", { platform: "Win32", userAgent: "" });
  shell.listen.mockResolvedValue(shell.stop);
  shell.invoke.mockResolvedValue(idle);
  // The local updater must remain reachable while other settings are still loading.
  shell.settings.mockImplementation(() => new Promise(() => {}));
});
afterEach(async () => {
  stopActivity?.();
  stopActivity = undefined;
  cleanup();
  await Promise.resolve();
  useHearing.setState({ phase: "idle" });
  useSpeech.setState({ turnId: null });
  useLoki.setState(useLoki.getInitialState(), true);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.resetAllMocks();
});

it.each(["embedded", "remote"] as const)("offers local updates without host privileges in %s mode", async mode => {
  useLoki.setState({
    settingsOpen: true, link: "online", status: { version: "0.3.11" } as HostStatus,
    session: { mode, url: "", token: "", device_name: "", error: null },
  });
  render(<Settings />);
  fireEvent.click(button("更新"));
  await screen.findByText("目前版本 v0.3.19");
  expect(screen.getByText(/這台電腦的 Loki 用戶端和內建主機/)).toBeTruthy();
  expect(!!screen.queryByText(/伺服器版本 v0.3.11（唯讀）/)).toBe(mode === "remote");
  act(() => useLoki.setState({ link: "offline" }));
  expect(screen.queryByText(/伺服器版本/)).toBeNull();
  expect(shell.invoke).toHaveBeenCalledExactlyOnceWith("update_status");
});

it.each([["Win32", false], ["MacIntel", true]] as const)("skips update IPC on %s with desktop=%s", async (platform, desktop) => {
  shell.desktop = desktop;
  vi.stubGlobal("navigator", { platform, userAgent: "" });
  stopActivity = followUpdateActivity();
  await act(async () => { render(<><Settings /><UpdateNotice /></>); });
  expect(screen.queryByRole("button", { name: "更新" })).toBeNull();
  expect(shell.invoke).not.toHaveBeenCalled();
  expect(shell.listen).not.toHaveBeenCalled();
});

it("explains a failed local startup and never initiates a downgrade from the webview", async () => {
  shell.invoke.mockResolvedValue({ ...idle,
    recovery: { previous: "0.3.23", note: "內建主機未就緒", healthy: false },
  });
  render(<UpdateSection />);
  expect(await screen.findByText(/上次可用版本 v0.3.23/)).toBeTruthy();
  expect(screen.getByText("內建主機未就緒")).toBeTruthy();
  expect(screen.getByText(/Windows 開始選單/)).toBeTruthy();
  expect(shell.invoke).toHaveBeenCalledExactlyOnceWith("update_status");
});

it("preserves the opt-out across channel changes and prepares a manual preview for idle installation", async () => {
  const manual: Snapshot = { ...idle, automatic: false, channel: "preview" };
  const found: Snapshot = { ...manual, phase: "available", available: "0.3.20-rc.1", last_checked: Date.now() };
  shell.invoke.mockResolvedValueOnce(idle).mockResolvedValueOnce({ ...idle, automatic: false })
    .mockResolvedValueOnce(manual).mockResolvedValueOnce({ ...manual, phase: "checking" })
    .mockResolvedValueOnce({ ...found, phase: "downloading" });
  render(<UpdateSection />);
  const toggle = await screen.findByRole("switch", { name: "自動更新" });
  const channel = screen.getByRole<HTMLSelectElement>("combobox", { name: "更新頻道" });
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  expect(channel.value).toBe("stable");
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("false"));
  fireEvent.change(channel, { target: { value: "preview" } });
  await waitFor(() => expect(channel.value).toBe("preview"));
  await act(async () => { fireEvent.click(button("檢查更新")); });
  expect(screen.getByText("正在檢查更新…")).toBeTruthy();
  changed(found);
  expect(screen.getByText("有可用的更新 v0.3.20-rc.1")).toBeTruthy();
  expect(screen.getByText(/上次檢查/)).toBeTruthy();
  await act(async () => { fireEvent.click(button("下載並在閒置時安裝")); });
  expect(screen.getByText(/正在下載更新/)).toBeTruthy();
  changed({ ...found, phase: "ready", reason: "請先關閉 OBS" });
  expect(screen.getByText("請先關閉 OBS")).toBeTruthy();
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(shell.invoke.mock.calls).toEqual([
    ["update_status"],
    ["update_configure", { automatic: false, channel: "stable", rapidChecks: false }],
    ["update_configure", { automatic: false, channel: "preview", rapidChecks: false }],
    ["update_check"], ["update_prepare"],
  ]);
});

const rapidName = "開發期間每 10 分鐘檢查";

it("switches the local interval and preserves it across a channel change and automatic opt-out", async () => {
  const fast = { ...idle, rapid_checks: true };
  const preview: Snapshot = { ...fast, channel: "preview" };
  shell.invoke.mockResolvedValueOnce(idle).mockResolvedValueOnce(fast).mockResolvedValueOnce(preview)
    .mockResolvedValueOnce({ ...preview, automatic: false }).mockResolvedValueOnce(preview)
    .mockResolvedValueOnce({ ...preview, rapid_checks: false });
  render(<UpdateSection />);
  const rapid = await screen.findByRole<HTMLButtonElement>("switch", { name: rapidName });
  const automatic = screen.getByRole("switch", { name: "自動更新" });
  expect(rapid.getAttribute("aria-checked")).toBe("false");
  expect(screen.getByText(/每 6 小時檢查一次/)).toBeTruthy();
  await act(async () => { fireEvent.click(rapid); });
  expect(rapid.getAttribute("aria-checked")).toBe("true");
  expect(screen.getByText(/每 10 分鐘檢查一次/)).toBeTruthy();
  expect(screen.queryByText(/每 6 小時檢查一次/)).toBeNull();
  await act(async () => {
    fireEvent.change(screen.getByRole("combobox", { name: "更新頻道" }), { target: { value: "preview" } });
  });
  await act(async () => { fireEvent.click(automatic); });
  expect(rapid.disabled).toBe(true);
  expect(rapid.getAttribute("aria-checked")).toBe("true");
  expect(screen.getByText(/已停止自動檢查/)).toBeTruthy();
  await act(async () => { fireEvent.click(automatic); });
  expect(rapid.disabled).toBe(false);
  expect(screen.getByText(/每 10 分鐘檢查一次/)).toBeTruthy();
  await act(async () => { fireEvent.click(rapid); });
  expect(screen.getByText(/每 6 小時檢查一次/)).toBeTruthy();
  expect(shell.invoke.mock.calls).toEqual([
    ["update_status"],
    ["update_configure", { automatic: true, channel: "stable", rapidChecks: true }],
    ["update_configure", { automatic: true, channel: "preview", rapidChecks: true }],
    ["update_configure", { automatic: false, channel: "preview", rapidChecks: true }],
    ["update_configure", { automatic: true, channel: "preview", rapidChecks: true }],
    ["update_configure", { automatic: true, channel: "preview", rapidChecks: false }],
  ]);
  expect(shell.serverCall).not.toHaveBeenCalled();
});

it("keeps the saved interval if the local preference write fails", async () => {
  shell.invoke.mockResolvedValueOnce({ ...idle, rapid_checks: true }).mockRejectedValueOnce("拒絕寫入");
  render(<UpdateSection />);
  const rapid = await screen.findByRole<HTMLButtonElement>("switch", { name: rapidName });
  fireEvent.click(rapid);
  expect((await screen.findByRole("alert")).textContent).toContain("拒絕寫入");
  expect(rapid.getAttribute("aria-checked")).toBe("true");
  expect(rapid.disabled).toBe(false);
});

it("keeps completion events that arrive before the initial checking and downloading replies", async () => {
  render(<UpdateSection />);
  await screen.findByRole("switch", { name: "自動更新" });
  const late = () => {
    let resolve!: (value: Snapshot) => void;
    shell.invoke.mockImplementationOnce(() => new Promise<Snapshot>(done => { resolve = done; }));
    return async (value: Snapshot) => { await act(async () => resolve(value)); };
  };
  const check = late();
  fireEvent.click(button("檢查更新"));
  changed({ ...idle, phase: "checking" });
  changed({ ...ready, phase: "available" });
  await check({ ...idle, phase: "checking" });
  const prepare = late();
  fireEvent.click(button("下載並在閒置時安裝"));
  changed({ ...ready, phase: "downloading" });
  changed({ ...ready, install_at: Date.now() + 60_000 });
  await prepare({ ...ready, phase: "downloading" });
  expect(screen.getByRole("timer")).toBeTruthy();
  expect(button("延後 1 小時").disabled).toBe(false);
});

it("never offers another series or a preview on stable", async () => {
  render(<UpdateSection />);
  await screen.findByRole("switch", { name: "自動更新" });
  for (const channel of ["stable", "preview"] as const) {
    changed({ ...idle, channel, phase: "available", available: "4.0.0" });
    expect(screen.queryByText(/4\.0\.0/)).toBeNull();
    expect(screen.queryByRole("button", { name: /下載/ })).toBeNull();
  }
  changed({ ...idle, phase: "available", available: "0.3.20-beta.2" });
  expect(screen.queryByRole("button", { name: /下載/ })).toBeNull();
  changed({ ...ready, phase: "available", channel: "preview" });
  expect(button("下載並在閒置時安裝").disabled).toBe(false);
});

it("explains portable installs and links to the official releases without offering commands", async () => {
  shell.invoke.mockResolvedValue({ ...idle, supported: false });
  render(<UpdateSection />);
  await screen.findByText(/免安裝版/);
  expect(screen.getByRole("link").getAttribute("href")).toBe("https://github.com/icercat/LOKI/releases");
  expect(screen.queryByRole("switch")).toBeNull();
  expect(screen.queryByRole("button")).toBeNull();
});

it("recovers from a failed read, shows progress and reports the backend failure", async () => {
  shell.invoke.mockRejectedValueOnce("目前無法讀取");
  render(<UpdateSection />);
  expect((await screen.findByRole("alert")).textContent).toContain("目前無法讀取");
  fireEvent.click(button("重新讀取"));
  const toggle = await screen.findByRole<HTMLButtonElement>("switch", { name: "自動更新" });
  const rapid = screen.getByRole<HTMLButtonElement>("switch", { name: rapidName });
  for (const phase of ["checking", "downloading", "installing"] as const) {
    changed({ ...ready, phase });
    expect(toggle.disabled).toBe(phase === "installing");
    expect(rapid.disabled).toBe(phase === "installing");
    expect(screen.queryByRole("button", { name: "檢查更新" })).toBeNull();
  }
  changed({ ...idle, phase: "failed", reason: "簽章無效" });
  expect(screen.getByText("簽章無效")).toBeTruthy();
  expect(button("重新檢查").disabled).toBe(false);
  shell.invoke.mockRejectedValueOnce("設定檔無法寫入");
  fireEvent.click(toggle);
  await screen.findByText(/設定檔無法寫入/);
  expect(toggle.getAttribute("aria-checked")).toBe("true");
});

it("keeps newer events over a late snapshot and postpones directly from the main window", async () => {
  let resolve!: (value: Snapshot) => void;
  shell.invoke.mockImplementationOnce(() => new Promise<Snapshot>(done => { resolve = done; }));
  render(<UpdateNotice />);
  await waitFor(() => expect(shell.invoke).toHaveBeenCalledWith("update_status"));
  changed({ ...ready, install_at: Date.now() + 60_000 });
  const postpone = button("延後 1 小時");
  expect(postpone.disabled).toBe(false);
  await act(async () => resolve(idle));
  expect(screen.getByRole("timer")).toBeTruthy();
  // The user moving towards the button resets Rust's inactivity clock.
  changed(ready);
  expect(screen.queryByRole("timer")).toBeNull();
  expect(button("延後 1 小時")).toBe(postpone);
  shell.invoke.mockRejectedValueOnce("無法儲存延期時間");
  fireEvent.click(postpone);
  await screen.findByRole("alert");
  shell.invoke.mockResolvedValueOnce({ ...ready, snooze_until: Date.now() + 3_600_000 });
  fireEvent.click(button("延後 1 小時"));
  await waitFor(() => expect(screen.queryByRole("button")).toBeNull());
  expect(shell.invoke).toHaveBeenLastCalledWith("update_postpone");
});

it("shares one live countdown across main, the modal and the update tab, including StrictMode", async () => {
  vi.useFakeTimers();
  const { rerender, unmount } = render(<StrictMode><UpdateNotice /></StrictMode>);
  await act(() => vi.advanceTimersByTimeAsync(0));
  changed({ ...ready, install_at: Date.now() + 60_000 });
  expect(screen.getByRole("timer").textContent).toBe("60 秒");
  act(() => { vi.advanceTimersByTime(12_000); });
  act(() => useLoki.setState({ settingsOpen: true }));
  rerender(<StrictMode><UpdateNotice /><Settings /></StrictMode>);
  expect(screen.getByRole("timer").textContent).toBe("48 秒");
  fireEvent.click(button("更新"));
  act(() => { vi.advanceTimersByTime(1_000); });
  expect(screen.getByRole("timer").textContent).toBe("47 秒");
  expect(shell.listen).toHaveBeenCalledExactlyOnceWith("update-changed", expect.any(Function));
  expect(shell.invoke).toHaveBeenCalledExactlyOnceWith("update_status");
  changed({ ...ready, snooze_until: Date.now() + 3_600_000 });
  expect(screen.getByText(/已延後至/)).toBeTruthy();
  expect(screen.queryByRole("timer")).toBeNull();
  unmount();
  expect(shell.stop).toHaveBeenCalledOnce();
});

it("retries a lost subscription and still reads the countdown in the meantime", async () => {
  vi.useFakeTimers();
  vi.spyOn(console, "warn").mockImplementation(() => {});
  shell.listen.mockRejectedValueOnce("暫時無法接收事件");
  shell.invoke.mockResolvedValueOnce({ ...ready, install_at: Date.now() + 60_000 });
  render(<UpdateNotice />);
  await act(() => vi.advanceTimersByTimeAsync(0));
  expect(screen.getByRole("timer").textContent).toBe("60 秒");
  await act(() => vi.advanceTimersByTimeAsync(10_000));
  expect(shell.listen).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("timer")).toBeNull();
});

describe("update activity in each webview", () => {
  const flags = (busy: boolean, interacted = false) => ["update_activity", { busy, interacted }];
  const lastReport = () => shell.invoke.mock.calls.filter(([name]) => name === "update_activity").at(-1)?.[1];
  beforeEach(() => {
    vi.useFakeTimers();
    shell.invoke.mockResolvedValue(undefined);
  });

  it.each(["composer", "quick-bar"])("answers update-ping immediately in a hidden %s window", async name => {
    vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    const { unmount } = render(<StrictMode>
      <UpdateActivity />
      <form className={name}><textarea /></form>
    </StrictMode>);
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(shell.listen).toHaveBeenCalledExactlyOnceWith("update-ping", expect.any(Function));
    expect(shell.invoke.mock.calls).toEqual([flags(false)]);
    const ping = listener("update-ping");
    ping({ payload: null });
    const draft = screen.getByRole<HTMLTextAreaElement>("textbox");
    draft.value = "草稿";
    ping({ payload: null });
    ping({ payload: null });
    expect(shell.invoke.mock.calls).toEqual([flags(false), flags(false), flags(true), flags(true)]);
    unmount();
    await Promise.resolve();
    expect(shell.stop).toHaveBeenCalledOnce();
    ping({ payload: null });
    document.dispatchEvent(new Event("visibilitychange"));
    vi.advanceTimersByTime(30_000);
    expect(shell.invoke).toHaveBeenCalledTimes(4);
  });

  it("removes a ping listener that finishes registering after stop", async () => {
    let finish!: (stop: () => void) => void;
    shell.listen.mockImplementationOnce(() => new Promise<() => void>(resolve => { finish = resolve; }));
    stopActivity = followUpdateActivity();
    const ping = listener("update-ping");
    stopActivity();
    finish(shell.stop);
    await vi.advanceTimersByTimeAsync(0);
    ping({ payload: null });
    expect(shell.stop).toHaveBeenCalledOnce();
    expect(shell.invoke.mock.calls).toEqual([flags(false)]);
  });

  it("retries a failed ping subscription on the regular heartbeat without creating a second one", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    shell.listen.mockRejectedValueOnce("暫時無法接收事件");
    stopActivity = followUpdateActivity();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(shell.listen).toHaveBeenCalledTimes(2);
    expect(shell.invoke).toHaveBeenCalledTimes(3);
    listener("update-ping")({ payload: null });
    expect(shell.invoke).toHaveBeenCalledTimes(4);
  });

  it("sends one heartbeat, reports busy transitions immediately and stops cleanly", () => {
    stopActivity = followUpdateActivity();
    expect(followUpdateActivity()).toBe(stopActivity);
    expect(shell.invoke.mock.calls).toEqual([flags(false)]);
    const turn = { id: "private", user_text: "private", status: "queued" } as TurnView;
    useLoki.setState({ turns: [turn] });
    useLoki.setState({ turns: [{ ...turn, status: "awaiting_approval" }] });
    useLoki.setState({ turns: [{ ...turn, status: "completed" }] });
    useHearing.setState({ phase: "writing" });
    useSpeech.setState({ turnId: "private" });
    useHearing.setState({ phase: "idle" });
    vi.advanceTimersByTime(15_000);
    useSpeech.setState({ turnId: null });
    stopActivity();
    vi.advanceTimersByTime(30_000);
    fireEvent.keyDown(window, { key: "x" });
    expect(shell.invoke.mock.calls).toEqual([
      flags(false), flags(true), flags(false), flags(true), flags(true), flags(false),
    ]);
  });

  it.each(["composer", "quick-bar"])("keeps a %s draft busy and never sends its contents", name => {
    render(<form className={name}><textarea /></form>);
    const draft = screen.getByRole("textbox");
    stopActivity = followUpdateActivity();
    fireEvent.input(draft, { target: { value: "只留在這台電腦" } });
    fireEvent.input(draft, { target: { value: "第二次輸入" } });
    vi.advanceTimersByTime(15_000);
    fireEvent.input(draft, { target: { value: "" } });
    expect(shell.invoke.mock.calls).toEqual([
      flags(false), flags(true, true), flags(true, true), flags(false, true),
    ]);
  });

  it("protects a local settings draft but lets the update page itself go idle", async () => {
    shell.settings.mockResolvedValue({ mode: "remote", remote_url: "" });
    shell.invoke.mockImplementation(async (command: string) => command === "update_status" ? idle : undefined);
    await act(async () => { render(<Settings />); });
    stopActivity = followUpdateActivity();
    expect(lastReport().busy).toBe(false);
    const field = screen.getByLabelText<HTMLInputElement>("權杖");
    fireEvent.input(field, { target: { value: "未儲存的測試文字" } });
    vi.advanceTimersByTime(15_000);
    expect(lastReport()).toEqual({ busy: true, interacted: false });
    expect(field.value).toBe("未儲存的測試文字");
    expect(JSON.stringify(shell.invoke.mock.calls)).not.toContain("未儲存的測試文字");
    await act(async () => { fireEvent.click(button("更新")); });
    expect(screen.getByRole("combobox", { name: "更新頻道" })).toBeTruthy();
    expect(lastReport().busy).toBe(false);
    vi.advanceTimersByTime(15_000);
    expect(lastReport()).toEqual({ busy: false, interacted: false });
  });

  it("protects button-only tool edits and releases saved or discarded drafts without leaving Tools", async () => {
    const skill = { name: "notes", description: "重點", body: "列出重點", enabled: false };
    const catalog = { skills: [skill], servers: [] };
    useLoki.setState({ session: { mode: "embedded", url: "", token: "", device_name: "", error: null } });
    shell.serverCall.mockResolvedValue({ catalog, available: true, revision: "test" });
    stopActivity = followUpdateActivity();
    await act(async () => { render(<div className="settings-body" data-page="tools"><ToolsSection /></div>); });
    await act(async () => { fireEvent.click(button("編輯技能 notes")); });
    expect(lastReport().busy).toBe(false);
    await act(async () => { fireEvent.click(screen.getByRole("switch", { name: "啟用技能 notes" })); });
    expect(lastReport().busy).toBe(true);
    await act(async () => { fireEvent.click(button("儲存到主機")); });
    expect(lastReport().busy).toBe(false);
    fireEvent.click(button("貼上 MCP JSON"));
    await act(async () => { fireEvent.change(screen.getByLabelText("MCP JSON 設定"), { target: { value: "{" } }); });
    expect(lastReport().busy).toBe(true);
    await act(async () => { fireEvent.click(button("取消")); });
    expect(lastReport().busy).toBe(false);
    await act(async () => { fireEvent.click(button("移除技能 notes")); });
    expect(lastReport().busy).toBe(true);
    vi.stubGlobal("confirm", vi.fn(() => true));
    await act(async () => { fireEvent.click(button("重新讀取")); });
    expect(lastReport().busy).toBe(false);
  });

  it("protects an unapplied segmented choice without marking the initial selection", async () => {
    stopActivity = followUpdateActivity();
    const { unmount } = render(<div className="settings-body" data-page="search">
      <SearchSection saved={{ kind: "off", base_url: "", has_key: false }} onApplied={vi.fn()} />
    </div>);
    await act(async () => { fireEvent.click(screen.getByRole("radio", { name: "關閉" })); });
    expect(lastReport().busy).toBe(false);
    await act(async () => { fireEvent.click(screen.getByRole("radio", { name: "Brave" })); });
    expect(lastReport().busy).toBe(true);
    unmount();
    listener("update-ping")({ payload: null });
    expect(lastReport().busy).toBe(false);
  });

  it("protects a voice preset picked by button without treating the initial preset as an edit", async () => {
    const presets = (chosen: boolean) => <div className="settings-body" data-page="voice">
      <div className="voice-presets">
        <button aria-pressed={!chosen}>跟隨主題</button>
        <button aria-pressed={chosen}>冷靜旁白</button>
      </div>
    </div>;
    stopActivity = followUpdateActivity();
    const { rerender } = render(presets(false));
    await vi.advanceTimersByTimeAsync(0);
    expect(lastReport().busy).toBe(false);
    rerender(presets(true));
    await vi.advanceTimersByTimeAsync(0);
    expect(lastReport().busy).toBe(true);
  });

  it("tracks a running chat timer even after leaving the conversation, but not a paused timer", () => {
    vi.setSystemTime(1_000_000);
    const { unmount } = render(<Timer type="timer" id="update-test" seconds={45} isLive />);
    stopActivity = followUpdateActivity();
    fireEvent.click(button("開始"));
    expect(lastReport().busy).toBe(true);
    act(() => { vi.advanceTimersByTime(1000); });
    fireEvent.click(button("暫停"));
    expect(lastReport().busy).toBe(false);
    fireEvent.click(button("繼續"));
    unmount();
    vi.advanceTimersByTime(15_000);
    expect(lastReport().busy).toBe(true);
    vi.advanceTimersByTime(45_000);
    expect(lastReport().busy).toBe(false);
  });

  it("holds updates while VoiceSamples is waiting for local audio and releases on stop", async () => {
    render(<div className="settings-body" data-page="voice">
      <input defaultValue="已儲存的設定" />
      <VoiceSamples change={{ kind: "built_in", base_url: "" }} />
    </div>);
    stopActivity = followUpdateActivity();
    expect(lastReport().busy).toBe(false);
    await act(async () => { fireEvent.click(button("試聽中文")); });
    expect(lastReport().busy).toBe(true);
    await act(async () => { fireEvent.click(button("停止試聽")); });
    expect(lastReport().busy).toBe(false);
  });

  it("defers for an active OBS effect while allowing an idle source", async () => {
    const view = render(<div data-update-busy={false} />);
    stopActivity = followUpdateActivity();
    view.rerender(<div data-update-busy={true} />);
    await vi.advanceTimersByTimeAsync(0);
    view.rerender(<div data-update-busy={false} />);
    await vi.advanceTimersByTimeAsync(0);
    expect(shell.invoke.mock.calls).toEqual([flags(false), flags(true), flags(false)]);
  });

  it("retries a lost interaction on the next heartbeat without logging diagnostics", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    stopActivity = followUpdateActivity();
    shell.invoke.mockRejectedValueOnce("private");
    fireEvent.keyDown(window, { key: "x" });
    await vi.advanceTimersByTimeAsync(15_000);
    expect(shell.invoke.mock.calls).toEqual([flags(false), flags(false, true), flags(false, true)]);
    expect(warn).toHaveBeenCalledOnce();
    expect(JSON.stringify(warn.mock.calls)).not.toContain("private");
  });
});
