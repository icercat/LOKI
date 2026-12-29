import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ImportMemory } from "./ImportMemory";

const state = vi.hoisted(() => ({
  session: { url: "ws://one" }, welcome: { host_name: "書房", owner: true, can_configure: false }, link: "online",
}));
const serverCall = vi.hoisted(() => vi.fn());
const pickNotes = vi.hoisted(() => vi.fn());
vi.mock("./HostForms", () => ({ serverCall }));
vi.mock("../../lib/platform", () => ({ pickNotes }));
vi.mock("../../state/store", () => ({
  useLoki: Object.assign((select: (s: typeof state) => unknown) => select(state), { getState: () => state }),
}));

beforeEach(() => {
  state.session = { url: "ws://one" };
  state.welcome = { host_name: "書房", owner: true, can_configure: false };
  pickNotes.mockResolvedValue(["已記住", "送到主機", "留在本機"]);
});
afterEach(() => {
  cleanup();
  serverCall.mockReset();
  pickNotes.mockReset();
});

it("previews locally, filters existing facts, and sends only confirmed text", async () => {
  const refresh = vi.fn(async () => {});
  render(<ImportMemory known={["已記住"]} refresh={refresh} />);
  fireEvent.click(screen.getByText("選擇檔案並預覽"));
  fireEvent.click(await screen.findByLabelText("留在本機"));
  expect(screen.queryByLabelText("已記住")).toBeNull();
  expect(serverCall).not.toHaveBeenCalled();
  serverCall.mockResolvedValueOnce({ added: 1, skipped: 0 });
  expect(screen.getByText("從檔案匯入個人記憶")).toBeTruthy();
  fireEvent.click(screen.getByText("匯入 1 則到個人記憶"));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(serverCall).toHaveBeenCalledWith("memory_import", ["送到主機"]);
  expect(screen.queryByLabelText("留在本機")).toBeNull();
});

it("prevents a pending preview from being sent after switching hosts", async () => {
  render(<ImportMemory known={[]} refresh={vi.fn()} />);
  fireEvent.click(screen.getByText("選擇檔案並預覽"));
  const send = await screen.findByText("匯入 3 則到個人記憶");
  state.session = { url: "ws://other" };
  fireEvent.click(send);
  expect(serverCall).not.toHaveBeenCalled();
});

it("sends only the checked knowledge rows and never falls back to personal memory on an older host", async () => {
  state.welcome = { host_name: "遠端", owner: false, can_configure: true };
  const refresh = vi.fn(async () => {});
  render(<ImportMemory target="knowledge" refresh={refresh} />);
  fireEvent.click(screen.getByRole("button", { name: "選擇知識庫檔案並預覽" }));
  fireEvent.click(await screen.findByLabelText("留在本機"));
  expect(serverCall).not.toHaveBeenCalled();
  serverCall.mockRejectedValueOnce(new Error("old server"));
  const send = screen.getByText("匯入 2 則到知識庫");
  fireEvent.click(send);
  await screen.findByText(/0\.3\.20/);
  expect(serverCall).toHaveBeenCalledExactlyOnceWith("knowledge_import", ["已記住", "送到主機"]);
  expect(refresh).not.toHaveBeenCalled();
  serverCall.mockResolvedValueOnce({ added: 1, skipped: 1 });
  fireEvent.click(send);
  await screen.findByText(/知識庫已新增 1 則，略過 1 則/);
  expect(refresh).toHaveBeenCalledOnce();
});

it("does not send a preview to a different session at the same address", async () => {
  const view = render(<ImportMemory target="knowledge" refresh={vi.fn()} />);
  fireEvent.click(screen.getByText("選擇檔案並預覽"));
  await screen.findByText("匯入 3 則到知識庫");
  state.session = { ...state.session };
  view.rerender(<ImportMemory target="knowledge" refresh={vi.fn()} />);
  expect(screen.queryByRole("checkbox")).toBeNull();
  expect(serverCall).not.toHaveBeenCalled();
});

it.each([Array(101).fill("x"), ["字".repeat(501)]].map(notes => ({ notes })))(
  "refuses a knowledge file outside the host limits", async ({ notes }) => {
    pickNotes.mockResolvedValueOnce(notes);
    render(<ImportMemory target="knowledge" refresh={vi.fn()} />);
    fireEvent.click(screen.getByText("選擇檔案並預覽"));
    await screen.findByText(/請先整理檔案/);
    expect(screen.queryByRole("checkbox")).toBeNull();
    expect(serverCall).not.toHaveBeenCalled();
  },
);
