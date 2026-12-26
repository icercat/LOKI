import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ImportMemory } from "./ImportMemory";

const state = vi.hoisted(() => ({ session: { url: "ws://one" }, welcome: { host_name: "書房" } }));
const serverCall = vi.hoisted(() => vi.fn());
vi.mock("./HostForms", () => ({ serverCall }));
vi.mock("../../lib/platform", () => ({ pickNotes: async () => ["已記住", "送到主機", "留在本機"] }));
vi.mock("../../state/store", () => ({
  useLoki: Object.assign((select: (s: typeof state) => unknown) => select(state), { getState: () => state }),
}));

afterEach(() => {
  cleanup();
  serverCall.mockReset();
});

it("previews locally, filters existing facts, and sends only confirmed text", async () => {
  const refresh = vi.fn(async () => {});
  render(<ImportMemory known={["已記住"]} refresh={refresh} />);
  fireEvent.click(screen.getByText("選擇檔案並預覽"));
  fireEvent.click(await screen.findByLabelText("留在本機"));
  expect(screen.queryByLabelText("已記住")).toBeNull();
  expect(serverCall).not.toHaveBeenCalled();
  serverCall.mockResolvedValueOnce({ added: 1, skipped: 0 });
  fireEvent.click(screen.getByText("匯入 1 則到主機"));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(serverCall).toHaveBeenCalledWith("memory_import", ["送到主機"]);
  expect(screen.queryByLabelText("留在本機")).toBeNull();
});

it("prevents a pending preview from being sent after switching hosts", async () => {
  render(<ImportMemory known={[]} refresh={vi.fn()} />);
  fireEvent.click(screen.getByText("選擇檔案並預覽"));
  const send = await screen.findByText("匯入 3 則到主機");
  state.session = { url: "ws://other" };
  fireEvent.click(send);
  expect(serverCall).not.toHaveBeenCalled();
});
