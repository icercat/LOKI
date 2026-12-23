import { type CSSProperties, memo } from "react";
import Markdown from "react-markdown";
import { STAGES, TURN_ERRORS } from "../../lib/explain";
import { number, seconds } from "../../lib/format";
import type { TurnStatus } from "../../protocol/TurnStatus";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished, type Moment } from "../../state/reduce";
import { readTurn, stopReading, useSpeech } from "../../state/speech";
import { inspect, retryTurn, useLoki } from "../../state/store";
import { useTheme } from "../../lib/theme";
import { Icon } from "../../ui/Icon";
import { branchTop, Rail } from "./Rail";
import { ToolCard } from "./ToolCard";

const PROGRESS: Partial<Record<TurnStatus, string>> = {
  queued: "排隊中",
  building_context: "讀取對話",
  calling_model: "等待模型",
  streaming: "思考中",
  running_tool: "使用工具",
};

interface Props {
  moment: Moment;
  isLast: boolean;
}

export const MomentRow = memo(function MomentRow({ moment, isLast }: Props) {
  const { current, branches } = moment;
  const isCut = current.status === "failed" || current.status === "cancelled";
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
      <p className="said">
        <span className="visually-hidden">你：</span>
        {current.user_text}
      </p>
      <Reply turn={current} />
      <Foot turn={current} canRetry={isLast && isCut} />
    </li>
  );
});

function Reply({ turn }: { turn: TurnView }) {
  const name = useTheme((state) => state.theme.name);
  const isTalking = turn.reply_text.trim() !== "" && turn.status === "streaming";
  const waiting = !isTalking && PROGRESS[turn.status];
  return (
    <>
      {turn.reply_text.trim() && (
        <div className="reply">
          <span className="visually-hidden">{name}：</span>
          <Markdown
            // Pictures would load from wherever the model points.
            disallowedElements={["img"]}
            components={{
              a: ({ href, children }) => (
                <a href={href} target="_blank" rel="noreferrer">
                  {children}
                </a>
              ),
            }}
          >
            {turn.reply_text}
          </Markdown>
        </div>
      )}
      {waiting && (
        <p className="waiting" role="status">
          {waiting}
        </p>
      )}
      <ToolCard key={turn.pending?.call_id} turn={turn} />
      {turn.error && (
        <div className="failure" role="alert">
          <p className="failure-title">{TURN_ERRORS[turn.error.kind].title}</p>
          <p>{TURN_ERRORS[turn.error.kind].fix}</p>
        </div>
      )}
      {turn.status === "cancelled" && (
        <div className="failure is-stopped">
          <p className="failure-title">已停止</p>
        </div>
      )}
    </>
  );
}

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

  return (
    <div className="moment-foot">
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
      {canSpeak && turn.reply_text && isFinished(turn.status) && (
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
      {canRetry && (
        <button
          type="button"
          className="button button-small"
          onClick={() => void retryTurn(turn)}
        >
          <Icon name="retry" size={15} />
          重試
        </button>
      )}
    </div>
  );
}
