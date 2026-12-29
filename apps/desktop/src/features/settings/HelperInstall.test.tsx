import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { HelperView, Session } from "../../lib/platform";

const platform = vi.hoisted(() => ({
  helperStatus: vi.fn(),
  helperInstall: vi.fn(),
  helperPause: vi.fn(),
  helperRemove: vi.fn(),
  applyVoice: vi.fn(),
  applyHearing: vi.fn(),
  codexStatus: vi.fn(),
  previewLocalVoice: vi.fn(),
  loadSettings: vi.fn(),
}));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...platform,
}));
const { VoiceSection } = await import("./VoiceSection");
const { HearingSection } = await import("./HearingSection");
const { HostForms } = await import("./HostForms");
const { useAudio } = await import("../../state/audioOptions");
const { useHelpers } = await import("../../state/helpers");
const { useSpeech } = await import("../../state/speech");
const { useLoki } = await import("../../state/store");

const view = (values: Partial<HelperView> = {}): HelperView => ({
  offered: true,
  installed: false,
  installing: false,
  bytes: 4e9,
  bytes_here: 0,
  vram_mb: 4608,
  problem: null,
  ...values,
});
// Its error keeps the store from opening a real connection.
const session = { mode: "embedded", url: "", token: "", device_name: "", error: "test" } as Session;
const vram = (used_mb: number) =>
  useLoki.setState({ status: { vram: { card: "card", used_mb, total_mb: 32_768 } } as never });
const show = async () => {
  render(<VoiceSection saved={{ kind: "off", base_url: "" }} onSaved={vi.fn()} />);
  fireEvent.click(screen.getByRole("radio", { name: "內建" }));
  await act(() => vi.advanceTimersByTimeAsync(0));
};
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

beforeEach(() => {
  vi.useFakeTimers();
  useAudio.setState({ language: "zh", system: false });
  platform.loadSettings.mockResolvedValue({ voice: { kind: "off" }, hearing: { kind: "off" } });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
  useHelpers.setState({}, true);
  useSpeech.setState({ voice: null, canSpeak: false });
  useLoki.setState({ turns: [], status: null });
});

it("downloads with one button and is in use when it is through", async () => {
  platform.helperStatus.mockResolvedValue(view());
  await show();
  platform.helperInstall.mockResolvedValue(view({ installing: true }));
  platform.helperStatus.mockResolvedValue(view({ installing: true, bytes_here: 1e9 }));
  platform.applyVoice.mockResolvedValue(session);
  fireEvent.click(screen.getByRole("button", { name: "下載並安裝（4.0 GB）" }));
  await wait(0);
  screen.getByText("已下載 1.0 GB，共 4.0 GB");
  expect(platform.applyVoice).not.toHaveBeenCalled();
  platform.helperStatus.mockResolvedValue(view({ installed: true, bytes_here: 4e9 }));
  await wait(600);
  expect(platform.applyVoice).toHaveBeenCalledWith({ kind: "built_in", base_url: "" });
  screen.getByRole("button", { name: "移除並釋出 4.0 GB" });
});

it("does not cut off a reply that is being written", async () => {
  platform.helperStatus.mockResolvedValue(view({ installed: true }));
  platform.helperInstall.mockResolvedValue(view({ installing: true }));
  platform.applyVoice.mockResolvedValue(session);
  useLoki.setState({ turns: [{ id: "a", status: "streaming" }] as never });
  const { installHelper } = await import("../../state/helpers");
  await installHelper("voice");
  await wait(600);
  expect(platform.applyVoice).not.toHaveBeenCalled();
  useLoki.setState({ turns: [{ id: "a", status: "completed" }] as never });
  await wait(0);
  expect(platform.applyVoice).toHaveBeenCalledOnce();
});

it("plays a preview from the only kind of address the app lets through", async () => {
  platform.helperStatus.mockResolvedValue(view({ installed: true }));
  platform.previewLocalVoice.mockResolvedValue({ audio: btoa("RIFF"), media_type: "audio/wav" });
  const addresses: string[] = [];
  const play = vi.fn(async () => undefined);
  const sounds: { onended?: () => void }[] = [];
  vi.stubGlobal("Audio", class {
    onended?: () => void;
    play = play;
    pause = vi.fn();
    constructor(address: string) {
      addresses.push(address);
      sounds.push(this);
    }
  });
  await show();
  fireEvent.click(screen.getByRole("button", { name: "試聽中文" }));
  await wait(0);
  expect(addresses[0]).toMatch(/^blob:/);
  screen.getByRole("button", { name: "停止試聽" });
  act(() => sounds[0]?.onended?.());

  play.mockRejectedValueOnce(new Error("NotSupportedError"));
  fireEvent.click(screen.getByRole("button", { name: "試聽日文" }));
  await wait(0);
  expect(screen.getByRole("alert").textContent).toBe("無法播放試聽音訊");
  screen.getByRole("button", { name: "試聽日文" });
});

it("switches previews without changing the saved narration language or playing a late result", async () => {
  platform.helperStatus.mockResolvedValue(view({ installed: true }));
  let release!: () => void;
  const sound = { audio: btoa("RIFF"), media_type: "audio/wav" };
  platform.previewLocalVoice.mockReturnValueOnce(new Promise(resolve => { release = () => resolve(sound); }))
    .mockResolvedValue(sound);
  const play = vi.fn(async () => undefined);
  const pause = vi.fn();
  vi.stubGlobal("Audio", class { play = play; pause = pause; });
  await show();
  fireEvent.click(screen.getByRole("radio", { name: "日文" }));
  expect(useAudio.getState().language).toBe("ja");
  expect(JSON.parse(localStorage.getItem("loki.device-audio")!).language).toBe("ja");
  fireEvent.click(screen.getByRole("button", { name: "試聽日文" }));
  fireEvent.click(screen.getByRole("button", { name: "試聽中文" }));
  await wait(0);
  release();
  await wait(0);
  expect(play).toHaveBeenCalledOnce();
  expect(platform.previewLocalVoice.mock.calls.map(c => c[1])).toEqual(["ja", "zh"]);
  expect(useAudio.getState().language).toBe("ja");
  fireEvent.click(screen.getByRole("button", { name: "試聽日文" }));
  await wait(0);
  expect(pause).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("radio", { name: "中文" }));
  expect(pause).toHaveBeenCalledTimes(2);
  expect(platform.applyVoice).not.toHaveBeenCalled();
});

it("defaults VoxCPM2 to standard and stops playback when denoising changes", async () => {
  platform.helperStatus.mockResolvedValue(view({ installed: true }));
  platform.previewLocalVoice.mockResolvedValue({ audio: btoa("RIFF"), media_type: "audio/wav" });
  const pause = vi.fn();
  const play = vi.fn(async () => undefined);
  vi.stubGlobal("Audio", class { pause = pause; play = play; });
  await show();
  screen.getByRole("radiogroup", { name: "背景降噪" });
  screen.getByRole("radio", { name: "標準", checked: true });
  fireEvent.click(screen.getByRole("button", { name: "試聽中文" }));
  await wait(0);
  expect(play).toHaveBeenCalledOnce();
  expect(platform.previewLocalVoice.mock.calls[0]?.[0]).toStrictEqual({ kind: "built_in", base_url: "" });
  fireEvent.click(screen.getByRole("radio", { name: "強力" }));
  expect(pause).toHaveBeenCalledOnce();
  screen.getByRole("button", { name: "試聽中文" });
  expect(platform.applyVoice).not.toHaveBeenCalled();
});

it.each([
  ["原音", "off"],
  ["強力", "strong"],
  ["標準", undefined],
] as const)("previews and applies the same built-in settings for %s", async (label, denoise) => {
  platform.helperStatus.mockResolvedValue(view({ installed: true }));
  platform.previewLocalVoice.mockReturnValue(new Promise(() => {}));
  const voice = { kind: "built_in", base_url: "", voice: "輕柔" } as const;
  const saved = label === "標準" ? { ...voice, denoise: "strong" as const } : voice;
  const expected = denoise ? { ...voice, denoise } : voice;
  const onSaved = vi.fn();
  render(<VoiceSection saved={saved} onSaved={onSaved} />);
  await wait(0);
  fireEvent.click(screen.getByRole("radio", { name: label }));
  fireEvent.click(screen.getByRole("button", { name: "試聽中文" }));
  expect(platform.previewLocalVoice.mock.calls[0]?.[0]).toStrictEqual(expected);
  expect(platform.applyVoice).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "停止試聽" }));
  fireEvent.click(screen.getByRole("button", { name: "套用" }));
  await wait(0);
  expect(platform.applyVoice.mock.calls[0]?.[0]).toStrictEqual(expected);
  expect(onSaved).toHaveBeenCalledOnce();
});

it("reloads the active denoising level and leaves it out of other services", async () => {
  platform.helperStatus.mockResolvedValue(view({ installed: true }));
  const voice = { kind: "built_in", base_url: "" } as const;
  render(<VoiceSection saved={{ ...voice, denoise: "strong" }} onSaved={vi.fn()} />);
  await wait(0);
  screen.getByRole("radio", { name: "強力", checked: true });
  act(() => useSpeech.setState({ voice: { ...voice, denoise: "off" } }));
  screen.getByRole("radio", { name: "原音", checked: true });
  act(() => useSpeech.setState({ voice }));
  screen.getByRole("radio", { name: "標準", checked: true });

  fireEvent.click(screen.getByRole("radio", { name: "強力" }));
  fireEvent.click(screen.getByRole("radio", { name: "自己的服務" }));
  expect(screen.queryByRole("radiogroup", { name: "背景降噪" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "套用" }));
  await wait(0);
  expect(platform.applyVoice.mock.calls[0]?.[0]).toStrictEqual({
    kind: "llama_cpp", base_url: "http://127.0.0.1:8091/v1",
  });
});

it("tells whether it fits, and why a download ended", async () => {
  vram(30_720);
  platform.helperStatus.mockResolvedValue(view({ bytes_here: 1e9, problem: "下載中斷" }));
  await show();
  screen.getByText("執行時約占 4.5 GB 顯示記憶體，目前剩 2.0 GB");
  expect(screen.getByRole("alert").textContent).toBe("下載中斷");
  screen.getByRole("button", { name: "繼續下載" });
});

it.each(["embedded", "remote"])("installs wake detection on the %s client without switching ChatGPT dictation", async (mode) => {
  const hearing = { kind: "codex" as const, base_url: "" };
  const remoteInstall = vi.fn();
  const applied = vi.fn();
  const remote = mode === "remote" ? {
    saved: { helpers: { hearing: true } },
    installed: remoteInstall,
    actions: { codexStatus: platform.codexStatus, applyHearing: applied },
  } : null;
  const missing = view({ bytes: 514555811, vram_mb: 0 });
  platform.codexStatus.mockResolvedValue({ state: "ready", models: [] });
  platform.helperStatus.mockResolvedValue(missing);
  platform.helperInstall.mockResolvedValue({ ...missing, installing: true });
  platform.loadSettings.mockResolvedValue({ hearing });
  render(
    <HostForms.Provider value={remote as React.ContextType<typeof HostForms>}>
      <HearingSection saved={hearing} onApplied={applied} />
    </HostForms.Provider>
  );
  await wait(0);
  const wake = screen.getByRole<HTMLButtonElement>("switch", { name: "喂 Loki" });
  expect(wake.disabled).toBe(true);
  const download = screen.getByRole("button", { name: "下載本機喚醒元件（515 MB）" });
  platform.helperStatus.mockResolvedValue({ ...missing, installing: true, bytes_here: 2e8 });
  fireEvent.click(download);
  await wait(0);
  expect(platform.helperInstall).toHaveBeenCalledWith("hearing");
  screen.getByText("已下載 200 MB，共 515 MB");
  platform.helperStatus.mockResolvedValue({ ...missing, installed: true, bytes_here: missing.bytes });
  await wait(600);
  expect(wake.disabled).toBe(false);
  screen.getByText("本機語音辨識已就緒");
  expect(screen.getByRole("radio", { name: "ChatGPT" }).getAttribute("aria-checked")).toBe("true");
  expect(useAudio.getState().wake).toBe(false);
  expect(useAudio.getState().local).toBe(false);
  expect(platform.applyHearing).not.toHaveBeenCalled();
  expect(platform.loadSettings).not.toHaveBeenCalled();
  expect(remoteInstall).not.toHaveBeenCalled();
  expect(applied).not.toHaveBeenCalled();
});
