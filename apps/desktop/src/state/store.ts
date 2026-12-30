import { create } from "zustand";
import { HostLink, type LinkState, RequestError, type Welcome } from "../lib/socket";
import { canShowScreen, isDesktop, loadSession, onLooked, type Session } from "../lib/platform";
import { archiveHost, RemarkArchive } from "./remarks";
import type { ServerMessage } from "../protocol/ServerMessage";
import type { TurnView } from "../protocol/TurnView";
import { EMPTY, NO_TRUST, isFinished, patchyTurns, reduce, type Timeline } from "./reduce";
import { syncPrompts } from "./promptSync";
import { clearDiagnostics, recordLink, recordMessage, recordOmni } from "./diagnostics";
import { OMNI_MODEL, useAudio, useSpeech, type SpeechLanguage } from "./audioOptions";
import { usePrivacy } from "./privacy";

const LAST_OPEN = "loki.last-open";
const DRAFT = "loki.draft.";
const STATUS_EVERY_MS = 20_000;
const RECONNECT_MS = 20_000;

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

export function useDirectOmni(): boolean {
  const selected = useAudio(state => state.omniDirect);
  const supported = useLoki(state => state.status?.model === OMNI_MODEL);
  return selected && supported;
}

export function directOmni(): boolean {
  return useAudio.getState().omniDirect && get().status?.model === OMNI_MODEL;
}

/** Only this window can authorize playback for the turn it submitted. */
export let omniReply: { id: string; language: SpeechLanguage | null } | null = null;

export interface OmniMedia {
  audio?: string;
  image?: string;
  /** Check again after opening Quick or synchronizing prompts. */
  isCurrent?: () => boolean;
}

/** How a window picks its conversation. The quick window has its own way. */
export interface Home {
  /** Runs each time the host welcomes this window. */
  resume(): Promise<void>;
  /** The open conversation was deleted. */
  lost(): Promise<void>;
  /** Whether the next start opens what was open last. */
  remembers: boolean;
}

let link: HostLink | null = null;
let archive: RemarkArchive | null = null;
let polling: ReturnType<typeof setInterval> | null = null;

function receive(message: ServerMessage): void {
  const before = get();
  void archive?.received(message);
  set(reduce(before, message));
  const after = get();
  recordMessage(message, after.openId, after.stale && !before.stale);
  if (after.stale && !before.stale && after.openId) void openConversation(after.openId);
  // Steps may have been missed along with whatever made a new copy necessary.
  if (message.type === "conversation.snapshot") {
    if (after.inspecting) void inspect(after.inspecting);
    for (const id of patchyTurns(after)) if (id !== after.inspecting) recallSteps(id);
  }
  if (message.type === "conversation.removed" && before.openId === message.data.id) {
    void home.lost();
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

function ask(...question: Parameters<HostLink["request"]>): Promise<ServerMessage> {
  return link ? link.request(...question) : Promise.reject(new RequestError("offline", ""));
}

/** Direct response only. Never post a translation as a conversation turn. */
export async function japaneseSpeech(text: string): Promise<string> {
  const answer = await ask({ type: "speech.translate", data: { text } }, 40_000);
  if (answer.type !== "speech.translated" || !answer.data.text.trim() || answer.data.text.length > 2400) {
    throw new Error("無法取得日文朗讀文字");
  }
  return answer.data.text;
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

// The stable host has its own event bus. Refresh only the sidebar and an
// idle thread that changed, never replace the active streaming snapshot.
let refreshing = false;
export async function refreshLibrary(): Promise<void> {
  const before = get();
  if (refreshing || !home.remembers || before.link !== "online" || !before.loaded ||
      document.hidden || before.turns.some(t => !isFinished(t.status))) return;
  refreshing = true;
  try {
    const previous = before.conversations.find(c => c.id === before.openId);
    const answer = await ask({ type: "conversation.list" });
    const now = get();
    if (!previous || answer.type !== "conversation.list" || now.session !== before.session ||
      now.openId !== previous.id || now.turns !== before.turns) return;
    const fresh = answer.data.items.find(c => c.id === previous.id);
    if (!fresh) await home.lost();
    else if (fresh.updated_at !== previous.updated_at) await openConversation(previous.id);
  } catch {
    // The regular reconnect path obtains the current list after a disconnect.
  } finally {
    refreshing = false;
  }
}

/** Lets the model ask to look. A host that is older than this says no. */
async function offerScreen(): Promise<void> {
  if (await canShowScreen().catch(() => false)) {
    await ask({ type: "screen.offer" }).catch(() => undefined);
  }
}

export function connect(session: Session): void {
  omniReply = null;
  if (get().session?.url !== session.url) clearDiagnostics();
  recordLink(session.error ? "refused" : "connecting");
  link?.close();
  link = null;
  archive = null;
  if (polling) clearInterval(polling);
  // A new link is no news of a dream.
  const { dreams } = get();
  set({ ...EMPTY, dreams, session, welcome: null, refusal: null, inspecting: null, link: "connecting" });
  if (session.error) return;

  link = new HostLink(session, session.device_name, {
    onState: (state, detail) => {
      if (state !== get().link) recordLink(state);
      set({ link: state, refusal: detail ?? null });
    },
    onWelcome: (welcome) => {
      set({ welcome });
      refreshStatus();
      void offerScreen();
      void home.resume();
    },
    onMessage: receive,
  });
  if (home.remembers && isDesktop) {
    const owner = link;
    archive = new RemarkArchive(archiveHost(session), owner.request.bind(owner),
      () => link === owner && get().link === "online", (notice) => set({ notice }));
  }
  polling = setInterval(() => {
    refreshStatus();
    void refreshLibrary();
  }, STATUS_EVERY_MS);
}

export async function start(): Promise<void> {
  if (home.remembers && isDesktop) {
    void onLooked((look) => { void archive?.observed(look); }).catch(console.error);
  }
  connect(await loadSession());
}

async function resume(): Promise<void> {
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

let home: Home = { resume, lost: openLatest, remembers: true };

export function setHome(next: Home): void {
  home = next;
}

export async function openConversation(id: string): Promise<void> {
  if (get().openId !== id) {
    set({ openId: id, turns: [], loaded: false, inspecting: null, ...NO_TRUST });
    if (home.remembers) localStorage.setItem(LAST_OPEN, id);
  }
  await attempt(() => ask({ type: "conversation.open", data: { id } }));
}

/** Resolves to whether the new conversation is open. */
export async function newConversation(): Promise<boolean> {
  const opened = await attempt(async () => {
    const answer = await ask({ type: "conversation.create" });
    if (answer.type !== "conversation.changed") return false;
    await openConversation(answer.data.conversation.id);
    return true;
  });
  return opened === true;
}

export async function deleteConversation(id: string): Promise<void> {
  const done = await attempt(() => ask({ type: "conversation.delete", data: { id } }));
  if (done) localStorage.removeItem(DRAFT + id);
}

/** Resolves when the link is back, or rejects when it will not be soon. */
function reconnected(): Promise<void> {
  return new Promise((resolve, reject) => {
    const settle = (isBack: boolean) => {
      clearTimeout(timer);
      unsubscribe();
      if (isBack) resolve();
      else reject(new RequestError("offline", "the host did not come back"));
    };
    const timer = setTimeout(() => settle(false), RECONNECT_MS);
    const check = (state: LinkState) => {
      if (state === "online") settle(true);
      else if (state === "refused") settle(false);
    };
    const unsubscribe = useLoki.subscribe((state) => check(state.link));
    check(get().link);
  });
}

/**
 * An answer lost with the connection says nothing about whether the host took
 * the message, so the same message is sent again. The host knows its id and
 * never takes it twice.
 */
async function delivered(message: Parameters<typeof ask>[0], allowed?: () => boolean): Promise<ServerMessage> {
  const owner = link;
  const send = () => {
    if (link !== owner) throw new RequestError("offline", "host changed");
    if (allowed && !allowed()) throw new RequestError("cancelled", "");
    return ask(message);
  };
  await syncPrompts("turn");
  if (link !== owner) throw new RequestError("offline", "host changed");
  try {
    return await send();
  } catch (error) {
    const isLost = error instanceof RequestError && ["offline", "timeout"].includes(error.code);
    if (!isLost) throw error;
    await reconnected();
    if (link !== owner) throw error;
    await syncPrompts("turn");
    return send();
  }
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
    pending: null,
    created_at: Date.now(),
    finished_at: null,
  };
}

/** Returns false when the message was not accepted, so the text can be kept. */
export async function sendMessage(text: string, media?: OmniMedia): Promise<boolean> {
  const conversationId = get().openId;
  if (media && !text.trim()) text = media.audio ? "🎙️ 語音訊息" : "看看這張圖片";
  if (!conversationId || !text.trim()) return false;
  const direct = directOmni();
  const automatic = useSpeech.getState().automatic && !usePrivacy.getState().paused;
  const { language } = useAudio.getState();
  const { epoch } = usePrivacy.getState();
  const allowed = () => directOmni() && get().openId === conversationId &&
    (!media || (!usePrivacy.getState().paused && usePrivacy.getState().epoch === epoch && (media.isCurrent?.() ?? true)));
  if (media && !allowed()) {
    notify("錄音或圖片未送出。請確認隱私暫停已解除，並連線到原本的 Omni 主機。");
    return false;
  }
  const id = crypto.randomUUID();
  const turn = placeholder(id, conversationId, text.trim());
  const data = { turn_id: id, conversation_id: conversationId, text };
  const viaOmni = direct && (!!media || automatic);
  const speak = automatic && language === "zh";
  omniReply = viaOmni ? { id, language: automatic ? language : null } : null;
  set((state) => ({ turns: [...state.turns, turn] }));
  const accepted = viaOmni ? await delivered({
    type: "omni.start",
    data: { ...data, speak, ...(media?.audio && { audio: media.audio }), ...(media?.image && { image: media.image }) },
  }, allowed).then(result => {
    recordOmni(!!media?.audio, !!media?.image, speak);
    return result;
  }).catch(error => {
    if (omniReply?.id === id) omniReply = null;
    notify(error instanceof RequestError && error.code === "omni_too_large" ? "訊息編碼後超過 6 MiB，請縮短文字、錄音或縮小圖片再送出。" :
      error instanceof RequestError && error.code === "cancelled" ? "已取消傳送至 Omni。" :
      "Omni 無法接收訊息。請確認主機上的 Qwen2.5-Omni 服務與連線，或稍後再試。");
    return null;
  }) : await attempt(() => delivered({ type: "turn.start", data }));
  if (!accepted) set((state) => ({ turns: state.turns.filter((item) => item.id !== id) }));
  return accepted !== null;
}

export const stopTurn = (id: string) =>
  attempt(() => ask({ type: "turn.cancel", data: { turn_id: id } }));

/** What may come with a yes. */
export interface Given {
  /** Whether it covers what follows for a while. */
  isLasting?: boolean;
  /** The screen, when that was the question: a JPEG in Base64. */
  picture?: string;
}

export const answerTool = (
  turnId: string,
  callId: string,
  allow: boolean,
  { isLasting = false, picture }: Given = {},
) =>
  attempt(() =>
    ask({
      type: "turn.approve",
      data: { turn_id: turnId, call_id: callId, allow, lasting: isLasting, picture },
    }),
  );

/** Everything in the open conversation asks again from now on. */
export async function endTrust(): Promise<void> {
  const id = get().openId;
  if (id) await attempt(() => ask({ type: "trust.end", data: { conversation_id: id } }));
}

const retries = new Map<string, string>();

export async function retryTurn(turn: TurnView): Promise<void> {
  // A second click repeats the first request, which the host accepts once.
  const id = retries.get(turn.id) ?? crypto.randomUUID();
  retries.set(turn.id, id);
  await attempt(() => delivered({ type: "turn.retry", data: { turn_id: id, retry_of: turn.id } }));
  if (get().inspecting === turn.id) set({ inspecting: id });
}

export async function inspect(turnId: string | null): Promise<void> {
  set({ inspecting: turnId });
  if (!turnId) return;
  await attempt(() => ask({ type: "turn.trace", data: { turn_id: turnId } }));
}

/** Asks for the steps of a turn without opening its trace. Nobody is waiting
 *  for them, so failing is no news. */
export function recallSteps(turnId: string): void {
  void ask({ type: "turn.trace", data: { turn_id: turnId } }).catch(() => undefined);
}

export const request = ask;
export const notify = (notice: string) => set({ notice });
export const openSettings = (settingsOpen: boolean) => set({ settingsOpen });
export const dismissNotice = () => set({ notice: null });

export const readDraft = (id: string) => localStorage.getItem(DRAFT + id) ?? "";
export function saveDraft(id: string, text: string): void {
  if (text) localStorage.setItem(DRAFT + id, text);
  else localStorage.removeItem(DRAFT + id);
}

/** Resolves once there is a link to the host, at once if there is one. */
export const whenOnline = (): Promise<void> =>
  new Promise((resolve) => {
    if (useLoki.getState().link === "online") return resolve();
    const stop = useLoki.subscribe(({ link: state }) => {
      if (state !== "online") return;
      stop();
      resolve();
    });
  });
