import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { TurnView } from "../../protocol/TurnView";
import { BOUND } from "../../state/remarks";
import { RemarkPicture } from "./RemarkPicture";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../../state/store", () => ({
  useLoki: (pick: (state: unknown) => unknown) => pick({ session: { mode: "remote", url: "ws://home" } }),
}));
const turn = { id: "remark-1", conversation_id: "remarks-thread", created_at: 1 } as TurnView;
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

it("loads only this device's attachment, showing the saved score and enlarged picture", async () => {
  vi.stubGlobal("IntersectionObserver", undefined);
  invoke.mockResolvedValueOnce(null);
  render(<RemarkPicture turn={turn} />);
  await screen.findByText("截圖保留在原本的電腦上");
  expect(invoke).toHaveBeenCalledWith("remark_picture", { id: turn.id, thread: turn.conversation_id, host: "ws://home" });
  const jpeg = "data:image/jpeg;base64,YWJj";
  invoke.mockResolvedValueOnce({ jpeg, score: 5, threshold: 3 });
  await act(async () => { window.dispatchEvent(new CustomEvent(BOUND, { detail: turn.id })); });
  expect(screen.getByText(/5 \/ 10 分 · 門檻 3/)).toBeTruthy();
  expect(screen.getByAltText("主動搭話時的截圖").getAttribute("src")).toBe(jpeg);
  fireEvent.click(screen.getByRole("button", { name: "放大當時的截圖" }));
  expect(screen.getByAltText("當時的完整截圖").getAttribute("src")).toBe(jpeg);
  fireEvent.click(screen.getByText("關閉"));
  expect(screen.queryByAltText("當時的完整截圖")).toBeNull();
});

it("keeps the score when the oldest photo was cleared for space", async () => {
  vi.stubGlobal("IntersectionObserver", undefined);
  invoke.mockResolvedValueOnce({ jpeg: "", score: 5, threshold: 3 });
  render(<RemarkPicture turn={turn} />);
  await screen.findByText("截圖已依 1 GiB 容量上限清理");
  expect(screen.getByText(/5 \/ 10 分/)).toBeTruthy();
  expect(screen.queryByRole("button")).toBeNull();
});
