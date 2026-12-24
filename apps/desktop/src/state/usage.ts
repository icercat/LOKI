// Counts what is used, for those who agreed to it. Only kinds and durations
// leave this file; the app drops them when nobody agreed.
import { noteUsage, onLooked, isDesktop } from "../lib/platform";
import type { TurnView } from "../protocol/TurnView";
import { useHearing } from "./hearing";
import { usePet } from "./pet";
import { isFinished } from "./reduce";
import { useSpeech } from "./speech";
import { type LokiState, useLoki } from "./store";
import { type Step, useWelcome } from "./welcome";

/** A reply on its way to the window that asked for it. */
interface Awaited {
  begun: number;
  hasWords: boolean;
  usedTools: boolean;
  /** It waited for the user, whose time is not the model's. */
  wasHeldUp: boolean;
}

type Window = "main" | "quick";
/** What the numbers in the statistics stand for; they must not change. */
const STEPS: Record<Step, number> = { meet: 0, brain: 1, memory: 2, voice: 3, character: 4, ready: 5 };
const awaited = new Map<string, Awaited>();
const since = ({ begun }: Awaited) => Math.round(performance.now() - begun);
const used = (feature: Extract<Parameters<typeof noteUsage>[0], { kind: "used" }>["feature"]) =>
  noteUsage({ kind: "used", feature });

/** Both windows may show the same conversation; the one in use counts it. */
function isAskedHere(turn: TurnView, state: LokiState, before: LokiState): boolean {
  return (
    before.loaded &&
    before.openId === state.openId &&
    !before.turns.some(({ id }) => id === turn.id) &&
    turn.device === state.welcome?.device_name &&
    !isFinished(turn.status) &&
    document.hasFocus()
  );
}

function finish(turn: TurnView, wait: Awaited, window: Window): void {
  awaited.delete(turn.id);
  used("chat");
  if (window === "quick") used("quick_window");
  if (turn.error) noteUsage({ kind: "error", code: turn.error.kind });
  if (turn.status === "completed" && !wait.wasHeldUp) {
    noteUsage({ kind: "reply", ms: since(wait) });
  }
}

function follow(turn: TurnView, wait: Awaited, window: Window): void {
  if (turn.status === "awaiting_approval") wait.wasHeldUp = true;
  if (turn.status === "running_tool" && !wait.usedTools) {
    wait.usedTools = true;
    used("tools");
  }
  if (turn.reply_text && !wait.hasWords) {
    wait.hasWords = true;
    if (!wait.wasHeldUp) noteUsage({ kind: "first_token", ms: since(wait) });
  }
  if (isFinished(turn.status)) finish(turn, wait, window);
}

function followTurns(window: Window): void {
  useLoki.subscribe((state, before) => {
    if (state.turns === before.turns) return;
    for (const turn of state.turns) {
      if (!isAskedHere(turn, state, before)) continue;
      awaited.set(turn.id, {
        begun: performance.now(),
        hasWords: false,
        usedTools: false,
        wasHeldUp: false,
      });
    }
    for (const [id, wait] of awaited) {
      const turn = state.turns.find((known) => known.id === id);
      if (turn) follow(turn, wait, window);
      else awaited.delete(id);
    }
  });
}

export async function followUsage(window: Window): Promise<void> {
  if (!isDesktop) return;
  followTurns(window);
  useSpeech.subscribe(({ turnId }, before) => {
    if (turnId && turnId !== before.turnId) used("voice");
  });
  useHearing.subscribe(({ phase }, before) => {
    if (phase === "writing" && before.phase !== "writing") used("hearing");
  });
  // Every window learns of these; one of them is enough to count them.
  if (window !== "main") return;
  useLoki.subscribe(({ dreams }, before) => {
    if (dreams.count > before.dreams.count) used("dream");
  });
  usePet.subscribe(({ view }, before) => {
    if (view?.state === "drawing" && before.view?.state !== "drawing") used("pet_drawing");
  });
  // Also when it closes: the question is on the last step, so whoever agrees
  // there has not been counted yet.
  useWelcome.subscribe(({ isOpen, step }, before) => {
    if (isOpen !== before.isOpen || (isOpen && step !== before.step)) {
      noteUsage({ kind: "onboarding", step: STEPS[step] });
    }
  });
  await onLooked(() => used("watch"));
}
