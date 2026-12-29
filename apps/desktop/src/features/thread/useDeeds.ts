import { useEffect, useMemo } from "react";
import { builtinToolLabel } from "../../lib/builtinTools";
import { type Deed, deedsOf } from "../../lib/deeds";
import type { TraceStep } from "../../protocol/TraceStep";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished } from "../../state/reduce";
import { recallSteps, useLoki } from "../../state/store";
import { hasLiveActivity, toolActivity, toolLabel } from "./useTurnActivity";

const NO_STEPS: readonly TraceStep[] = [];
const FILES = new Set(["read_file", "write_file", "edit_file", "list_folder", "look_at_picture"]);

/** The open list can show a file's short name and a site's host. Commands,
 *  searches and extension payloads belong in the approval card or trace. */
function summaries(steps: readonly TraceStep[], askingId: string | undefined, isOver: boolean) {
  const labels = new Map<string, string>();
  const safe = steps.map((step): TraceStep => {
    const { detail } = step;
    if (detail.kind !== "tool_requested") return step;
    const { name, call_id, arguments: args } = detail.call;
    if (args && typeof args === "object" && !Array.isArray(args)) {
      if (FILES.has(name) && typeof args.path === "string" && args.path.trim()) return step;
      if (name === "read_web_page" && typeof args.url === "string" && URL.canParse(args.url)) return step;
    }
    const known = builtinToolLabel(name);
    labels.set(call_id, known ?? toolLabel(name));
    // Keep the built-in icon and grouping rules. Never pass an arbitrary name
    // to the argument formatters or have them serialize an extension payload.
    const call = { call_id, name: known ? name : "", arguments: null };
    return { ...step, detail: { ...detail, call } };
  });
  return deedsOf(safe, { askingId, isOver }).map((deed) => {
    const label = labels.get(deed.id);
    return label ? { ...deed, verb: label, object: "", whole: "" } : { ...deed, whole: "" };
  });
}

/** What Loki did for a turn, as far as this window knows. */
export function useDeeds(turn: TurnView): Deed[] {
  const { id, status, pending } = turn;
  const steps = useLoki((state) => state.traces[id] ?? NO_STEPS);
  const live = useLoki((state) => status === "running_tool" && hasLiveActivity(state));
  const isOver = isFinished(status);
  const askingId = pending?.call_id;
  const deeds = useMemo(() => summaries(steps, askingId, isOver), [steps, askingId, isOver]);
  // A request alone can still be awaiting permission. The card covers that case.
  const running = live && toolActivity(turn, steps)?.status === "running_tool";
  return deeds.filter(({ state }) => state !== "asking" && (state !== "running" || running));
}

/** A turn that handed its work over has nothing to show but its steps. */
export function useRecalled({ id, status, reply_text }: TurnView): void {
  const isBare = status === "completed" && !reply_text.trim();
  const isKnown = useLoki((state) => state.traces[id] !== undefined);
  useEffect(() => {
    if (isBare && !isKnown) recallSteps(id);
  }, [id, isBare, isKnown]);
}
