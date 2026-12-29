import { builtinToolLabel } from "../../lib/builtinTools";
import { type Mood, moodOf } from "../../lib/mood";
import type { TraceStep } from "../../protocol/TraceStep";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished } from "../../state/reduce";
import { type LokiState, useLoki } from "../../state/store";

export interface ToolActivity {
  status: "running_tool" | "reviewing" | "awaiting_approval";
  labels: string[];
}

export const hasLiveActivity = (state: LokiState) => state.link === "online" && !state.stale;

/** Follow the work in progress even when a follow-up has already been sent. */
export function activeTurn(turns: readonly TurnView[]) {
  return turns.find(({ status }) => status !== "queued" && !isFinished(status))
    ?? turns.find(({ status }) => status === "queued");
}

/** Tool names can also be supplied by the model or an extension. */
export function toolLabel(name: string): string {
  if (name.startsWith("mcp_")) return "MCP 工具";
  if (name.startsWith("skill_")) return "讀取技能";
  return builtinToolLabel(name) ?? "其他工具";
}

/** A request precedes permission and execution. Only turn.status can start
 *  the indicator, but the last finish step can end it before the next status. */
export function toolActivity(turn: TurnView, steps: readonly TraceStep[] = []): ToolActivity | null {
  const { status, pending } = turn;
  if (status !== "running_tool" && status !== "reviewing" && status !== "awaiting_approval") return null;

  const open = new Map<string, { name: string; needsApproval: boolean }>();
  let sawCall = false;
  for (const { turn_id, detail } of steps) {
    if (turn_id !== turn.id) continue;
    switch (detail.kind) {
      case "completed":
      case "failed":
      case "cancelled":
        return null;
      case "model_called":
        open.clear();
        break;
      case "tool_requested":
        sawCall = true;
        open.set(detail.call.call_id, { name: detail.call.name, needsApproval: detail.needs_approval });
        break;
      case "tool_answered": {
        if (pending?.call_id === detail.call_id) return null;
        const call = open.get(detail.call_id);
        if (detail.answer === "no") {
          open.delete(detail.call_id);
          sawCall = true;
        } else if (call) call.needsApproval = false;
        break;
      }
      case "tool_reviewed":
      case "tool_finished":
        if (detail.kind === "tool_reviewed" && detail.verdict !== "deny") break;
        if (pending?.call_id === detail.call_id) return null;
        open.delete(detail.call_id);
        sawCall = true;
        break;
    }
  }
  if (pending) return { status: "awaiting_approval", labels: [toolLabel(pending.name)] };
  // The previous call's running_tool can still be current when the next
  // request arrives. A guarded call must first have an affirmative answer.
  const labels = [...open.values()]
    .filter((call) => status !== "running_tool" || !call.needsApproval)
    .map((call) => toolLabel(call.name));
  // A snapshot can arrive before its trace. Show a generic status until then.
  return sawCall && !labels.length ? null : { status, labels };
}

export function useTurnActivity(turns: readonly TurnView[]) {
  const active = activeTurn(turns);
  const turn = active ?? turns.at(-1);
  const live = useLoki(hasLiveActivity);
  const steps = useLoki((state) => active && state.traces[active.id]);
  const tool = live && active ? toolActivity(active, steps) : null;
  const status = live ? turn?.status : undefined;
  const betweenCalls = !tool && (status === "running_tool" || status === "awaiting_approval");
  const mood: Mood = betweenCalls ? "thinking" : moodOf(tool?.status ?? status);
  return { turnId: turn?.id, running: active?.id, mood, tool };
}
