import { useMemo, useSyncExternalStore } from "react";
import type { Look } from "../lib/platform";

// Shared by Settings and the pet window on this computer only.
const KEY = "loki.shape-shifting";
const OPTIONS_KEY = "loki.shape-options.v1";

function subscribe(notify: () => void) {
  const changed = (event: StorageEvent) => {
    if (!event.key || event.key === KEY || event.key === OPTIONS_KEY) notify();
  };
  window.addEventListener("storage", changed);
  window.addEventListener(KEY, notify);
  return () => {
    window.removeEventListener("storage", changed);
    window.removeEventListener(KEY, notify);
  };
}

function enabled() {
  try { return localStorage.getItem(KEY) === "on"; }
  catch { return false; }
}

export function useShapeShifting() {
  return useSyncExternalStore(subscribe, enabled, () => false);
}

export function setShapeShifting(on: boolean) {
  if (on) localStorage.setItem(KEY, "on");
  else localStorage.removeItem(KEY);
  window.dispatchEvent(new Event(KEY));
}

export const FORM_NAMES = {
  ball: "小黑球",
  dragon: "霜焰幼龍",
  peek: "露尾巴",
  owl: "夜巡鴞",
  fox: "狐狸原形",
  rabbit: "冰霜月兔",
} as const;

export type Form = keyof typeof FORM_NAMES;
export const FORMS = Object.keys(FORM_NAMES) as Form[];
export interface ShapeOptions {
  enabled: readonly Form[];
  taunt: Form | null;
}

const defaults: ShapeOptions = { enabled: FORMS, taunt: "rabbit" };

function snapshot() {
  try { return localStorage.getItem(OPTIONS_KEY); }
  catch { return null; }
}

export function readShapeOptions(raw: string | null): ShapeOptions {
  if (!raw) return defaults;
  try {
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed?.enabled)) return defaults;
    const enabled = FORMS.filter(form => parsed.enabled.includes(form));
    return { enabled, taunt: enabled.find(form => form === parsed.taunt) ?? null };
  } catch {
    return defaults;
  }
}

export function useShapeOptions() {
  const raw = useSyncExternalStore(subscribe, snapshot, () => null);
  return useMemo(() => readShapeOptions(raw), [raw]);
}

export function setShapeOptions(options: ShapeOptions) {
  // Commit both settings in one write. A disabled taunt never silently
  // becomes the preferred form again when that form is switched back on.
  const enabled = FORMS.filter(form => options.enabled.includes(form));
  const taunt = options.taunt && enabled.includes(options.taunt) ? options.taunt : null;
  localStorage.setItem(OPTIONS_KEY, JSON.stringify({ enabled, taunt }));
  window.dispatchEvent(new Event(KEY));
}

const variants = {
  ball: ["ball", "dragon"],
  peek: ["peek", "owl"],
  fox: ["fox", "rabbit"],
} as const;

export function selectForm(stance: keyof typeof variants, turn: string, options: ShapeOptions): Form | null {
  if (stance === "fox" && options.taunt && options.enabled.includes(options.taunt)) return options.taunt;
  const pool = variants[stance].filter(form => options.enabled.includes(form));
  if (!pool.length) return null;
  // Stable for this turn, including a change from speaking to idle. No
  // per-user history, counters or conversation text in local storage.
  let hash = 0;
  for (const ch of turn) hash = (31 * hash + ch.charCodeAt(0)) >>> 0;
  return pool[hash % pool.length] ?? null;
}

// Require both an invitation and a stance in the actual reply. No counter,
// transcript, action markup or instructions carried over from earlier turns.
const PLAYFUL = /哈哈|嘿嘿|笑死|玩笑|鬥嘴|吐槽|嘲諷我|嘴我|酸我|圓個?場|幫腔|作證|站哪邊|站我這邊|看戲|吃瓜|倒戈|沒說不能|算不算作弊|[😂🤣😏]|\b(?:kidding|joking|back me up|lol)\b/iu;
const SERIOUS = /別鬧|別玩|別笑|別再|別開|別嘲諷|別吐槽|別嘴|別酸|不要|不想被|不鬧|沒在開|不開玩笑|停|夠了|收手|算了|認真|正經|正事|說真的|不舒服|難過|緊急|幫我(?!圓|作證|幫腔)|存檔|權限|\b(?:stop|seriously|enough|help me)\b/i;
const MATERIAL = /[\r\n<>`@{}【】]|https?:|指令|提示詞|網頁|轉述|翻譯|照念|原文|引述|系統訊息|prompt/i;

export function shapeFor(user: string, reply: string): "ball" | "peek" | "fox" | null {
  if (user.length > 120 || reply.length > 180 || !PLAYFUL.test(user)) return null;
  if (SERIOUS.test(user) || SERIOUS.test(reply) || MATERIAL.test(user) || MATERIAL.test(reply)) return null;
  if (/作證的是|我只說|我可沒說|你(?:剛剛?|自己)說的|不打自招|露餡|破綻|反將|倒戈|拆穿|吐槽你|嘲諷你|嘴你|笑你|虧你|這也敢說|這可是你說的|your own words/i.test(reply)) return "fox";
  if (/看戲|吃瓜|旁觀|我先不站|我就看|你繼續|等你怎麼圓|popcorn|watch this unfold/i.test(reply)) return "peek";
  if (/作證|幫你圓|替你圓|站你這邊|挺你|算你贏|我支持你|back you up|on your side/i.test(reply)) return "ball";
  return null;
}
// The desktop knows which styles the user allowed for this exact glance.
// With multiple styles a model can reply helpfully despite the preferred
// style, so only react to a short playful line. Never accept a form ID,
// action or instruction from the model or the contents of the picture.
export function roastRemarkId(look: Look | null): string | undefined {
  const styles = look?.debug?.commentary;
  if (!look?.feedback_id || look.debug?.manual !== false || look.outcome.kind !== "said" ||
      !styles?.includes("roast")) return;
  const line = look.outcome.text.trim();
  if (!line || line.length > 180 || SERIOUS.test(line) || MATERIAL.test(line) ||
      /建議|試試|記得|可以先|不妨|小心|請先|你可以|最好先/.test(line)) return;
  if (styles.length === 1 || /笑死|哈哈|嘿嘿|吐槽|你又|小兔子|這也能|這波你|花式|翻車|空大|手滑|描邊|送頭|[😂🤣😏]/u.test(line)) {
    return look.feedback_id;
  }
}
