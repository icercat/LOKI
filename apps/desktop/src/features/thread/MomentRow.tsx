import { memo } from "react";
import { plainText } from "../../genui/parse";
import { STAGES } from "../../lib/explain";
import { clock, number, seconds } from "../../lib/format";
import type { Mood } from "../../lib/mood";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished, type Moment } from "../../state/reduce";
import { readTurn, stopReading, useSpeech } from "../../state/speech";
import { inspect, retryTurn, useLoki } from "../../state/store";
import { CopyButton } from "../../ui/CopyButton";
import { Icon } from "../../ui/Icon";
import { Answer, Waiting } from "./Answer";
import { Now, Rail } from "./Rail";
import { Said } from "./Said";
import { isRemarkThread } from "../../state/remarks";
import { RemarkPicture } from "./RemarkPicture";

interface Props {
  moment: Moment;
  isLast: boolean;
  mood?: Mood;
}

export const MomentRow = memo(function MomentRow({ moment, isLast, mood }: Props) {
  const { current } = moment;
  if (isRemarkThread(current.conversation_id) && !current.user_text) {
    return (
      <li className="moment" data-turn={current.id}>
        <RemarkPicture turn={current} />
        <div className="remark-line">{current.reply_text}</div>
      </li>
    );
  }
  const isCut = current.status === "failed" || current.status === "cancelled";

  return (
    <li className={isLast ? "moment is-now" : "moment"} data-turn={current.id}>
      <div className="mine">
        <Said text={current.user_text} />
        <time className="said-at">{clock(current.created_at)}</time>
      </div>
      <Rail moment={moment} />
      <Answer turn={current} isLive={isLast && current.status === "completed"} />
      <Foot turn={current} mood={isCut ? undefined : mood} canRetry={isLast && isCut} />
    </li>
  );
});

interface FootProps {
  turn: TurnView;
  mood?: Mood;
  canRetry: boolean;
}

function Foot({ turn, mood, canRetry }: FootProps) {
  const isInspecting = useLoki((state) => state.inspecting === turn.id);
  const facts = isFinished(turn.status)
    ? [
        turn.error ? `停在${STAGES[turn.error.stage]}` : null,
        turn.finished_at ? seconds(turn.finished_at - turn.created_at) : null,
        turn.usage ? `${number(turn.usage.output_tokens)} tokens` : null,
      ].filter(Boolean)
    : ["過程"];

  const canSpeak = useSpeech((state) => state.canSpeak);
  const isReading = useSpeech((state) => state.turnId === turn.id);
  const words = isFinished(turn.status) ? plainText(turn.reply_text).trim() : "";

  return (
    <div className="moment-foot">
      {mood && <Now mood={mood} />}
      <Waiting turn={turn} />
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
