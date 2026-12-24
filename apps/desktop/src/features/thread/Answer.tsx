import { TURN_ERRORS } from "../../lib/explain";
import { useTheme } from "../../lib/theme";
import type { TurnStatus } from "../../protocol/TurnStatus";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished } from "../../state/reduce";
import { Icon } from "../../ui/Icon";
import { BlockedCommands } from "./CommandCard";
import { Deeds } from "./Deeds";
import { Reply } from "./Reply";
import { ToolCard } from "./ToolCard";
import { useDeeds } from "./useDeeds";

const PROGRESS: Partial<Record<TurnStatus, string>> = {
  queued: "排隊中",
  building_context: "讀取對話",
  calling_model: "等待模型",
  streaming: "思考中",
  reviewing: "審查指令",
  running_tool: "使用工具",
};

/** What came back for a message: words, a question about a tool, or a failure. */
export function Answer({ turn, isLive }: { turn: TurnView; isLive: boolean }) {
  const name = useTheme((state) => state.theme.name);
  return (
    <>
      <Deeds turn={turn} />
      <Reply
        turnId={turn.id}
        text={turn.reply_text}
        name={name}
        isLive={isLive}
        isDone={isFinished(turn.status)}
      />
      <BlockedCommands turnId={turn.id} />
      <ToolCard key={turn.pending?.call_id} turn={turn} />
      {turn.error && (
        <div className="failure" role="alert">
          <span className="failure-mark">
            <Icon name="alert" />
          </span>
          <div>
            <p className="failure-title">{TURN_ERRORS[turn.error.kind].title}</p>
            <p>{TURN_ERRORS[turn.error.kind].fix}</p>
          </div>
        </div>
      )}
      {turn.status === "cancelled" && <p className="stopped">已停止</p>}
    </>
  );
}

/** What is going on until the first words arrive. */
export function Waiting({ turn }: { turn: TurnView }) {
  const isTalking = turn.reply_text.trim() !== "" && turn.status === "streaming";
  const isTold = useDeeds(turn).some(({ state }) => state === "running");
  // The step that is going on says it better.
  const isKnown = isTold && turn.status === "running_tool";
  const words = !isTalking && !isKnown && PROGRESS[turn.status];
  if (!words) return null;
  return (
    <p className="waiting shimmer" role="status">
      {words}
    </p>
  );
}
