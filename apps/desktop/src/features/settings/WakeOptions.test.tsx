import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useAudio } from "../../state/audioOptions";
import { useHearing } from "../../state/hearing";
import { useSpeech } from "../../state/speech";
import { WakeOptions } from "./WakeOptions";

const preview = vi.hoisted(() => vi.fn());
const wake = vi.hoisted(() => ({
  active: false,
  state: { enrolled: false, training: false, count: 0, notice: "" },
  begin: vi.fn(),
  cancel: vi.fn(),
  erase: vi.fn(),
}));
vi.mock("../../state/wake", () => ({
  previewWake: preview,
  useWake: (select: (state: { active: boolean }) => boolean) => select(wake),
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
});
afterEach(() => {
  cleanup();
  useHearing.setState({ phase: "idle" });
  useSpeech.setState({ turnId: null });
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
