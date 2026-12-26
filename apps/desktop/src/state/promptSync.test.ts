import { beforeEach, expect, it, vi } from "vitest";
import { RequestError } from "../lib/socket";
import { syncPrompts, usePromptSync } from "./promptSync";

const mocks = vi.hoisted(() => ({
  native: vi.fn(), ask: vi.fn(), notify: vi.fn(),
  session: { mode: "remote", url: "ws://fixture" },
  welcome: { can_configure: true, device_id: "a" }, link: "online",
}));
vi.mock("../lib/platform", () => ({ isDesktop: true }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.native }));
vi.mock("./store", () => ({
  request: mocks.ask, notify: mocks.notify, useLoki: { getState: () => mocks },
}));
const local = "a".repeat(64);
const original = "b".repeat(64);
const edited = "c".repeat(64);
const docs = { personality: "character", system_prompt: "extra" };
let base: string | null;
let revision: string;
let enabled: boolean;
const result = (revision: string, backup?: string) => ({ type: "settings.form", data: { value: { revision, backup } } });

beforeEach(() => {
  vi.clearAllMocks();
  mocks.welcome = { can_configure: true, device_id: "a" };
  mocks.session = { mode: "remote", url: "ws://fixture" };
  base = null;
  revision = original;
  enabled = true;
  mocks.native.mockImplementation(async (_cmd, { change }) => {
    if (change.action === "enable") enabled = true;
    if (change.action === "disable") enabled = false;
    if (change.action === "commit") base = change.revision;
    return { enabled, base, revision: local, backup: change.backup ?? null, updatedAt: 12,
      docs: change.action === "documents" ? docs : undefined };
  });
  mocks.ask.mockImplementation(async ({ data }) => {
    if (data.action === "prompt_status") return result(revision);
    expect(data.action).toBe("prompt_sync");
    expect(data.value).toEqual({ expected: revision, docs });
    revision = local;
    return result(revision, "sync-42");
  });
});

it("the first client copy takes precedence and unchanged turns send only a digest check", async () => {
  await syncPrompts("turn");
  expect(base).toBe(local);
  expect(usePromptSync.getState()).toMatchObject({ status: "ok", backup: "sync-42" });
  expect(mocks.ask.mock.calls.map(([m]) => m.data.action)).toEqual(["prompt_status", "prompt_sync"]);
  vi.clearAllMocks();
  await syncPrompts("turn");
  expect(mocks.ask).toHaveBeenCalledExactlyOnceWith({ type: "settings.form", data: { action: "prompt_status", value: null } }, 4000);
  expect(mocks.native).toHaveBeenCalledTimes(1);
});

it("never overwrites unreviewed server changes, even when the server changes again during confirmation", async () => {
  base = local;
  await syncPrompts("turn");
  expect(usePromptSync.getState().status).toBe("conflict");
  revision = edited;
  await syncPrompts("overwrite");
  expect(revision).toBe(edited);
  expect(mocks.ask).toHaveBeenCalledTimes(2);
  await syncPrompts("overwrite");
  expect(revision).toBe(local);
});

it("prevents old servers, disabled pairs or a changed connection from receiving the documents", async () => {
  mocks.welcome.can_configure = false;
  await syncPrompts("turn");
  expect(mocks.native).not.toHaveBeenCalled();
  mocks.welcome.can_configure = true;
  await syncPrompts("disable");
  await syncPrompts("turn");
  expect(mocks.ask).not.toHaveBeenCalled();
  mocks.ask.mockRejectedValueOnce(new RequestError("settings_failed", "伺服器不支援這個操作"));
  await syncPrompts("enable");
  await syncPrompts("turn");
  expect(usePromptSync.getState().status).toBe("unsupported");
  expect(mocks.ask).toHaveBeenCalledOnce();
  mocks.ask.mockImplementationOnce(async () => {
    mocks.session = { mode: "remote", url: "ws://another" };
    return result(original);
  });
  await syncPrompts("now");
  expect(mocks.ask).toHaveBeenCalledTimes(2);
  expect(JSON.stringify(mocks.ask.mock.calls)).not.toContain("character");
});

it("does not serialize prompt text into diagnostics or try another provider after a failure", async () => {
  mocks.ask.mockRejectedValueOnce(new Error("secret diagnostics"));
  await syncPrompts("turn");
  expect(usePromptSync.getState().status).toBe("error");
  expect(JSON.stringify(usePromptSync.getState())).not.toContain("secret");
  expect(mocks.ask).toHaveBeenCalledOnce();
  expect(base).toBeNull();
});
