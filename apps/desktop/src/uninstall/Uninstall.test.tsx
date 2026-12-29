import { invoke } from "@tauri-apps/api/core";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { Uninstall } from "./Uninstall";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const call = vi.mocked(invoke);
const button = (name: RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const checkbox = (name: RegExp) => screen.getByRole<HTMLInputElement>("checkbox", { name });
const type = (value: string) => fireEvent.change(screen.getByRole("textbox"), { target: { value } });

async function open() {
  call.mockResolvedValueOnce({
    zh: false,
    entries: [
      { id: 1, kind: "local", path: "C:\\Loki", blocked: null },
      { id: 2, kind: "models", path: "C:\\Helpers", blocked: null },
      { id: 3, kind: "web", path: "C:\\WebView", blocked: "In use" },
      { id: 4, kind: "token", path: "Pairing key", blocked: null },
      { id: 5, kind: "folder", path: "D:\\Folder & files", blocked: null },
      { id: 6, kind: "custom", path: "D:\\Override", blocked: null },
    ],
    warnings: [],
  });
  render(<StrictMode><Uninstall /></StrictMode>);
  await screen.findByRole("button", { name: /Keep data/ });
}

afterEach(() => {
  cleanup();
  call.mockReset();
});

it("keeps everything by default and skips deletion entirely", async () => {
  await open();
  expect(screen.queryAllByRole("checkbox", { checked: true })).toHaveLength(0);
  fireEvent.click(button(/Keep data/));
  expect(call.mock.calls).toEqual([["uninstall_manifest"], ["uninstall_finish", { proceed: true }]]);
});

it("bulk selects only available Loki data and proceeds automatically after success", async () => {
  await open();
  call.mockResolvedValueOnce({ cancelled: false, errors: [] });
  expect(checkbox(/WebView/).disabled).toBe(true);
  fireEvent.click(button(/Select all Loki/));
  expect(checkbox(/Folder & files/).checked).toBe(false);
  expect(checkbox(/Override/).checked).toBe(false);
  fireEvent.click(button(/Review deletion/));
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(call).toHaveBeenCalledTimes(1);
  fireEvent.click(button(/Delete and uninstall/));
  expect(button(/Delete and uninstall/).disabled).toBe(true);
  expect(button(/Back/).disabled).toBe(true);
  expect(call).toHaveBeenCalledWith("uninstall_apply", { ids: [1, 2, 4], confirmation: "" });
  await waitFor(() => expect(call).toHaveBeenCalledWith("uninstall_finish", { proceed: true }));
});

it.each([
  { id: 5, name: /Folder & files/, path: "D:\\Folder & files" },
  { id: 6, name: /Override/, path: "D:\\Override" },
])(
  "requires fresh confirmation for external entry $id alone, including after native cancellation",
  async ({ id, name, path }) => {
    await open();
    call.mockResolvedValueOnce({ cancelled: true, errors: [] });
    fireEvent.click(checkbox(name));
    fireEvent.click(button(/Select all Loki/));
    fireEvent.click(button(/Deselect all Loki/));
    fireEvent.click(button(/Review deletion/));
    expect(screen.getByText(path)).toBeTruthy();
    type("delete");
    expect(button(/Delete and uninstall/).disabled).toBe(true);
    type("DELETE");
    fireEvent.click(button(/Back/));
    fireEvent.click(button(/Review deletion/));
    expect(button(/Delete and uninstall/).disabled).toBe(true);
    type("DELETE");
    fireEvent.click(button(/Delete and uninstall/));
    await screen.findByText(/Deletion cancelled/);
    expect(button(/Delete and uninstall/).disabled).toBe(true);
    expect(call.mock.calls).toEqual([["uninstall_manifest"], ["uninstall_apply", { ids: [id], confirmation: "DELETE" }]]);
  },
);

it("returns to the choices when a protected nested folder prevents removal", async () => {
  await open();
  call.mockResolvedValueOnce({ validation: "Nested folder protected", cancelled: false, errors: [] });
  fireEvent.click(checkbox(/Folder & files/));
  fireEvent.click(button(/Review deletion/));
  type("DELETE");
  fireEvent.click(button(/Delete and uninstall/));
  await screen.findByText("Nested folder protected");
  expect(screen.queryByRole("textbox")).toBeNull();
  fireEvent.click(checkbox(/Folder & files/));
  expect(button(/Keep data/).disabled).toBe(false);
  expect(call).toHaveBeenCalledTimes(2);
});

it.each([false, true])("only offers stop or continue after partial deletion (proceed %s)", async (proceed) => {
  await open();
  call.mockResolvedValueOnce({ cancelled: false, errors: ["Could not remove C:\\Helpers"] });
  fireEvent.click(checkbox(/Downloaded helpers/));
  fireEvent.click(button(/Review deletion/));
  fireEvent.click(button(/Delete and uninstall/));
  await screen.findByText("Could not remove C:\\Helpers");
  expect(screen.getByText(/may already have been deleted/)).toBeTruthy();
  expect(screen.getAllByRole("button")).toHaveLength(2);
  expect(call).toHaveBeenCalledTimes(2);
  fireEvent.click(button(proceed ? /Continue uninstall/ : /Stop uninstall/));
  expect(call).toHaveBeenCalledWith("uninstall_finish", { proceed });
});

it("refuses ambiguous IDs shared by a local item and an external folder", async () => {
  call.mockResolvedValueOnce({
    zh: true,
    entries: [
      { id: 1, kind: "local", path: "C:\\Loki", blocked: null },
      { id: 1, kind: "custom", path: "D:\\Override", blocked: null },
    ],
    warnings: [],
  });
  render(<Uninstall />);
  await screen.findByText(/識別碼相同/);
  expect(screen.queryByRole("checkbox")).toBeNull();
  fireEvent.click(button(/取消/));
  expect(call).toHaveBeenCalledWith("uninstall_finish", { proceed: false });
});
