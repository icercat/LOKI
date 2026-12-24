import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { Session } from "../../lib/platform";
import { HostForms, serverForms, type ServerValues } from "./HostForms";
import { FileSection } from "./FileSection";

const request = vi.hoisted(() => vi.fn());
vi.mock("../../state/store", () => ({ request }));

afterEach(() => {
  cleanup();
  request.mockReset();
});

it("edits a server directory without opening a local picker or writing local preferences", async () => {
  const session = { mode: "remote", url: "wss://example.test" } as Session;
  const saved = { files: { folders: [], write: false } } as unknown as ServerValues;
  const update = vi.fn();
  const actions = serverForms(session, saved, update);
  const change = { folders: ["/srv/notes"], write: false };
  const next = { files: change };
  request.mockResolvedValue({ type: "settings.form", data: { value: next } });
  render(
    <HostForms.Provider value={{ saved, actions, installed: vi.fn() }}>
      <FileSection saved={saved.files} onApplied={vi.fn()} />
    </HostForms.Provider>,
  );
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "/srv/notes" } });
  fireEvent.click(screen.getByText("加入資料夾"));
  await waitFor(() => expect(update).toHaveBeenCalledWith(next, true));
  expect(request).toHaveBeenCalledWith({
    type: "settings.form",
    data: { action: "save", value: { section: "files", previous: saved.files, change } },
  }, 90_000);
});
