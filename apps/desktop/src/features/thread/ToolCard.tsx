import { useState } from "react";
import { explainTool } from "../../lib/explain";
import type { TurnView } from "../../protocol/TurnView";
import { answerTool } from "../../state/store";
import { Icon } from "../../ui/Icon";

/** A tool that wants a yes before it runs. */
export function ToolCard({ turn }: { turn: TurnView }) {
  const [isAnswered, setAnswered] = useState(false);
  const request = turn.pending;
  if (!request) return null;
  const { icon, ask, detail } = explainTool(request);

  const answer = async (allow: boolean) => {
    setAnswered(true);
    if ((await answerTool(turn.id, request.call_id, allow)) === null) setAnswered(false);
  };

  return (
    <div className="ask" role="group" aria-label={ask}>
      <span className="ask-stub">
        <Icon name={icon} size={24} />
      </span>
      <div className="ask-main">
        <p className="ask-title">{ask}</p>
        {detail && <p className="ask-detail data">{detail}</p>}
        <div className="ask-actions">
          <button
            type="button"
            className="button button-key"
            disabled={isAnswered}
            onClick={() => void answer(true)}
          >
            允許
          </button>
          <button
            type="button"
            className="button"
            disabled={isAnswered}
            onClick={() => void answer(false)}
          >
            不允許
          </button>
        </div>
      </div>
    </div>
  );
}
