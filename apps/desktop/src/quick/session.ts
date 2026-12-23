// The small window holds one conversation while it stays open, and starts
// another after ten quiet minutes. It never creates one just by appearing.
import {
  newConversation,
  openConversation,
  request,
  sendMessage,
  setHome,
  useLoki,
} from "../state/store";

const KEPT = "loki.quick";
export const QUIET_MS = 10 * 60 * 1000;

interface Kept {
  id: string;
  at: number;
}

function read(): Kept | null {
  try {
    const kept = JSON.parse(localStorage.getItem(KEPT) ?? "null") as Partial<Kept> | null;
    return typeof kept?.id === "string" && typeof kept.at === "number"
      ? { id: kept.id, at: kept.at }
      : null;
  } catch {
    return null;
  }
}

const keep = (id: string) =>
  localStorage.setItem(KEPT, JSON.stringify({ id, at: Date.now() } satisfies Kept));

/** Counted from the last thing said, by either side. */
function isRecent(kept: Kept, now: number): boolean {
  const { openId, turns } = useLoki.getState();
  const last = openId === kept.id ? turns.at(-1) : undefined;
  if (last && last.finished_at === null) return true;
  return now - Math.max(kept.at, last?.finished_at ?? 0) < QUIET_MS;
}

const forget = () => useLoki.setState({ openId: null, turns: [], loaded: false, inspecting: null });

function startOver() {
  localStorage.removeItem(KEPT);
  forget();
}

/** It may have been deleted from another window since it was kept. */
async function reopen(id: string): Promise<void> {
  try {
    await request({ type: "conversation.list" });
  } catch {
    return; // Not connected: try again the next time.
  }
  if (useLoki.getState().conversations.some((item) => item.id === id)) await openConversation(id);
  else startOver();
}

/** Shows the kept conversation, or nothing when it has gone quiet. */
export async function resumeQuick(now = Date.now()): Promise<void> {
  const kept = read();
  if (!kept || !isRecent(kept, now)) startOver();
  else if (useLoki.getState().openId !== kept.id) await reopen(kept.id);
}

export async function sendQuick(text: string): Promise<boolean> {
  await resumeQuick();
  if (!useLoki.getState().openId && !(await newConversation())) return false;
  const id = useLoki.getState().openId;
  if (!id) return false;
  keep(id);
  return sendMessage(text);
}

export function claimQuickHome(): void {
  setHome({
    resume: () => resumeQuick(),
    lost: async () => startOver(),
    remembers: false,
  });
}
