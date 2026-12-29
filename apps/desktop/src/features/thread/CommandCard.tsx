import { useState } from "react";
import { COMMAND, explainTool, RISKS } from "../../lib/explain";
import { useTheme } from "../../lib/theme";
import type { Question } from "../../protocol/Question";
import type { TraceStep } from "../../protocol/TraceStep";
import type { TurnView } from "../../protocol/TurnView";
import { useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { AskActions } from "./AskActions";
import { useAnswer } from "./useAnswer";

const COPIED_MS = 2_000;
const NO_STEPS: readonly TraceStep[] = [];

/** A command that waits for a yes: first why, then exactly what. */
export function CommandCard({ turn, question }: { turn: TurnView; question: Question }) {
  const asked = useAnswer(turn);
  const name = useTheme((state) => state.theme.name);
  const { reason, folder, detail } = explainTool(question);
  const { risk, doubt } = question;

  return (
    <div className="ask" role="group" aria-label={`執行指令：${reason}`}>
      <div className="ask-main">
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
        {risk && (
          <p className={risk === "unfamiliar" ? "ask-note" : "ask-note is-caution"}>
            <Icon name="alert" size={14} />
            {RISKS[risk]}
          </p>
        )}
        {doubt !== null && (
          <p className="ask-note">
            <Icon name="shield" size={14} />
            {doubt || "審查沒有結果，請自行判斷"}
          </p>
        )}
      </div>
      <AskActions {...asked} once="允許一次" lasting="允許 15 分鐘" />
    </div>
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
    if (asked?.kind !== "tool_requested" || asked.call.name !== COMMAND) return null;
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
    <div className="ask" role="group" aria-label="審查沒有通過">
      <div className="ask-main">
        <span className="ask-mark">
          <Icon name="shield" />
        </span>
        <div>
          <p className="ask-title">審查沒有通過，指令沒有執行</p>
          {why && <p className="ask-who">{why}</p>}
        </div>
        <pre className="ask-detail ask-command data">{command}</pre>
      </div>
      <div className="ask-actions">
        <button type="button" className="button" onClick={() => void copy().catch(console.error)}>
          <Icon name={isCopied ? "check" : "copy"} size={16} />
          {isCopied ? "已複製" : "複製指令"}
        </button>
      </div>
    </div>
  );
}
