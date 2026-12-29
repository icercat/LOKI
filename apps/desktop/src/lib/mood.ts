import type { TurnStatus } from "../protocol/TurnStatus";

export type Mood = "idle" | "thinking" | "talking" | "tool" | "asking" | "sad";

/** What the character does while a turn is in this state. */
export function moodOf(status: TurnStatus | undefined): Mood {
  switch (status) {
    case "queued":
    case "building_context":
    case "calling_model":
    case "reviewing":
      return "thinking";
    case "streaming":
      return "talking";
    case "running_tool":
      return "tool";
    case "awaiting_approval":
      return "asking";
    case "failed":
      return "sad";
    default:
      return "idle";
  }
}
