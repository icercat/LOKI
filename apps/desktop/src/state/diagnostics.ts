import { create } from "zustand";
import type { Part } from "../genui/types";
import { emptyFinish, tokenFact } from "../lib/explain";
import type { LinkState } from "../lib/socket";
import type { ServerMessage } from "../protocol/ServerMessage";
import type { TurnView } from "../protocol/TurnView";

// Local to this window. Keep only fixed labels and numeric measurements.
// In particular, never buffer an envelope, exception, DOM node or session.
export const EVENT_LIMIT = 100;
type Kind = "連線" | "主機" | "接收" | "畫面" | "異常";
interface Entry { id: number; at: number; kind: Kind; summary: string }
export const useDiagnostics = create<readonly Entry[]>(() => []);
let sequence = 0;

function record(kind: Kind, summary: string) {
  const entry = { id: ++sequence, at: Date.now(), kind, summary };
  useDiagnostics.setState((old) => [entry, ...old.slice(0, EVENT_LIMIT - 1)], true);
}

export function clearDiagnostics() {
  useDiagnostics.setState([], true);
}

export const LINK_LABELS: Record<LinkState, string> = {
  connecting: "連線中", online: "已連線", offline: "連線中斷", refused: "主機拒絕連線",
};

export function recordLink(link: LinkState) {
  record(link === "offline" || link === "refused" ? "異常" : "連線", LINK_LABELS[link]);
}

export function recordAnimationStall() {
  record("異常", "逐字動畫停滯，這則回覆已切換為直接顯示");
}

// Count code points as the CLI does, without allocating an array of characters.
function size(text: string) {
  let total = 0;
  for (let i = 0; i < text.length; total++) i += text.codePointAt(i)! > 0xffff ? 2 : 1;
  return total;
}

function received(turn: TurnView, source: string) {
  const attempt = Number(turn.attempt);
  const total = size(turn.reply_text);
  switch (turn.status) {
    case "completed":
      record("接收", `${source} · 第 ${attempt} 次 · 原始回覆 ${total} 字` +
        (turn.usage ? ` · 輸出 ${Number(turn.usage.output_tokens)} tokens` : ""));
      break;
    case "failed": {
      const finish = emptyFinish(turn.error);
      const reason = turn.error?.kind === "message_too_long" ? " · 輸入過長" :
        finish ? ` · 空回覆 (finish: ${finish})` : "";
      const measured = turn.usage
        ? ` · 累計輸入 ${Number(turn.usage.prompt_tokens)} · 輸出 ${Number(turn.usage.output_tokens)} tokens` : "";
      record("異常", `第 ${attempt} 次回覆失敗 · 收到 ${total} 字${reason}${measured}`);
      break;
    }
    case "cancelled":
      record("接收", `已停止 · 收到 ${total} 字`);
      break;
  }
}

export function recordMessage(message: ServerMessage, openId: string | null, lost: boolean) {
  if (lost) record("異常", "串流缺少片段或主機要求重新同步，正在讀取對話");
  switch (message.type) {
    case "turn.status":
      if (message.data.turn.conversation_id === openId) received(message.data.turn, "即時");
      break;
    case "conversation.snapshot": {
      if (message.data.conversation.id !== openId) break;
      const last = message.data.turns.at(-1);
      if (last) received(last, "重新讀取");
      break;
    }
    case "turn.step": {
      const { step, conversation_id } = message.data;
      if (conversation_id !== openId) break;
      const { detail } = step;
      const fact = tokenFact(detail);
      if (fact) record("主機", fact);
      if (detail.kind === "context_built" && detail.compression) {
        const c = detail.compression;
        if ([c.messages, c.before_tokens, c.after_tokens].every(n => Number.isSafeInteger(n) && n >= 0)) {
          const source = c.fallback ? "原句摘錄" : "模型摘要";
          record("主機", `壓縮 ${c.messages} 則 · ${c.reused ? "沿用" : ""}${source} · ${c.before_tokens} → ${c.after_tokens} tokens`);
        }
      }
      if (detail.kind === "completed" || detail.kind === "failed") {
        const finish = detail.kind === "completed" ? detail.finish : emptyFinish(detail.error);
        if (detail.kind === "failed" && !finish) break;
        const length = detail.kind === "completed" ? size(detail.reply) : 0;
        const reason = finish === "length" || finish === "stop" ? ` · finish: ${finish}` : "";
        record(detail.kind === "failed" || finish === "length" ? "異常" : "主機",
          `模型回覆 ${length} 字 · 思考 ${size(detail.reasoning ?? "")} 字${reason} · 耗時 ${Number(step.elapsed_ms)} ms`);
      }
      break;
    }
    case "error":
      record("異常", "主機回報請求失敗");
      break;
  }
}

/** Inspect the committed reply, including actual button nodes. Markdown and
 * control markup are not visible text, so their sizes can legitimately differ. */
export function recordRender(parts: readonly Part[], root: HTMLElement | null) {
  let prose = 0;
  let options = 0;
  let invalid = false;
  for (const part of parts) {
    if (part.kind === "text") prose += size(part.text.trim());
    else {
      if (!part.components.length) invalid = true;
      for (const item of part.components) if (item.type === "choices") options += item.options.length;
    }
  }
  const visible = Array.from(root?.querySelectorAll(".prose") ?? [])
    .reduce((n, node) => n + size(node.textContent?.trim() ?? ""), 0);
  const buttons = root?.querySelectorAll(".choices button.choice").length ?? 0;
  const failed = invalid || options !== buttons || (prose > 0 && !visible);
  record(failed ? "異常" : "畫面",
    `解析正文 ${prose} 字 · 顯示 ${visible} 字 · 選項 ${buttons}/${options}` +
    (invalid ? " · 無法解析 UI 區塊" : ""));
}

export function followRuntimeErrors() {
  const error = () => record("異常", "主視窗發生未處理的程式錯誤");
  const rejected = () => record("異常", "主視窗有未處理的非同步錯誤");
  window.addEventListener("error", error);
  window.addEventListener("unhandledrejection", rejected);
  return () => {
    window.removeEventListener("error", error);
    window.removeEventListener("unhandledrejection", rejected);
  };
}
