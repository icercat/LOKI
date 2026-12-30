import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { gpuReport } from "../../lib/platform";
import { useLoki, openConversation } from "../../state/store";
import {
  clearDiagnostics, EVENT_LIMIT, followRuntimeErrors, recordLink, recordMessage, useDiagnostics,
} from "../../state/diagnostics";
import { Reply } from "../thread/Reply";
import { DebugConsole } from "./DebugConsole";

vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(),
  gpuReport: vi.fn(async () => ({
    nvml: null, problem: null,
    windows: [{ card: "AMD Radeon", used_mb: 76, total_mb: 2021, free_mb: 1945 }],
  })),
}));
vi.mock("../../state/store", async original => ({
  ...await original<typeof import("../../state/store")>(),
  openConversation: vi.fn(async () => undefined),
}));

afterEach(() => {
  cleanup();
  clearDiagnostics();
  useLoki.setState(useLoki.getInitialState(), true);
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

it("compares wire and rendered counts without copying private fields", async () => {
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue(undefined);
  const session = { mode: "remote" as const, token: "private-token", url: "ws://private-url", device_name: "private-pc", error: null };
  useLoki.setState({ link: "online", openId: "private-id", session, status: {
    version: "0.3.21", vram: { card: "private-remote", used_mb: 512, total_mb: 16384 },
  } as never });
  const text = '你好🌙\n```ui\n{"type":"choices","options":["private-coffee","private-tea"]}\n```';
  recordMessage({ type: "turn.status", data: { turn: {
    conversation_id: "private-id", status: "completed", attempt: 2, reply_text: text,
    usage: { output_tokens: 43 }, user_text: "private-question",
  } as never } }, "private-id", false);
  render(<><Reply name="Loki" text={text} turnId="private-id" isLive isDone /><DebugConsole /></>);
  await screen.findByText("AMD Radeon");
  screen.getByText("76 / 2021 MiB");
  screen.getByText("512 / 16384 MiB");
  const log = within(screen.getByRole("list", { name: "近期事件" }));
  log.getByText(/第 2 次.*43 tokens/);
  log.getByText("解析正文 3 字 · 顯示 3 字 · 選項 2/2");
  await act(async () => fireEvent.click(screen.getByText("複製診斷摘要")));
  expect(copy.mock.calls[0]?.[0]).toContain("選項 2/2");
  expect(copy.mock.calls[0]?.[0]).not.toMatch(/private|你好/);
  await act(async () => fireEvent.click(screen.getByText("重新讀取對話")));
  expect(openConversation).toHaveBeenCalledWith("private-id");
  fireEvent.click(screen.getByText("清除"));
  expect(useDiagnostics.getState()).toEqual([]);
});

it("bounds errors, ignores private error details and keeps working without GPU metrics", async () => {
  vi.mocked(gpuReport).mockRejectedValueOnce(new Error("private-driver"));
  for (let n = 0; n < EVENT_LIMIT + 5; n++) recordLink("connecting");
  const stop = followRuntimeErrors();
  window.dispatchEvent(new ErrorEvent("error", { message: "private-error" }));
  stop();
  expect(useDiagnostics.getState()).toHaveLength(EVENT_LIMIT);
  const { container } = render(<DebugConsole />);
  await screen.findByText("本機顯卡查詢失敗");
  fireEvent.click(screen.getByText("只看異常"));
  screen.getByText(/未處理的程式錯誤/);
  expect(screen.getAllByText("異常")).toHaveLength(1);
  expect(container.textContent).not.toContain("private");
  expect(screen.getByText("重新讀取對話").hasAttribute("disabled")).toBe(true);
  await act(async () => fireEvent.click(screen.getByText("更新本機讀數")));
  screen.getByText("AMD Radeon");
});
