import { create } from "zustand";
import { HostLink, type LinkState, RequestError, type Welcome } from "../lib/socket";
import { loadSession, type Session } from "../lib/platform";
import type { ServerMessage } from "../protocol/ServerMessage";
import type { TurnView } from "../protocol/TurnView";
import { EMPTY, isFinished, reduce, type Timeline } from "./reduce";

const LAST_OPEN = "loki.last-open";
const DRAFT = "loki.draft.";
const STATUS_EVERY_MS = 20_000;

export interface LokiState extends Timeline {
  session: Session | null;
  link: LinkState;
  refusal: string | null;
  welcome: Welcome | null;
  /** The turn whose trace is open. */
  inspecting: string | null;
  settingsOpen: boolean;
  notice: string | null;
}

export const useLoki = create<LokiState>(() => ({
  ...EMPTY,
  session: null,
  link: "connecting",
  refusal: null,
  welcome: null,
  inspecting: null,
  settingsOpen: false,
  notice: null,
}));

const { getState: get, setState: set } = useLoki;

let link: HostLink | null = null;
let polling: ReturnType<typeof setInterval> | null = null;

function receive(message: ServerMessage): void {
  const before = get();
  set(reduce(before, message));
  const after = get();
  if (after.stale && !before.stale && after.openId) void openConversation(after.openId);
  if (message.type === "conversation.removed" && before.openId === message.data.id) {
    void openLatest();
  }
}

const problem = (error: unknown): string => {
  const code = error instanceof RequestError ? error.code : "";
  if (code === "offline") return "目前沒有連線，稍候再試";
  if (code === "timeout") return "主機沒有回應，稍候再試";
  if (code === "not_retryable") return "只有最後一則可以重試";
  if (code === "not_found") return "這段對話已刪除";
  return "主機無法完成這個動作";
};

function ask(message: Parameters<HostLink["request"]>[0]): Promise<ServerMessage> {
  return link ? link.request(message) : Promise.reject(new RequestError("offline", ""));
}

/** Runs an action and shows a notice if the host refuses it. */
async function attempt<T>(action: () => Promise<T>): Promise<T | null> {
  try {
    return await action();
  } catch (error) {
    set({ notice: problem(error) });
    return null;
  }
}

const refreshStatus = () => void ask({ type: "status.get" }).catch(() => undefined);

export function connect(session: Session): void {
  link?.close();
  link = null;
  if (polling) clearInterval(polling);
  set({ ...EMPTY, session, welcome: null, refusal: null, inspecting: null, link: "connecting" });
  if (session.error) return;

  link = new HostLink(session, session.device_name, {
    onState: (state, detail) => set({ link: state, refusal: detail ?? null }),
    onWelcome: (welcome) => {
      set({ welcome });
      void resume();
    },
    onMessage: receive,
  });
  polling = setInterval(refreshStatus, STATUS_EVERY_MS);
}

export async function start(): Promise<void> {
  connect(await loadSession());
}

async function resume(): Promise<void> {
  refreshStatus();
  await attempt(async () => {
    await ask({ type: "conversation.list" });
    const { openId, conversations } = get();
    const wanted = openId ?? localStorage.getItem(LAST_OPEN);
    const known = conversations.find((item) => item.id === wanted);
    await (known ? openConversation(known.id) : openLatest());
  });
}

async function openLatest(): Promise<void> {
  const latest = get().conversations[0];
  await (latest ? openConversation(latest.id) : newConversation());
}

export async function openConversation(id: string): Promise<void> {
  if (get().openId !== id) {
    set({ openId: id, turns: [], loaded: false, inspecting: null });
    localStorage.setItem(LAST_OPEN, id);
  }
  await attempt(() => ask({ type: "conversation.open", data: { id } }));
}

export async function newConversation(): Promise<void> {
  await attempt(async () => {
    const answer = await ask({ type: "conversation.create" });
    if (answer.type === "conversation.changed") {
      await openConversation(answer.data.conversation.id);
    }
  });
}

export async function deleteConversation(id: string): Promise<void> {
  const done = await attempt(() => ask({ type: "conversation.delete", data: { id } }));
  if (done) localStorage.removeItem(DRAFT + id);
}

/** Shows the message at once; the host's version replaces it. */
function placeholder(id: string, conversationId: string, text: string): TurnView {
  const { turns, welcome } = get();
  return {
    id,
    conversation_id: conversationId,
    position: (turns.at(-1)?.position ?? -1) + 1,
    attempt: 1,
    status: "queued",
    user_text: text,
    reply_text: "",
    device: welcome?.device_name ?? "",
    error: null,
    usage: null,
    created_at: Date.now(),
    finished_at: null,
  };
}

/** Returns false when the message was not accepted, so the text can be kept. */
export async function sendMessage(text: string): Promise<boolean> {
  const conversationId = get().openId;
  if (!conversationId || !text.trim()) return false;
  const id = crypto.randomUUID();
  const turn = placeholder(id, conversationId, text.trim());
  set((state) => ({ turns: [...state.turns, turn] }));
  const accepted = await attempt(() =>
    ask({ type: "turn.start", data: { turn_id: id, conversation_id: conversationId, text } }),
  );
  if (!accepted) set((state) => ({ turns: state.turns.filter((item) => item.id !== id) }));
  return accepted !== null;
}

export const stopTurn = (id: string) =>
  attempt(() => ask({ type: "turn.cancel", data: { turn_id: id } }));

export async function retryTurn(turn: TurnView): Promise<void> {
  const id = crypto.randomUUID();
  await attempt(() => ask({ type: "turn.retry", data: { turn_id: id, retry_of: turn.id } }));
  if (get().inspecting === turn.id) set({ inspecting: id });
}

export async function inspect(turnId: string | null): Promise<void> {
  set({ inspecting: turnId });
  if (!turnId) return;
  const turn = get().turns.find((item) => item.id === turnId);
  const steps = get().traces[turnId];
  const complete = steps?.[0]?.seq === 0 && turn && !isFinished(turn.status);
  if (!complete) await attempt(() => ask({ type: "turn.trace", data: { turn_id: turnId } }));
}

export const request = ask;
export const openSettings = (settingsOpen: boolean) => set({ settingsOpen });
export const dismissNotice = () => set({ notice: null });
export const showNotice = (notice: string) => set({ notice });

export const readDraft = (id: string) => localStorage.getItem(DRAFT + id) ?? "";
export function saveDraft(id: string, text: string): void {
  if (text) localStorage.setItem(DRAFT + id, text);
  else localStorage.removeItem(DRAFT + id);
}
