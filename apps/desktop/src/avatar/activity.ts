import { plainText } from "../genui/parse";
import { type Mood, moodOf } from "../lib/mood";
import type { DreamReport } from "../protocol/DreamReport";
import type { ServerMessage } from "../protocol/ServerMessage";
import type { TurnView } from "../protocol/TurnView";
import { isFinished } from "../state/reduce";

/** What the character knows: the newest turn anywhere, and a gesture to make. */
export interface Activity {
  turn: TurnView | null;
  /** A tool can finish before the model announces its next phase. */
  toolFinished?: boolean;
  /** Counts up, so the same gesture twice in a row plays twice. */
  gesture: { action: string; count: number } | null;
  /** What it did while nobody talked, until somebody does or has read it. */
  dream: DreamReport | null;
}

export const QUIET: Activity = { turn: null, gesture: null, dream: null };

const hasChanged = (report: DreamReport | null) =>
  report !== null && report.added + report.merged + report.conflicts > 0;

export function follow(state: Activity, message: ServerMessage): Activity {
  switch (message.type) {
    case "turn.status": {
      const { turn } = message.data;
      // The local watch event already raised this bubble.
      if (turn.user_text === "" && turn.conversation_id.startsWith("remarks-")) return state;
      const { turn: known } = state;
      // A turn that waits behind the current one does not take over.
      const isOther = known !== null && known.id !== turn.id;
      if (isOther && !isFinished(known.status) && turn.status === "queued") return state;
      if (isOther && isFinished(turn.status)) return state;
      // A late queue update or a replay must not restart a finished tool.
      if (known && !isOther && (isFinished(known.status) || turn.status === "queued")) return state;
      const text = isFinished(turn.status) || isOther ? turn.reply_text : known?.reply_text;
      return { ...state, dream: null, toolFinished: false, turn: { ...turn, reply_text: text ?? turn.reply_text } };
    }
    case "turn.delta": {
      const { turn } = state;
      const { turn_id, offset, text } = message.data;
      if (turn?.id !== turn_id || isFinished(turn.status)) return state;
      if (offset !== turn.reply_text.length) return state;
      return { ...state, turn: { ...turn, reply_text: turn.reply_text + text } };
    }
    case "resync":
      // Activity observers don't get a snapshot to repair a missed ending.
      return state.turn && !isFinished(state.turn.status) ? { ...state, turn: null } : state;
    case "avatar.tool_finished":
      return state.turn?.id === message.data.turn_id && state.turn.status === "running_tool"
        ? { ...state, toolFinished: true } : state;
    case "avatar.play":
      if (message.data.action === "tool") return state;
      return {
        ...state,
        gesture: { action: message.data.action, count: (state.gesture?.count ?? 0) + 1 },
      };
    case "dreamt":
      return { ...state, dream: hasChanged(message.data.report) ? message.data.report : state.dream };
    case "conversation.removed":
      return state.turn?.conversation_id === message.data.id ? { ...state, turn: null } : state;
    default:
      return state;
  }
}

export const mood = ({ turn, toolFinished }: Activity): Mood => {
  if (turn?.pending && !isFinished(turn.status)) return "asking";
  if (turn?.status === "running_tool" && toolFinished) return "thinking";
  return moodOf(turn?.status);
};

const BUBBLE_CHARS = 80;

/** The end of the reply as plain words, starting at a sentence if possible. */
export function lastWords(reply: string): string {
  const plain = plainText(reply)
    .replace(/```[\s\S]*?(```|$)/g, " ")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s*(#{1,6}|[-*+>]|\d+\.)\s+/gm, "")
    .replace(/[*_`~|]/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (plain.length <= BUBBLE_CHARS) return plain;
  const tail = plain.slice(-BUBBLE_CHARS);
  const start = tail.search(/[。！？.!?]\s*\S/);
  return start >= 0 && start < BUBBLE_CHARS / 2 ? tail.slice(start + 1).trim() : `…${tail}`;
}
