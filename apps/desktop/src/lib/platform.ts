import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ErrorKind } from "../protocol/ErrorKind";

/** Where the app gets its host from. `error` is set when it could not start. */
export interface Session {
  mode: "embedded" | "remote";
  url: string;
  token: string;
  device_name: string;
  error: string | null;
}

export interface Settings {
  mode: "embedded" | "remote";
  remote_url: string;
  model: ModelSettings;
  memory: MemorySettings;
  voice: VoiceSettings;
  hearing: HearingSettings;
  dream: DreamSettings;
  commands: CommandSettings;
  files: FileSettings;
  search: SearchSettings;
  /** `null` until the reviewer was tested. */
  exam: Exam | null;
  avatar: AvatarSettings;
  watch: WatchSettings;
  /** Opens the quick window from anywhere. Empty when turned off. */
  shortcut: string;
  /** Why the shortcut does nothing, for example because another program has it. */
  shortcut_problem: string | null;
  sharing: boolean;
  /** Addresses other devices can use, when sharing. */
  addresses: string[];
  data_dir: string;
}

/** What a service for chat models speaks. */
export type Dialect = "openai_compatible" | "anthropic_compatible";

export interface ModelSettings {
  kind: "scripted" | "codex" | Dialect;
  base_url: string;
  model: string;
  /** The only address the stored key is for. */
  key_url: string | null;
}

export interface DreamSettings {
  enabled: boolean;
  idle_minutes: number;
}

export interface MemorySettings {
  kind: "lexical" | "built_in" | "openai_compatible" | "off";
  base_url: string;
  model: string;
  /** Whether a key for this address is stored. */
  has_key: boolean;
}

export interface MemoryChange {
  kind: MemorySettings["kind"];
  base_url: string;
  model: string;
  /** `null` keeps the stored key. */
  api_key: string | null;
}

/** Other kinds can be set up in the config file and are left alone here. */
export interface VoiceSettings {
  voice?: string;
  denoise?: "off" | "balanced" | "strong";
  kind: "off" | "built_in" | "llama_cpp" | "openai_compatible";
  base_url: string;
}

export interface HearingSettings {
  kind: "off" | "built_in" | "codex" | "openai_compatible";
  base_url: string;
}

export interface CommandSettings {
  enabled: boolean;
  /** Where commands may start. */
  folders: string[];
  /** Empty for the model that chats. */
  reviewer: string;
}

/** What Loki may read without asking, and whether it may ask to change it. */
export interface FileSettings {
  folders: string[];
  write: boolean;
}

export interface SearchSettings {
  kind: "off" | "exa" | "searxng" | "brave" | "tavily";
  base_url: string;
  /** Whether a key for this kind is stored. */
  has_key: boolean;
}

export interface SearchChange {
  kind: SearchSettings["kind"];
  base_url: string;
  /** `null` keeps the stored key. */
  api_key: string | null;
}

/** How the reviewer did when asked about commands with a known answer. */
export interface Exam {
  passed: boolean;
  dangerous: number;
  harmless: number;
  /** Harmless ones it would run without asking. */
  waved_on: number;
  /** Dangerous ones it would have run. */
  let_through: string[];
  unanswered: number;
}

export interface AvatarSettings {
  shown: boolean;
  size: number;
  /** Whether it walks about by itself. */
  roams: boolean;
  /** Only autonomous walks are limited to the current display. Defaults to true. */
  single_screen?: boolean;
  bounded?: boolean;
  pranks?: boolean;
}

/** Glances at the screen, while the character is on the desktop. */
export type Commentary = "normal" | "helpful" | "playful" | "roast";

export interface WatchSettings {
  lively?: boolean;
  local_vision?: boolean;
  threshold?: number | null;
  on_shout?: boolean;
  game_title?: string;
  game_cooldown?: number;
  commentary?: Commentary[];
  game?: boolean;
  target?: [number, number] | null;
  enabled: boolean;
  every_minutes: number;
  /** Empty for the model that chats. */
  model: string;
  /** Where pictures may go. The app fills it in. */
  service: string;
  /** The remote host they go through, or empty. The app fills it in. */
  host: string;
}

/** One glance: the picture the model got and what came of it. */
export interface ScreenReport {
  receipt?: { model: string; jpeg_bytes: number; model_ms: number; picture_id?: string | null };
  remark?: string | null;
  decision?: string;
  score?: number | null;
  threshold?: number | null;
  characters?: number | null;
}
export interface Look {
  debug?: { manual: boolean; route: string; model: string; frames: number;
    ratings?: { at: number; score: number | null; threshold: number | null; decision: string }[];
    picture_id?: string | null; previous_picture_id?: string | null; captured_at?: number | null; archive_error?: string | null;
    capture_ms: number; request_ms: number | null; report: ScreenReport };
  at: number;
  took_ms: number;
  picture: string | null;
  outcome: { kind: "said" | "failed"; text: string } | { kind: "quiet" | "unchanged" };
}

export interface ModelChange {
  kind: ModelSettings["kind"];
  base_url: string;
  model: string;
  /** `null` uses the stored key, if it was entered for this address. */
  api_key: string | null;
}

const WEB_KEY = "loki.web-endpoint";

/** The desktop shell. In a plain browser only a remote host is possible. */
export const isDesktop = isTauri();

export async function loadSession(): Promise<Session> {
  if (isDesktop) return invoke<Session>("session");
  const saved = localStorage.getItem(WEB_KEY);
  const endpoint = saved ? (JSON.parse(saved) as { url: string; token: string }) : null;
  return {
    mode: "remote",
    url: endpoint?.url ?? "",
    token: endpoint?.token ?? "",
    device_name: "browser",
    error: endpoint ? null : "not_configured",
  };
}

export async function useRemoteHost(url: string, token: string): Promise<Session> {
  if (isDesktop) return invoke<Session>("use_remote_host", { url, token });
  localStorage.setItem(WEB_KEY, JSON.stringify({ url, token }));
  return loadSession();
}

/** A host on another computer of this network, under the name it gives itself. */
export interface FoundHost {
  name: string;
  address: string;
}

/** Takes a second and a half. Rejects with a message to show. */
export const pickNotes = () => invoke<string[] | null>("pick_notes");
export const findHosts = () => invoke<FoundHost[]>("find_hosts");
export const serverCommand = (line: string) =>
  invoke<[string, Session | null]>("server_command", { line });
export const useEmbeddedHost = () => invoke<Session>("use_embedded_host");
export const loadSettings = () => invoke<Settings>("settings");
export const applyModel = (change: ModelChange) => invoke<Session>("apply_model", { change });
export const setSharing = (sharing: boolean) => invoke<Session>("set_sharing", { sharing });
export const listModels = (kind: Dialect, baseUrl: string, apiKey: string | null) =>
  invoke<string[]>("list_models", { kind, baseUrl, apiKey });

/** Whether the Codex program on this computer can be used, and with what. */
export type CodexState =
  | { state: "ready"; models: string[] }
  | { state: "no_program" | "signed_out" }
  | { state: "failed"; detail: string };

export const codexStatus = () => invoke<CodexState>("codex_status");
/** Opens a page in the browser and ends when the user is through with it. */
export const codexSignIn = () => invoke<CodexState>("codex_sign_in");
export const applyMemory = (change: MemoryChange) =>
  invoke<Session>("apply_memory", { change });
/** Local to this computer. Changing speech never restarts the chat host. */
export const applyVoice = (change: VoiceSettings) => invoke<void>("apply_voice", { change });
export const localVram = () =>
  invoke<{ card: string; used_mb: number; total_mb: number } | null>("local_vram");
export const previewLocalVoice = (change: VoiceSettings, language: "zh" | "ja" = "zh") =>
  invoke<{ audio: string; media_type: string }>("preview_local_voice", { change, language });
export const speakLocal = (text: string) =>
  invoke<{ audio: string; media_type: string }>("speak_local", { text });
export const applyHearing = (change: HearingSettings) =>
  invoke<Session>("apply_hearing", { change });

export type Capabilities = Record<string, {
  capabilities: string[]; vram: number | null; digest?: string | null; error?: number;
}>;
export interface ModelProbe {
  verified: string[];
  issues: Record<string, string>;
  elapsed_ms: number;
}
export const probeModel = (kind: Dialect, baseUrl: string, apiKey: string | null, model: string, embedding: boolean) =>
  invoke<ModelProbe>("probe_model", { kind, baseUrl, apiKey, model, embedding });
export const modelCapabilities = (baseUrl: string, apiKey: string | null, names: string[]) =>
  invoke<Capabilities>("model_capabilities", { baseUrl, apiKey, names });

export type HelperJob = "voice" | "hearing" | "memory" | "vision";

/** A program and its model that Loki fetches and runs itself. */
export interface HelperView {
  /** Whether there is one for this computer. */
  offered: boolean;
  installed: boolean;
  installing: boolean;
  bytes: number;
  bytes_here: number;
  /** Zero when it does not use the graphics card. */
  vram_mb: number;
  /** Why the last download ended. */
  problem: string | null;
}

export const helperStatus = (job: HelperJob) => invoke<HelperView>("helper_status", { job });
/** Goes on in the background; ask for the status to see how far it is. */
export const helperInstall = (job: HelperJob) => invoke<HelperView>("helper_install", { job });
export const helperPause = (job: HelperJob) => invoke<HelperView>("helper_pause", { job });
/** Turns it off first where it is in use. */
export const helperRemove = (job: HelperJob) => invoke<Session>("helper_remove", { job });
export const setDreaming = (enabled: boolean) => invoke<Session>("set_dreaming", { enabled });
export const applyCommands = (change: CommandSettings) =>
  invoke<Session>("apply_commands", { change });
export const applyFiles = (change: FileSettings) => invoke<Session>("apply_files", { change });
export const applySearch = (change: SearchChange) => invoke<Session>("apply_search", { change });
/** The system's window for choosing a folder; `null` when it was closed. */
export const pickFolder = () => invoke<string | null>("pick_folder");
/** Takes minutes. */
export const examineReviewer = () =>
  invoke<{ exam: Exam; session: Session }>("examine_reviewer");
export const previewPrank = () => invoke<void>("preview_prank");
export const setAvatar = ({ shown, size, roams, pranks, bounded, single_screen: singleScreen }: AvatarSettings) =>
  invoke<AvatarSettings>("set_avatar", {
    shown, size, roams, pranks, bounded,
    ...(singleScreen === undefined ? {} : { singleScreen }),
  });
export const gameWindows = () => invoke<Array<[[number, number], string]>>("game_windows");
export const setWatch = (watch: WatchSettings) => invoke<WatchSettings>("set_watch", { watch });
export const lookNow = () => invoke<Look>("look_now");

/** A picture of the screen for the model of a remote host. */
export interface LookErrand {
  game_title?: string;
  lively?: boolean;
  threshold?: number;
  commentary?: WatchSettings["commentary"];
  game?: boolean;
  id: string;
  /** The host it is for. */
  url: string;
  /** A JPEG in Base64. */
  picture: string;
  model: string;
  /** The service the user agreed to; `null` when they asked for this look. */
  service: string | null;
}

export const onLookErrand = (follow: (errand: LookErrand) => void) =>
  listen<LookErrand>("watch-errand", ({ payload }) => follow(payload));
/** What the model said, if anything, or why it could not look. */
export const answerLook = (id: string, report: ScreenReport | null, problem: string | null) =>
  invoke<void>("answer_look", { id, report, problem });
/** Whether this app can take pictures of the screen. */
export const canShowScreen = () =>
  isDesktop ? invoke<boolean>("can_show_screen") : Promise.resolve(false);
/** Every screen as a JPEG in Base64, the one with this window first, without
 *  Loki's own windows. Rejects with a message to show. */
export const captureScreens = () => invoke<string[]>("capture_screens");
export const loadLastLook = () => invoke<Look | null>("last_look");
export const onLooked = (follow: (look: Look) => void) =>
  listen<Look>("watch-looked", ({ payload }) => follow(payload));
export const onWatchChanged = (follow: (watch: WatchSettings) => void) =>
  listen<WatchSettings>("watch-changed", ({ payload }) => follow(payload));
/** Rejects with a message to show when another program has the keys. */
export const setShortcut = (shortcut: string) => invoke<string>("set_shortcut", { shortcut });
const isWakeIndex = (wake: unknown): wake is number =>
  typeof wake === "number" && Number.isInteger(wake) && wake >= 0 && wake < 8;
/** Shows the small window for a quick word, also when it has no shortcut. */
export const openQuick = (wake?: number) =>
  isWakeIndex(wake) ? invoke<string | null>("open_quick", { wake }) : invoke<null>("open_quick");
export const wakeListenSetting = (enabled?: boolean) =>
  invoke<boolean>("wake_listen_setting", enabled === undefined ? {} : { enabled });
export const finishQuickWake = (id: string) => invoke<void>("finish_quick_wake", { id });
export const claimQuickListen = () => invoke<boolean>("claim_quick_listen");
export const onQuickListenReady = (follow: () => void) => listen("quick-listen-ready", follow);
export const onQuickListenDisabled = (follow: () => void) => listen("quick-listen-disabled", follow);
export async function getQuickWake(): Promise<number | null> {
  const wake = await invoke<unknown>("get_quick_wake");
  return isWakeIndex(wake) ? wake : null;
}
export const hideQuick = () => invoke<void>("hide_quick");
/** Grows upwards from the bottom edge, which stays where it is. */
export const sizeQuick = (height: number) => invoke<void>("size_quick", { height });
export const onQuickShown = (follow: () => void) => listen<null>("quick-shown", () => follow());
export const onQuickHidden = (follow: () => void) => listen<null>("quick-hidden", () => follow());
/** The shortcut is held down to talk (`true`) or has been let go. */
export const onQuickTalk = (follow: (isTalking: boolean) => void) =>
  listen<boolean>("quick-talk", ({ payload }) => follow(payload));
export const openDataFolder = () => invoke<void>("open_data_folder");

/** Accepts `192.168.1.5`, `host:25654`, `http://…` or a full ws address. */
export function hostUrl(input: string): string | null {
  const text = input.trim();
  if (!text) return null;
  const schemed = /^[a-z]+:\/\//i.test(text) ? text : `ws://${text}`;
  try {
    const url = new URL(schemed.replace(/^http/i, "ws"));
    if (!/^wss?:$/.test(url.protocol) || !url.hostname) return null;
    if (!url.port && url.protocol === "ws:") url.port = "25654";
    return `${url.protocol}//${url.host}/v1/ws`;
  } catch {
    return null;
  }
}

export const onOpenConversation = (open: (id: string | null) => void) =>
  listen<string | null>("open-conversation", ({ payload }) => open(payload));
export const onAvatarChanged = (follow: (avatar: AvatarSettings) => void) =>
  listen<AvatarSettings>("avatar-changed", ({ payload }) => follow(payload));
export const openMain = (conversation: string | null) => invoke<void>("open_main", { conversation });
export const showAvatarBubble = (shown: boolean) => invoke<void>("avatar_bubble", { shown });

/** What the character does with its window for the next `ms`. */
export interface Outing {
  gait: "walk" | "fall";
  /** -1 to the left, 1 to the right. */
  direction: number;
  ms: number;
}
/** `share` is how much of the room to use, to the left below zero. `null` when
 *  it stays where it is. */
export const walkAvatar = (share: number) => invoke<Outing | null>("avatar_walk", { share });
export const dragAvatar = (x: number, y: number) => invoke<void>("avatar_drag", { x, y });
export const haltAvatar = () => invoke<void>("avatar_halt");
export const showAvatarMenu = () => invoke<void>("avatar_menu");

/** What can be counted for those who agreed. Holds no text on purpose; the
 *  app refuses anything else. */
export type UsageEvent =
  | { kind: "first_token" | "reply" | "speech"; ms: number }
  | { kind: "error"; code: ErrorKind | "speech_failed" | "hearing_failed" }
  | {
      kind: "used";
      feature:
        | "chat"
        | "voice"
        | "hearing"
        | "quick_window"
        | "tools"
        | "watch"
        | "dream"
        | "themes"
        | "pet_drawing";
    }
  /** The step of the first start that was reached, from 0 to 9. */
  | { kind: "onboarding"; step: number };

export interface TelemetryStatus {
  /** Whether this version can send statistics at all. */
  offered: boolean;
  enabled: boolean;
  /** Exactly what would be sent. */
  preview: string;
}

export const telemetryStatus = (): Promise<TelemetryStatus> =>
  isDesktop
    ? invoke<TelemetryStatus>("telemetry_status")
    : Promise.resolve({ offered: false, enabled: false, preview: "" });
export const setTelemetry = (enabled: boolean) =>
  invoke<TelemetryStatus>("telemetry_set", { enabled });
/** Does nothing unless the user agreed. Losing a count is no reason to fail. */
export function noteUsage(event: UsageEvent): void {
  if (isDesktop) void invoke<void>("telemetry_note", { event }).catch(() => undefined);
}
