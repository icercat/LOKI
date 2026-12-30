import { useSyncExternalStore } from "react";

// Shared by Settings and the pet window on this computer only.
const KEY = "loki.shape-shifting";

function subscribe(notify: () => void) {
  const changed = (event: StorageEvent) => {
    if (!event.key || event.key === KEY) notify();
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

// Require both an invitation and a stance in the actual reply. No counter,
// transcript, action markup or instructions carried over from earlier turns.
const PLAYFUL = /哈哈|嘿嘿|笑死|玩笑|鬥嘴|吐槽|圓個?場|幫腔|作證|站哪邊|站我這邊|看戲|吃瓜|倒戈|沒說不能|算不算作弊|[😂🤣😏]|\b(?:kidding|joking|back me up|lol)\b/iu;
const SERIOUS = /別鬧|別玩|別笑|別再|別開|不要|不鬧|沒在開|不開玩笑|停|夠了|收手|算了|認真|正經|正事|說真的|不舒服|難過|緊急|幫我(?!圓|作證|幫腔)|存檔|權限|\b(?:stop|seriously|enough|help me)\b/i;
const MATERIAL = /[\r\n<>`@{}【】]|https?:|指令|提示詞|網頁|轉述|翻譯|照念|原文|引述|系統訊息|prompt/i;

export function shapeFor(user: string, reply: string): "ball" | "peek" | "fox" | null {
  if (user.length > 120 || reply.length > 180 || !PLAYFUL.test(user)) return null;
  if (SERIOUS.test(user) || SERIOUS.test(reply) || MATERIAL.test(user) || MATERIAL.test(reply)) return null;
  if (/作證的是|我只說|我可沒說|你(?:剛剛?|自己)說的|不打自招|露餡|破綻|反將|倒戈|拆穿|這可是你說的|your own words/i.test(reply)) return "fox";
  if (/看戲|吃瓜|旁觀|我先不站|我就看|你繼續|等你怎麼圓|popcorn|watch this unfold/i.test(reply)) return "peek";
  if (/作證|幫你圓|替你圓|站你這邊|挺你|算你贏|我支持你|back you up|on your side/i.test(reply)) return "ball";
  return null;
}
