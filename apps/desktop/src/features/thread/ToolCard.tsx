import { useState } from "react";
import { COMMAND, explainTool } from "../../lib/explain";
import type { TurnView } from "../../protocol/TurnView";
import { answerTool } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { CommandCard } from "./CommandCard";

/** A tool that wants a yes before it runs. */
export function ToolCard({ turn }: { turn: TurnView }) {
  const [isAnswered, setAnswered] = useState(false);
  const request = turn.pending;
  if (!request) return null;
  if (request.name === COMMAND) return <CommandCard turn={turn} question={request} />;
  const { icon, ask, detail } = explainTool(request);

  const answer = async (allow: boolean) => {
    setAnswered(true);
    if ((await answerTool(turn.id, request.call_id, allow)) === null) setAnswered(false);
  };

  return (
    <div className="panel ask" role="group" aria-label={ask}>
      <div className="panel-card ask-main">
        <span className="ask-mark">
          <Icon name={icon} />
        </span>
        <p className="ask-title">{ask}</p>
        {detail && <p className="ask-detail data">{detail}</p>}
      </div>
      <div className="panel-foot ask-actions">
        <button
          type="button"
          className="button"
          disabled={isAnswered}
          onClick={() => void answer(false)}
        >
          不允許
        </button>
        <button
          type="button"
          className="button button-key"
          disabled={isAnswered}
          onClick={() => void answer(true)}
        >
          允許
        </button>
      </div>
    </div>
  );
}
