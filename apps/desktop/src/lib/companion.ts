/** The Edge maps a semantic event to a pose this particular character knows. */
export type Expression = "neutral" | "happy" | "amused" | "mischievous" | "annoyed" | "confused" | "worried" | "tired" | "thinking";
export type AgentState = "idle" | "listening" | "thinking" | "speaking" | "acting";
export type CompanionEvent =
  | { type: "agent.state"; state: AgentState }
  | { type: "avatar.expression"; emotion: Expression }
  | { type: "avatar.action"; action: string }
  | { type: "speech.say"; text: string; energy?: number; speed?: number; intensity?: number; emotion?: Expression };

export function expressionOf(text: string): Expression {
  if (/[?？]$/u.test(text.trim())) return "confused";
  if (/小心|注意|危險|別急/.test(text)) return "worried";
  if (/哈哈|笑死|好笑|好耶/.test(text)) return "amused";
  if (/嘿嘿|猜猜|居然/.test(text)) return "mischievous";
  if (/又來|好啦|受不了/.test(text)) return "annoyed";
  if (/睏|想睡|休息一下/.test(text)) return "tired";
  if (/[！!]|太棒|好棒|漂亮/.test(text)) return "happy";
  if (/想想|思考/.test(text)) return "thinking";
  return "neutral";
}

const fallback: Record<Expression, string> = {
  happy: "happy", amused: "happy", mischievous: "happy", worried: "sad",
  annoyed: "sad", confused: "asking", tired: "idle", thinking: "thinking", neutral: "idle",
};
export function poseFor(known: Record<string, unknown>, intent: Expression | string) {
  const choices = intent === "tool"
    ? ["tool", "working", "thinking", "idle"]
    : [intent, fallback[intent as Expression], "idle"];
  return choices.find((id) => id && Object.hasOwn(known, id) && known[id] != null) ?? "idle";
}

let speaker: BroadcastChannel | null = null;
export function announceCharacter(event: CompanionEvent) {
  if (typeof BroadcastChannel === "undefined") return;
  speaker ??= new BroadcastChannel("loki-character-events");
  speaker.postMessage(event);
}
