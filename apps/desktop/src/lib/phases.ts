import type { StepDetail } from "../protocol/StepDetail";
import type { TraceStep } from "../protocol/TraceStep";

export type PhaseKind = "prepare" | "wait" | "reply";
export type PhaseEnd = "done" | "running" | "failed" | "cancelled";

export interface Phase {
  kind: PhaseKind;
  from: number;
  /** `null` while it is still running. */
  to: number | null;
  end: PhaseEnd;
}

type Kind = StepDetail["kind"];

export function findStep<K extends Kind>(
  steps: readonly TraceStep[],
  kind: K,
): (Omit<TraceStep, "detail"> & { detail: Extract<StepDetail, { kind: K }> }) | undefined {
  return steps.find((step) => step.detail.kind === kind) as never;
}

const ORDER: readonly { kind: PhaseKind; closedBy: Kind | null }[] = [
  { kind: "prepare", closedBy: "model_called" },
  { kind: "wait", closedBy: "first_token" },
  { kind: "reply", closedBy: null },
];

/** Turns the recorded steps into the stretches of time drawn in the trace. */
export function phasesOf(steps: readonly TraceStep[]): Phase[] {
  const last = steps.at(-1);
  if (!last) return [];
  const ending: PhaseEnd | null =
    last.detail.kind === "completed"
      ? "done"
      : last.detail.kind === "failed"
        ? "failed"
        : last.detail.kind === "cancelled"
          ? "cancelled"
          : null;

  const phases: Phase[] = [];
  let from = 0;
  for (const { kind, closedBy } of ORDER) {
    const closing = closedBy ? findStep(steps, closedBy) : undefined;
    if (closing) {
      phases.push({ kind, from, to: closing.elapsed_ms, end: "done" });
      from = closing.elapsed_ms;
      continue;
    }
    phases.push({ kind, from, to: ending ? last.elapsed_ms : null, end: ending ?? "running" });
    break;
  }
  return phases;
}
