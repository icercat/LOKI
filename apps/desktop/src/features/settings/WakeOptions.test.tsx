import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useAudio } from "../../state/audioOptions";
import { useHearing } from "../../state/hearing";
import { useSpeech } from "../../state/speech";
import { DeviceAudio } from "./DeviceAudio";
import { WakeOptions } from "./WakeOptions";

const preview = vi.hoisted(() => vi.fn());
const listenSetting = vi.hoisted(() => vi.fn<(enabled?: boolean) => Promise<boolean>>());
vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(),
  wakeListenSetting: listenSetting,
}));
const wake = vi.hoisted(() => ({
  active: false,
  state: { enrolled: false, training: false, count: 0, notice: "" },
  begin: vi.fn(),
  cancel: vi.fn(),
  erase: vi.fn(),
}));
vi.mock("../../state/wake", () => ({
  previewWake: preview,
  useWake: (select?: (state: { active: boolean }) => boolean) => select ? select(wake) : wake,
  MISSING_EAR: "",
  retryWake: vi.fn(),
}));
vi.mock("../../state/wakeTraining", () => ({
  useWakeTraining: () => wake.state,
  beginTraining: wake.begin,
  cancelTraining: wake.cancel,
  eraseTraining: wake.erase,
}));

beforeEach(() => {
  useAudio.setState({ wake: false, local: false, wakeAliases: [], wakeFeedback: "voice", wakeReply: -1 });
  wake.active = false;
  wake.state = { enrolled: false, training: false, count: 0, notice: "" };
  vi.clearAllMocks();
  listenSetting.mockReset().mockResolvedValue(false);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  useHearing.setState({ phase: "idle" });
  useSpeech.setState({ turnId: null });
});

const autoDictation = () => screen.getByRole<HTMLButtonElement>("switch", { name: "喚醒後自動聽寫" });

it("reads the native opt-in first and waits for confirmation before enabling it", async () => {
  useAudio.setState({ wake: true });
  let confirm!: (enabled: boolean) => void;
  listenSetting.mockResolvedValueOnce(false).mockReturnValueOnce(new Promise(resolve => { confirm = resolve; }));
  render(<WakeOptions />);
  const toggle = autoDictation();
  expect(toggle.disabled).toBe(true);
  expect(screen.getByText("正在讀取設定…")).toBeTruthy();
  await waitFor(() => expect(toggle.disabled).toBe(false));
  expect(listenSetting.mock.calls).toEqual([[]]);
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(screen.getByText(/喚醒只會開啟快速對話/)).toBeTruthy();
  fireEvent.click(toggle);
  expect(toggle.disabled).toBe(true);
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  fireEvent.click(toggle);
  expect(listenSetting.mock.calls).toEqual([[], [true]]);
  await act(async () => confirm(true));
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  expect(screen.getByText(/打完招呼.*下一句/)).toBeTruthy();
  expect(screen.getByText(/1\.2 秒.*6 秒.*Esc/)).toBeTruthy();
  expect(screen.getByText(/已有草稿.*不會自動送出/)).toBeTruthy();
  expect(preview).not.toHaveBeenCalled();
  expect(wake.begin).not.toHaveBeenCalled();
});

it("lets a saved opt-in be turned off while wake is off without enabling wake", async () => {
  listenSetting.mockResolvedValueOnce(true);
  render(<WakeOptions />);
  const toggle = autoDictation();
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("true"));
  expect(toggle.disabled).toBe(false);
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("false"));
  expect(toggle.disabled).toBe(true);
  fireEvent.click(toggle);
  expect(listenSetting.mock.calls).toEqual([[], [false]]);
  expect(useAudio.getState().wake).toBe(false);
});

it("keeps an unavailable setting disabled and retries the read without writing", async () => {
  useAudio.setState({ wake: true });
  listenSetting.mockRejectedValueOnce(new Error("private details"));
  render(<WakeOptions />);
  expect((await screen.findByRole("alert")).textContent).toContain("無法讀取自動聽寫設定");
  expect(autoDictation().disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "重新讀取" }));
  await waitFor(() => expect(autoDictation().disabled).toBe(false));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(listenSetting.mock.calls).toEqual([[], []]);
});

it("keeps the saved value visible after a failed change and allows another try", async () => {
  listenSetting.mockResolvedValueOnce(true).mockRejectedValueOnce(new Error("private details"));
  render(<WakeOptions />);
  const toggle = autoDictation();
  await waitFor(() => expect(toggle.disabled).toBe(false));
  fireEvent.click(toggle);
  expect((await screen.findByRole("alert")).textContent).toContain("無法儲存自動聽寫設定");
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  expect(toggle.disabled).toBe(false);
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("false"));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(listenSetting.mock.calls).toEqual([[], [false], [false]]);
});

it("explains the selected dictation route before opt-in without opening the mic", async () => {
  const mic = vi.fn();
  vi.stubGlobal("navigator", { mediaDevices: { enumerateDevices: async () => [], getUserMedia: mic } });
  useAudio.setState({ wake: true, local: true });
  render(<DeviceAudio microphone hasInstaller />);
  await waitFor(() => expect(autoDictation().disabled).toBe(false));
  expect(screen.getByText(/待機時只在本機辨識喚醒詞/)).toBeTruthy();
  expect(screen.getByText(/這句錄音只在這台電腦.*不會上傳/)).toBeTruthy();
  fireEvent.click(screen.getByRole("switch", { name: "在這台電腦聽寫" }));
  expect(screen.getByText(/若選用 ChatGPT，主機.*這段錄音傳給 ChatGPT/)).toBeTruthy();
  expect(screen.queryByText(/這句錄音只在這台電腦/)).toBeNull();
  expect(listenSetting.mock.calls).toEqual([[]]);
  expect(mic).not.toHaveBeenCalled();
});

it("lets the user choose an acknowledgement and preview without enabling the microphone", () => {
  render(<WakeOptions />);
  fireEvent.change(screen.getByLabelText("快速對話的招呼"), { target: { value: "3" } });
  fireEvent.change(screen.getByLabelText("喚醒回應"), { target: { value: "tone" } });
  fireEvent.click(screen.getByRole("button", { name: "試聽回應" }));
  expect(preview).toHaveBeenCalledOnce();
  expect(useAudio.getState()).toMatchObject({ wake: false, local: false, wakeFeedback: "tone", wakeReply: 3 });
  fireEvent.change(screen.getByLabelText("喚醒回應"), { target: { value: "silent" } });
  expect(screen.queryByRole("button", { name: "試聽回應" })).toBeNull();
});

it("previews a local alias before saving it and rejects command-like additions", () => {
  render(<WakeOptions />);
  fireEvent.click(screen.getByText(/中文同音與自訂別名/));
  const field = screen.getByLabelText(/自訂別名 · 最多/);
  const test = screen.getByLabelText("測試辨識文字");
  const save = screen.getByRole<HTMLButtonElement>("button", { name: "儲存別名" });
  fireEvent.change(field, { target: { value: "小虎、米米，米米" } });
  fireEvent.change(test, { target: { value: "嘿小虎" } });
  expect(screen.getByText(/^會喚醒/)).toBeTruthy();
  expect(useAudio.getState().wakeAliases).toEqual([]);
  fireEvent.click(save);
  expect(useAudio.getState().wakeAliases).toEqual(["小虎", "米米"]);
  fireEvent.change(test, { target: { value: "嘿小虎，執行指令" } });
  expect(screen.getByText(/^不會喚醒/)).toBeTruthy();
  fireEvent.change(field, { target: { value: "小虎,幫我開燈" } });
  expect(save.disabled).toBe(true);
  expect(useAudio.getState().wakeAliases).toEqual(["小虎", "米米"]);
  fireEvent.change(field, { target: { value: "" } });
  fireEvent.click(save);
  expect(useAudio.getState().wakeAliases).toEqual([]);
  expect(preview).not.toHaveBeenCalled();
});

it("previews complete calls and asks for a second call on an uncertain match", () => {
  render(<WakeOptions />);
  fireEvent.click(screen.getByText(/中文同音與自訂別名/));
  const test = screen.getByLabelText<HTMLInputElement>("測試辨識文字");
  expect(test.maxLength).toBe(192);
  expect(screen.getByText(/「快樂 Key」、「Hello Key」/)).toBeTruthy();
  for (const value of ["快樂 Key", "Hello Key", "嘿 Loki，嘿 Loki"]) {
    fireEvent.change(test, { target: { value } });
    expect(screen.getByText(/^會喚醒/)).toBeTruthy();
  }
  fireEvent.change(test, { target: { value: "快樂琪" } });
  expect(screen.getByText(/^4 秒內再喊一次/)).toBeTruthy();
  expect(wake.begin).not.toHaveBeenCalled();
  expect(preview).not.toHaveBeenCalled();
  expect(useAudio.getState().wake).toBe(false);
});

it("only starts enrollment when wake listening is active and audio is idle", () => {
  const { rerender } = render(<WakeOptions />);
  const start = screen.getByRole<HTMLButtonElement>("button", { name: "開始訓練" });
  expect(start.disabled).toBe(true);
  expect(screen.getByText(/「Hey Loki」或「喂，洛奇」.*相同的發音說 3 次.*間隔約 1 秒/)).toBeTruthy();
  expect(screen.getByText(/聲學特徵只存在這台電腦.*不保留錄音.*隨時刪除.*不能用來驗證身分/)).toBeTruthy();
  wake.active = true;
  rerender(<WakeOptions />);
  act(() => useSpeech.setState({ turnId: "reading" }));
  expect(start.disabled).toBe(true);
  act(() => {
    useSpeech.setState({ turnId: null });
    useHearing.setState({ phase: "listening" });
  });
  expect(start.disabled).toBe(true);
  act(() => useHearing.setState({ phase: "idle" }));
  expect(start.disabled).toBe(false);
  fireEvent.click(start);
  expect(wake.begin).toHaveBeenCalledWith();
  expect(useAudio.getState()).toMatchObject({ wake: false, local: false });
});

it("reports hands-free progress and allows cancellation without playing a preview", () => {
  wake.active = true;
  wake.state.training = true;
  const { rerender } = render(<WakeOptions />);
  expect(screen.getByRole("status").textContent).toContain("0/3");
  wake.state.count = 2;
  wake.state.notice = "請再說一次。";
  rerender(<WakeOptions />);
  expect(screen.getByRole("status").textContent).toContain("2/3");
  expect(screen.getByRole("status").textContent).toContain(wake.state.notice);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "試聽回應" }).disabled).toBe(true);
  expect(wake.cancel).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "取消訓練" }));
  expect(wake.cancel).toHaveBeenCalledWith();
});

it("cancels an unfinished enrollment when leaving the settings", () => {
  wake.active = true;
  const { rerender, unmount } = render(<WakeOptions />);
  wake.state.training = true;
  rerender(<WakeOptions />);
  unmount();
  expect(wake.cancel).toHaveBeenCalledOnce();
});

it("allows erasing an enrolled template even with wake listening off", () => {
  wake.state.enrolled = true;
  wake.state.notice = "已儲存語音範本。";
  render(<WakeOptions />);
  expect(screen.getByRole("status").textContent).toContain(wake.state.notice);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "重新訓練" }).disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "刪除範本" }));
  expect(wake.erase).toHaveBeenCalledWith();
  expect(useAudio.getState().wake).toBe(false);
});
