import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { isDesktop } from "../lib/platform";
import { RequestError } from "../lib/socket";
import { notify, request, useLoki } from "./store";

type Action = "inspect" | "enable" | "disable" | "now" | "overwrite" | "turn";
type Status = "idle" | "ok" | "conflict" | "unsupported" | "error";
interface State {
  enabled: boolean;
  busy: boolean;
  status: Status;
  message: string;
  backup: string | null;
  updatedAt: number | null;
}
interface Profile {
  enabled: boolean;
  base: string | null;
  backup: string | null;
  updatedAt: number | null;
  revision: string | null;
  docs?: { personality: string; system_prompt: string };
}
const empty: State = { enabled: false, busy: false, status: "idle", message: "", backup: null, updatedAt: null };
export const usePromptSync = create<State>(() => empty);
const upgrade = "請將伺服器更新至 0.3.17 或更新版本，聊天仍可繼續。";
const conflict = "伺服器的內容已變更，兩邊的版本都已保留。";
const hash = (value: unknown): value is string => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
let previousWelcome: unknown;
let conflictingRevision: string | undefined;
let queue = Promise.resolve();

// Queue only this device's checks. The server also checks the old revision
// under its own lock, including when main and quick are both sending a turn.
export function syncPrompts(action: Action): Promise<void> {
  const { session, welcome } = useLoki.getState();
  if (!isDesktop || session?.mode !== "remote" || !welcome?.can_configure || !welcome.device_id) {
    if (action === "inspect") usePromptSync.setState(empty);
    return Promise.resolve();
  }
  const device = welcome.device_id;
  const current = () => {
    const state = useLoki.getState();
    return state.session === session && state.welcome === welcome && state.link === "online";
  };
  const bound = async (change: object) => {
    if (!current()) throw new Error();
    return invoke<Profile>("prompt_profile", { host: session.url, device, change });
  };
  const remote = async (name: "prompt_status" | "prompt_sync", value: unknown = null) => {
    if (!current()) throw new Error();
    const reply = await request({ type: "settings.form", data: { action: name, value } }, 4_000);
    if (reply.type !== "settings.form") throw new Error();
    const result = reply.data.value as { revision?: unknown; backup?: unknown } | null;
    if (!hash(result?.revision)) throw new Error();
    return { revision: result.revision, backup: typeof result.backup === "string" ? result.backup : null };
  };
  const run = async () => {
    if (!current()) return;
    if (previousWelcome !== welcome) {
      previousWelcome = welcome;
      conflictingRevision = undefined;
      usePromptSync.setState(empty);
    }
    const prior = usePromptSync.getState();
    const show = (status: Status, message: string) => {
      if (!current()) return;
      usePromptSync.setState({ status, message });
      if (action === "turn" && status !== prior.status && status !== "ok" && status !== "idle") notify(message);
    };
    const reflect = (p: Profile) => {
      if (current()) usePromptSync.setState({ enabled: p.enabled, backup: p.backup, updatedAt: p.updatedAt });
    };
    usePromptSync.setState({ busy: true });
    try {
      if (action === "enable" || action === "disable") {
        const next = await bound({ action });
        reflect(next);
        if (!next.enabled) return show("idle", "");
      }
      const local = await bound({ action: "inspect" });
      reflect(local);
      if (!local.enabled) return show("idle", "");
      if (!hash(local.revision)) throw new Error();
      // Old hosts receive no file data. Don't keep probing the same connection.
      if (prior.status === "unsupported" && action === "turn") return;
      const check = await remote("prompt_status");
      let backup: string | null = null;
      if (check.revision !== local.revision) {
        const override = action === "overwrite" && check.revision === conflictingRevision;
        if (local.base && check.revision !== local.base && !override) {
          conflictingRevision = check.revision;
          return show("conflict", conflict);
        }
        if (action === "inspect") return show("idle", "下次送出對話前會同步本機版本。");
        // Do not read the text into JS when both digests already match.
        const source = await bound({ action: "documents", revision: local.revision });
        if (!source.enabled || !source.docs || source.base !== local.base) throw new Error();
        const saved = await remote("prompt_sync", { expected: check.revision, docs: source.docs });
        if (saved.revision !== local.revision) throw new Error();
        backup = saved.backup;
      }
      if (local.base !== local.revision || backup) {
        reflect(await bound({ action: "commit", revision: local.revision, backup }));
      }
      conflictingRevision = undefined;
      show("ok", "目前角色的個性與系統提示詞已同步。");
    } catch (e) {
      if (e instanceof RequestError && e.code === "settings_failed" && e.message.includes("不支援這個操作")) {
        show("unsupported", upgrade);
      } else {
        show("error", "同步未完成，請檢查連線、管理權限及檔案格式。本次沿用主機設定。");
      }
    } finally {
      usePromptSync.setState({ busy: false });
    }
  };
  queue = queue.then(run, run);
  return queue;
}
