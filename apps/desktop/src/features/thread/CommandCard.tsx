import { useState } from "react";
import { explainTool, RISKS } from "../../lib/explain";
import { useTheme } from "../../lib/theme";
import type { Question } from "../../protocol/Question";
import type { TraceStep } from "../../protocol/TraceStep";
import type { TurnView } from "../../protocol/TurnView";
import { answerTool, useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";

const COPIED_MS = 2_000;
const NO_STEPS: readonly TraceStep[] = [];

/** Why this one needs a closer look, if anything stands out. */
function cautionOf({ risk, doubt }: Question): string | null {
  if (risk) return RISKS[risk];
  if (doubt === "") return "審查沒有結果，請自行判斷";
  return doubt;
}

/** A command that waits for a yes: first why, then exactly what. */
export function CommandCard({ turn, question }: { turn: TurnView; question: Question }) {
  const [isAnswered, setAnswered] = useState(false);
  const name = useTheme((state) => state.theme.name);
  const isOwner = useLoki((state) => state.welcome?.owner === true);
  const { reason, folder, detail } = explainTool(question);
  const caution = cautionOf(question);

  const answer = async (allow: boolean, isLasting = false) => {
    setAnswered(true);
    const sent = await answerTool(turn.id, question.call_id, allow, isLasting);
    if (sent === null) setAnswered(false);
  };

  return (
    <div className="panel ask" role="group" aria-label={`執行指令：${reason}`}>
      <div className="panel-card ask-main">
        <span className="ask-mark">
          <Icon name="terminal" />
        </span>
        <div>
          <p className="ask-title">{reason}</p>
          <p className="ask-who">{name} 想執行這個指令</p>
        </div>
        <pre className="ask-detail ask-command data">{detail}</pre>
        {folder && (
          <p className="ask-note">
            <Icon name="folder" size={14} />
            <span className="data">{folder}</span>
          </p>
        )}
        {question.risk && question.doubt && <Caution text={question.doubt} />}
        {caution && <Caution text={caution} />}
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
        {question.may_last && isOwner && (
          <button
            type="button"
            className="button"
            disabled={isAnswered}
            onClick={() => void answer(true, true)}
          >
            允許 15 分鐘
          </button>
        )}
        <button
          type="button"
          className="button button-key"
          disabled={isAnswered}
          onClick={() => void answer(true)}
        >
          允許一次
        </button>
      </div>
    </div>
  );
}

function Caution({ text }: { text: string }) {
  return (
    <p className="ask-note is-caution">
      <Icon name="alert" size={14} />
      <span>{text}</span>
    </p>
  );
}

/** What the reviewer stopped, for the user to run by hand if they want it. */
export function BlockedCommands({ turnId }: { turnId: string }) {
  const steps = useLoki((state) => state.traces[turnId] ?? NO_STEPS);
  return steps.map(({ seq, detail }) => {
    if (detail.kind !== "tool_finished" || detail.outcome !== "blocked") return null;
    const asked = steps.find(
      (step) =>
        step.detail.kind === "tool_requested" && step.detail.call.call_id === detail.call_id,
    )?.detail;
    if (asked?.kind !== "tool_requested") return null;
    return <BlockedCard key={seq} command={explainTool(asked.call).detail} why={detail.output} />;
  });
}

function BlockedCard({ command, why }: { command: string; why: string }) {
  const [isCopied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(command);
    setCopied(true);
    setTimeout(() => setCopied(false), COPIED_MS);
  };
  return (
    <div className="panel ask" role="group" aria-label="審查沒有通過">
      <div className="panel-card ask-main">
        <span className="ask-mark">
          <Icon name="shield" />
        </span>
        <div>
          <p className="ask-title">審查沒有通過，指令沒有執行</p>
          {why && <p className="ask-who">{why}</p>}
        </div>
        <pre className="ask-detail ask-command data">{command}</pre>
      </div>
      <div className="panel-foot ask-actions">
        <button type="button" className="button" onClick={() => void copy().catch(console.error)}>
          <Icon name={isCopied ? "check" : "copy"} size={16} />
          {isCopied ? "已複製" : "複製指令"}
        </button>
      </div>
    </div>
  );
}
