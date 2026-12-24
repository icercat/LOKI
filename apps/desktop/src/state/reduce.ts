import type { Conversation } from "../protocol/Conversation";
import type { DreamReport } from "../protocol/DreamReport";
import type { HostStatus } from "../protocol/HostStatus";
import type { ServerMessage } from "../protocol/ServerMessage";
import type { TraceStep } from "../protocol/TraceStep";
import type { TurnStatus } from "../protocol/TurnStatus";
import type { TurnView } from "../protocol/TurnView";

export interface Timeline {
  conversations: readonly Conversation[];
  openId: string | null;
  /** Turns of the open conversation, by position, then attempt. */
  turns: readonly TurnView[];
  loaded: boolean;
  traces: Readonly<Record<string, readonly TraceStep[]>>;
  status: HostStatus | null;
  /** Until when commands run in the open conversation without asking. */
  trustedUntil: number | null;
  /** The same for changes to files. */
  filesTrustedUntil: number | null;
  /** Counts up, with what came of the last one. */
  dreams: { count: number; report: DreamReport | null };
  /** Set when updates were missed and the conversation must be opened again. */
  stale: boolean;
}

export const EMPTY: Timeline = {
  conversations: [],
  openId: null,
  turns: [],
  loaded: false,
  traces: {},
  status: null,
  trustedUntil: null,
  filesTrustedUntil: null,
  dreams: { count: 0, report: null },
  stale: false,
};

/** A turn that uses tools goes back and forth between the stages in the middle. */
const RANK: Record<TurnStatus, number> = {
  queued: 0,
  building_context: 1,
  calling_model: 1,
  streaming: 1,
  awaiting_approval: 1,
  reviewing: 1,
  running_tool: 1,
  completed: 2,
  failed: 2,
  cancelled: 2,
};

export const isFinished = (status: TurnStatus) => RANK[status] === 2;

const byPlace = (a: TurnView, b: TurnView) => a.position - b.position || a.attempt - b.attempt;

function mergeTurn(turns: readonly TurnView[], next: TurnView): readonly TurnView[] {
  const known = turns.find((turn) => turn.id === next.id);
  if (!known) return [...turns, next].sort(byPlace);
  // Late news about an earlier stage never undoes a later one.
  if (RANK[next.status] < RANK[known.status]) return turns;
  const text = isFinished(next.status) ? next.reply_text : known.reply_text;
  const merged = { ...next, reply_text: text };
  return turns.map((turn) => (turn.id === next.id ? merged : turn)).sort(byPlace);
}

function upsertConversation(
  list: readonly Conversation[],
  next: Conversation,
): readonly Conversation[] {
  return [next, ...list.filter((item) => item.id !== next.id)].sort(
    (a, b) => b.updated_at - a.updated_at || (a.id < b.id ? 1 : -1),
  );
}

function addStep(state: Timeline, step: TraceStep): Timeline {
  const steps = state.traces[step.turn_id] ?? [];
  if (steps.some((known) => known.seq === step.seq)) return state;
  const next = [...steps, step].sort((a, b) => a.seq - b.seq);
  return { ...state, traces: { ...state.traces, [step.turn_id]: next } };
}

function addDelta(
  state: Timeline,
  delta: Extract<ServerMessage, { type: "turn.delta" }>["data"],
): Timeline {
  const turn = state.turns.find((item) => item.id === delta.turn_id);
  if (!turn || isFinished(turn.status)) return state;
  const length = turn.reply_text.length;
  if (delta.offset > length) return { ...state, stale: true };
  if (delta.offset < length) return state;
  const grown = { ...turn, reply_text: turn.reply_text + delta.text };
  return { ...state, turns: state.turns.map((item) => (item === turn ? grown : item)) };
}

/** A live step can overtake the stored copy that was asked for before it. */
function mergeSteps(
  state: Timeline,
  { turn_id, steps }: { turn_id: string; steps: TraceStep[] },
): TraceStep[] {
  const newer = (state.traces[turn_id] ?? []).filter(({ seq }) => seq >= steps.length);
  return [...steps, ...newer];
}

/** An older host says nothing about files. */
const endsAt = (left: number | null | undefined, now: number) => (left == null ? null : now + left);

/** What may go on without asking. The host sends both, whichever changed. */
const trustOf = (left: { trusted_ms: number | null; files_ms: number | null }, now: number) => ({
  trustedUntil: endsAt(left.trusted_ms, now),
  filesTrustedUntil: endsAt(left.files_ms, now),
});
export const NO_TRUST = { trustedUntil: null, filesTrustedUntil: null };

/** Applies one message from the host. Pure, so it is easy to test. */
export function reduce(state: Timeline, message: ServerMessage, now = Date.now()): Timeline {
  switch (message.type) {
    case "conversation.list":
      return { ...state, conversations: message.data.items };
    case "conversation.changed":
      return {
        ...state,
        conversations: upsertConversation(state.conversations, message.data.conversation),
      };
    case "conversation.removed": {
      const conversations = state.conversations.filter((item) => item.id !== message.data.id);
      if (state.openId !== message.data.id) return { ...state, conversations };
      return { ...state, conversations, openId: null, turns: [], loaded: false, ...NO_TRUST };
    }
    case "conversation.snapshot":
      // The answer to a conversation the user has already left.
      if (message.data.conversation.id !== state.openId) return state;
      return {
        ...state,
        turns: message.data.turns,
        ...trustOf(message.data, now),
        loaded: true,
        stale: false,
      };
    case "trust.changed":
      if (message.data.conversation_id !== state.openId) return state;
      return { ...state, ...trustOf(message.data, now) };
    case "turn.status":
      if (message.data.turn.conversation_id !== state.openId) return state;
      return { ...state, turns: mergeTurn(state.turns, message.data.turn) };
    case "turn.delta":
      return message.data.conversation_id === state.openId
        ? addDelta(state, message.data)
        : state;
    case "turn.step":
      return addStep(state, message.data.step);
    case "turn.trace":
      return {
        ...state,
        traces: { ...state.traces, [message.data.turn_id]: mergeSteps(state, message.data) },
      };
    case "status":
      return { ...state, status: message.data.status };
    case "dreamt":
      return { ...state, dreams: { count: state.dreams.count + 1, report: message.data.report } };
    case "resync":
      return { ...state, stale: true };
    default:
      return state;
  }
}

const ENDS = new Set(["completed", "failed", "cancelled"]);

/** Turns whose steps were missed in part. Those of an old conversation are not
 *  known at all, and stay with the host until somebody opens its trace. */
export function patchyTurns({ turns, traces }: Pick<Timeline, "turns" | "traces">): string[] {
  const isPatchy = ({ id, status }: TurnView) =>
    !isFinished(status) || (traces[id] && !traces[id].some(({ detail }) => ENDS.has(detail.kind)));
  return turns.filter(isPatchy).map(({ id }) => id);
}

export interface Moment {
  position: number;
  /** The attempt whose answer is shown. */
  current: TurnView;
  /** Every attempt that ended without an answer, the current one included. */
  branches: readonly TurnView[];
}

/** Groups attempts that answer the same message. */
export function momentsOf(turns: readonly TurnView[]): Moment[] {
  const groups = new Map<number, TurnView[]>();
  for (const turn of turns) {
    groups.set(turn.position, [...(groups.get(turn.position) ?? []), turn]);
  }
  return [...groups].map(([position, attempts]) => ({
    position,
    current: attempts.at(-1) as TurnView,
    branches: attempts.filter(({ status }) => status === "failed" || status === "cancelled"),
  }));
}
