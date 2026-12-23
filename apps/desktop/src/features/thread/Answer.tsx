import { TURN_ERRORS } from "../../lib/explain";
import { useTheme } from "../../lib/theme";
import type { TurnStatus } from "../../protocol/TurnStatus";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished } from "../../state/reduce";
import { Reply } from "./Reply";
import { ToolCard } from "./ToolCard";

const PROGRESS: Partial<Record<TurnStatus, string>> = {
  queued: "排隊中",
  building_context: "讀取對話",
  calling_model: "等待模型",
  streaming: "思考中",
  running_tool: "使用工具",
};

/** What came back for a message: words, a question about a tool, or a failure. */
export function Answer({ turn, isLive }: { turn: TurnView; isLive: boolean }) {
  const name = useTheme((state) => state.theme.name);
  const isTalking = turn.reply_text.trim() !== "" && turn.status === "streaming";
  const waiting = !isTalking && PROGRESS[turn.status];
  return (
    <>
      <Reply
        turnId={turn.id}
        text={turn.reply_text}
        name={name}
        isLive={isLive}
        isDone={isFinished(turn.status)}
      />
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
