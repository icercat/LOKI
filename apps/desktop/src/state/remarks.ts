import { invoke } from "@tauri-apps/api/core";
import type { HostLink } from "../lib/socket";
import type { Look, Session } from "../lib/platform";
import type { ServerMessage } from "../protocol/ServerMessage";

export const archiveHost = (session: Session) => session.mode === "remote" ? session.url : "";
export const isRemarkThread = (id: string) => id.startsWith("remarks-");
export const BOUND = "loki-remark-bound";
export const pictureFor = (host: string, thread: string, id: string) =>
  invoke<{ jpeg: string; score: number | null; threshold: number | null } | null>("remark_picture", { host, thread, id });

type Pending = { id: string; text: string };

/** One writer on the main window. Reconnection retries the same immutable
 * turn id, and a caption is acknowledged locally only after server commit. */
export class RemarkArchive {
  private work = Promise.resolve();

  constructor(
    private host: string,
    private request: HostLink["request"],
    private current: () => boolean,
    private notify: (notice: string) => void,
  ) {}

  private enqueue(action: () => Promise<void>) {
    this.work = this.work.then(action).catch((error) => {
      if (this.current()) this.notify("主動搭話的本機截圖同步失敗，請檢查連線和版本。" + String(error));
    });
    return this.work;
  }

  observed(look: Look) {
    if (look.feedback_id || look.debug?.manual !== false || look.outcome.kind !== "said") return;
    return this.ready(look.debug.archive_error ?? null);
  }

  /** A reviewable remark becomes eligible only after the native hold ends.
   * The event carries no caption or screenshot, and only our host can flush. */
  ready(problem: string | null) {
    if (problem) {
      this.notify("無法儲存主動搭話截圖。" + problem);
      return;
    }
    return this.enqueue(() => this.flush());
  }

  received(message: ServerMessage) {
    if (message.type === "conversation.removed" && isRemarkThread(message.data.id)) {
      return this.enqueue(() => this.forget(message.data.id));
    }
    if (message.type === "conversation.list") {
      // An authoritative list also catches deletion from a different device
      // while this Client was offline. Never infer deletion from a disconnect.
      const known = new Set(message.data.items.map((c) => c.id));
      return this.enqueue(async () => {
        const threads = await invoke<string[]>("remark_threads", { host: this.host });
        if (!this.current()) return;
        for (const thread of threads) if (!known.has(thread)) await this.forget(thread);
        await this.flush();
      });
    }
  }

  private async forget(thread: string) {
    await invoke("forget_remarks", { host: this.host, thread });
  }

  private async flush() {
    const host = this.host;
    while (this.current()) {
      const rows = await invoke<Pending[]>("pending_remarks", { host });
      if (!rows.length) return;
      for (const { id, text } of rows) {
        if (!this.current()) return;
        const reply = await this.request({ type: "conversation.remark", data: { turn_id: id, text } });
        if (reply.type !== "turn.status" || reply.data.turn.id !== id ||
            !isRemarkThread(reply.data.turn.conversation_id) || reply.data.turn.reply_text !== text) {
          throw new Error("請將 Server 更新至 0.3.12。");
        }
        await invoke("bind_remark", { host, id, thread: reply.data.turn.conversation_id });
        window.dispatchEvent(new CustomEvent(BOUND, { detail: id }));
      }
      if (rows.length < 50) return;
    }
  }
}
