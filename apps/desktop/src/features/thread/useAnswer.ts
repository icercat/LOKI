import { useState } from "react";
import type { TurnView } from "../../protocol/TurnView";
import { answerTool, type Given, useLoki } from "../../state/store";

/** Answers a tool's question once; again only if the answer got lost. */
export function useAnswer(turn: TurnView) {
  const [isAnswered, setAnswered] = useState(false);
  const isOwner = useLoki((state) => state.welcome?.owner === true);
  const { pending } = turn;
  const answer = async (allow: boolean, given: Given = {}) => {
    if (!pending) return;
    setAnswered(true);
    const sent = await answerTool(turn.id, pending.call_id, allow, given);
    if (sent === null) setAnswered(false);
  };
  // Only the host's own app may say yes for longer.
  return { answer, isAnswered, mayLast: pending?.may_last === true && isOwner };
}
