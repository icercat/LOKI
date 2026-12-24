import { COMMAND, explainTool, SCREEN } from "../../lib/explain";
import type { Question } from "../../protocol/Question";
import type { TurnView } from "../../protocol/TurnView";
import { Icon } from "../../ui/Icon";
import { AskActions } from "./AskActions";
import { ChangeCard } from "./ChangeCard";
import { CommandCard } from "./CommandCard";
import { ScreenCard } from "./ScreenCard";
import { useAnswer } from "./useAnswer";

/** A tool that wants a yes before it runs. */
export function ToolCard({ turn }: { turn: TurnView }) {
  const request = turn.pending;
  if (!request) return null;
  if (request.change) return <ChangeCard turn={turn} change={request.change} />;
  if (request.name === COMMAND) return <CommandCard turn={turn} question={request} />;
  if (request.name === SCREEN) return <ScreenCard turn={turn} question={request} />;
  return <PlainCard turn={turn} question={request} />;
}

function PlainCard({ turn, question }: { turn: TurnView; question: Question }) {
  const asked = useAnswer(turn);
  const { icon, ask, detail } = explainTool(question);
  return (
    <div className="ask" role="group" aria-label={ask}>
      <div className="ask-main">
        <span className="ask-mark">
          <Icon name={icon} />
        </span>
        <p className="ask-title">{ask}</p>
        {detail && <p className="ask-detail data">{detail}</p>}
      </div>
      <AskActions {...asked} once="允許" />
    </div>
  );
}
