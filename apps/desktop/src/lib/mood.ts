import type { TurnStatus } from "../protocol/TurnStatus";

export type Mood = "idle" | "thinking" | "talking" | "working" | "asking" | "sad";

/** What the character does while a turn is in this state. */
export function moodOf(status: TurnStatus | undefined): Mood {
  switch (status) {
    case "queued":
    case "building_context":
    case "calling_model":
      return "thinking";
    case "streaming":
      return "talking";
    case "running_tool":
      return "working";
    case "awaiting_approval":
      return "asking";
    case "failed":
      return "sad";
    default:
      return "idle";
  }
}
