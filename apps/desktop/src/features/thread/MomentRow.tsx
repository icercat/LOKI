import { type CSSProperties, memo } from "react";
import { plainText } from "../../genui/parse";
import { STAGES } from "../../lib/explain";
import { clock, number, seconds } from "../../lib/format";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished, type Moment } from "../../state/reduce";
import { readTurn, stopReading, useSpeech } from "../../state/speech";
import { inspect, retryTurn, useLoki } from "../../state/store";
import { CopyButton } from "../../ui/CopyButton";
import { Icon } from "../../ui/Icon";
import { Answer } from "./Answer";
import { branchTop, Rail } from "./Rail";

/** Longer than this, a message is set as text rather than as a station name. */
const LONG_MESSAGE = 60;

interface Props {
  moment: Moment;
  isLast: boolean;
}

export const MomentRow = memo(function MomentRow({ moment, isLast }: Props) {
  const { current, branches } = moment;
  const isCut = current.status === "failed" || current.status === "cancelled";
  const isLong = current.user_text.length > LONG_MESSAGE || current.user_text.includes("\n");
  const style = {
    "--cut": `${branchTop(branches.length - 1)}px`,
    minHeight: branches.length ? branchTop(branches.length) + 24 : undefined,
  } as CSSProperties;

  return (
    <li
      className={`moment ${isLast ? "is-now" : ""} ${isCut ? "is-cut" : ""}`}
      style={style}
      data-turn={current.id}
    >
      <Rail moment={moment} isNow={isLast && !isCut} />
      <div className="station">
        <p className={isLong ? "said is-long" : "said"}>
          <span className="visually-hidden">你：</span>
          {current.user_text}
        </p>
        <time className="station-time">{clock(current.created_at)}</time>
      </div>
      <Answer turn={current} isLive={isLast && current.status === "completed"} />
      <Foot turn={current} canRetry={isLast && isCut} />
    </li>
  );
});

function Foot({ turn, canRetry }: { turn: TurnView; canRetry: boolean }) {
  const isInspecting = useLoki((state) => state.inspecting === turn.id);
  const facts = isFinished(turn.status)
    ? [
        turn.error ? `停在${STAGES[turn.error.stage]}` : null,
        turn.finished_at ? seconds(turn.finished_at - turn.created_at) : null,
        turn.usage ? `${number(turn.usage.output_tokens)} tokens` : null,
      ].filter(Boolean)
    : ["過程"];

  const canSpeak = useLoki((state) => state.status?.can_speak === true);
  const isReading = useSpeech((state) => state.turnId === turn.id);
  const words = isFinished(turn.status) ? plainText(turn.reply_text).trim() : "";

  return (
    <div className="moment-foot">
      {canRetry && (
        <button type="button" className="button button-key" onClick={() => void retryTurn(turn)}>
          <Icon name="retry" size={15} />
          重試
        </button>
      )}
      <button
        type="button"
        className="trace-link"
        aria-pressed={isInspecting}
        title="查看過程"
        onClick={() => inspect(isInspecting ? null : turn.id)}
      >
        <Icon name="trace" size={15} />
        {facts.join(" · ")}
      </button>
      {canSpeak && words && (
        <button
          type="button"
          className="trace-link"
          aria-pressed={isReading}
          onClick={() => (isReading ? stopReading() : readTurn(turn))}
        >
          <Icon name="voice" size={15} />
          {isReading ? "停止朗讀" : "朗讀"}
        </button>
      )}
      {words && <CopyButton className="trace-link" label="複製" text={words} />}
    </div>
  );
}
