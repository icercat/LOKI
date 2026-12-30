// The small window holds one conversation while it stays open, and starts
// another after ten quiet minutes. It never creates one just by appearing.
import { isTimerRunning } from "../genui/Timer";
import { loadSession } from "../lib/platform";
import {
  connect,
  newConversation,
  type OmniMedia,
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
  if (isTimerRunning()) return true;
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
export async function resumeQuick(now = Date.now(), isStale = false): Promise<void> {
  const kept = read();
  if (!kept || !isRecent(kept, now)) startOver();
  else if (useLoki.getState().openId !== kept.id || isStale) await reopen(kept.id);
}

export async function sendQuick(text: string, media?: OmniMedia): Promise<boolean> {
  const session = useLoki.getState().session;
  await resumeQuick();
  if (media && (session !== useLoki.getState().session || media.isCurrent?.() === false)) return false;
  if (!useLoki.getState().openId && !(await newConversation())) return false;
  const id = useLoki.getState().openId;
  if (!id) return false;
  keep(id);
  if (media && session !== useLoki.getState().session) return false;
  return media ? sendMessage(text, media) : sendMessage(text);
}

export function claimQuickHome(): void {
  setHome({
    // What was said while the connection was down is missing here.
    resume: () => resumeQuick(Date.now(), true),
    lost: async () => startOver(),
    remembers: false,
  });
}

const LOOK_AGAIN_MS = 2_000;

/** A setting changed in the main window may start the host at another address. */
export async function followHost(): Promise<void> {
  const known = useLoki.getState().session;
  const session = await loadSession().catch(() => null);
  const isSame = session?.url === known?.url && session?.token === known?.token;
  if (session && (!isSame || session.error !== known?.error)) connect(session);
}

/** Asks where the host is for as long as it cannot be reached. */
export function watchHost(): () => void {
  const timer = setInterval(() => {
    if (useLoki.getState().link !== "online") void followHost();
  }, LOOK_AGAIN_MS);
  return () => clearInterval(timer);
}
