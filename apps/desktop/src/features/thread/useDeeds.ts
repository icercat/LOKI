import { useEffect, useMemo } from "react";
import { type Deed, deedsOf } from "../../lib/deeds";
import type { TraceStep } from "../../protocol/TraceStep";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished } from "../../state/reduce";
import { recallSteps, useLoki } from "../../state/store";

const NO_STEPS: readonly TraceStep[] = [];

/** What Loki did for a turn, as far as this window knows. */
export function useDeeds({ id, status, pending }: TurnView): Deed[] {
  const steps = useLoki((state) => state.traces[id] ?? NO_STEPS);
  const isOver = isFinished(status);
  const askingId = pending?.call_id;
  return useMemo(() => deedsOf(steps, { askingId, isOver }), [steps, askingId, isOver]);
}

/** A turn that handed its work over has nothing to show but its steps. */
export function useRecalled({ id, status, reply_text }: TurnView): void {
  const isBare = status === "completed" && !reply_text.trim();
  const isKnown = useLoki((state) => state.traces[id] !== undefined);
  useEffect(() => {
    if (isBare && !isKnown) recallSteps(id);
  }, [id, isBare, isKnown]);
}
