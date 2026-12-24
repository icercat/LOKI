import type { StepDetail } from "../protocol/StepDetail";
import type { TraceStep } from "../protocol/TraceStep";

/** `choose` is a reply that turned out to ask for a tool. */
export type PhaseKind = "prepare" | "wait" | "reply" | "choose" | "tool";
export type PhaseEnd = "done" | "running" | "failed" | "cancelled";

export interface Phase {
  kind: PhaseKind;
  from: number;
  /** `null` while it is still running. */
  to: number | null;
  end: PhaseEnd;
  /** The step that began it, when there is more to tell. */
  begun?: StepDetail;
  finished?: StepDetail;
  /** What was decided about a tool before it ran. */
  decided?: readonly StepDetail[];
}

type Kind = StepDetail["kind"];
type StepOf<K extends Kind> = Omit<TraceStep, "detail"> & {
  detail: Extract<StepDetail, { kind: K }>;
};

export function findStep<K extends Kind>(
  steps: readonly TraceStep[],
  kind: K,
): StepOf<K> | undefined {
  return steps.find((step) => step.detail.kind === kind) as never;
}

export function findLastStep<K extends Kind>(
  steps: readonly TraceStep[],
  kind: K,
): StepOf<K> | undefined {
  return steps.findLast((step) => step.detail.kind === kind) as never;
}

const ENDINGS: Partial<Record<Kind, PhaseEnd>> = {
  completed: "done",
  failed: "failed",
  cancelled: "cancelled",
};

/** Turns the recorded steps into the stretches of time drawn in the trace. */
export function phasesOf(steps: readonly TraceStep[]): Phase[] {
  if (steps.length === 0) return [];
  const done: Phase[] = [];
  let current: Phase | null = { kind: "prepare", from: 0, to: null, end: "running" };
  let last = 0;

  const close = (at: number, change: Partial<Phase> = {}) => {
    if (current) done.push({ ...current, to: at, end: "done", ...change });
    current = null;
    last = at;
  };
  const open = (kind: PhaseKind, begun?: StepDetail) => {
    current = { kind, from: last, to: null, end: "running", begun };
  };

  for (const { detail, elapsed_ms: at } of steps) {
    const ending = ENDINGS[detail.kind];
    if (ending) {
      close(at, { end: ending });
    } else if (detail.kind === "model_called") {
      close(at);
      open("wait", detail);
    } else if (detail.kind === "first_token") {
      close(at);
      open("reply");
    } else if (detail.kind === "tool_requested") {
      close(at, { kind: "choose" });
      open("tool", detail);
    } else if (current && (detail.kind === "tool_reviewed" || detail.kind === "tool_answered")) {
      const { decided = [] }: Phase = current;
      current = { ...(current as Phase), decided: [...decided, detail] };
    } else if (detail.kind === "tool_finished") {
      close(at, { finished: detail, end: detail.outcome === "failed" ? "failed" : "done" });
    }
  }
  return current ? [...done, current] : done;
}
