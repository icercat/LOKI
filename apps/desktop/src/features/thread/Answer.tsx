import { explainTurn } from "../../lib/explain";
import { useTheme } from "../../lib/theme";
import type { TurnStatus } from "../../protocol/TurnStatus";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished } from "../../state/reduce";
import { useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { BlockedCommands } from "./CommandCard";
import { Deeds } from "./Deeds";
import { Reply } from "./Reply";
import { ToolCard } from "./ToolCard";
import type { ToolActivity } from "./useTurnActivity";

const PROGRESS: Partial<Record<TurnStatus, string>> = {
  queued: "排隊中",
  building_context: "讀取對話",
  calling_model: "等待模型",
  streaming: "思考中",
};

/** What came back for a message: words, a question about a tool, or a failure. */
export function Answer({ turn, isLive }: { turn: TurnView; isLive: boolean }) {
  const name = useTheme((state) => state.theme.name);
  const steps = useLoki((state) => state.traces[turn.id]);
  const note = explainTurn(turn, steps);
  return (
    <>
      <Deeds turn={turn} />
      <Reply
        key={turn.id}
        turnId={turn.id}
        text={turn.reply_text}
        name={name}
        isLive={isLive}
        isDone={isFinished(turn.status)}
      />
      <BlockedCommands turnId={turn.id} />
      {turn.status === "awaiting_approval" && <ToolCard key={turn.pending?.call_id} turn={turn} />}
      {note && turn.error && (
        <div className="failure" role="alert">
          <span className="failure-mark">
            <Icon name="alert" />
          </span>
          <div>
            <p className="failure-title">{note.title}</p>
            <p>{note.fix}</p>
            {note.budget && <p className="data">{note.budget}</p>}
          </div>
        </div>
      )}
      {note && !turn.error && (
        <p className="stopped" role="status">
          {note.title}。{note.fix}
          {note.budget && <><br />{note.budget}</>}
        </p>
      )}
      {turn.status === "cancelled" && <p className="stopped">已停止</p>}
    </>
  );
}

/** What is going on until the first words arrive. */
export function Waiting({ turn }: { turn: TurnView }) {
  const isTalking = turn.reply_text.trim() !== "" && turn.status === "streaming";
  const words = !isTalking && PROGRESS[turn.status];
  if (!words) return null;
  return (
    <p className="waiting shimmer" role="status">
      {words}
    </p>
  );
}

const TOOL_STATUS = {
  awaiting_approval: "等待你允許",
  reviewing: "正在審查指令",
  running_tool: "正在使用工具",
};

/** Stays beside the input even when a long reply has scrolled the steps away. */
export function ToolStatus({ tool }: { tool: ToolActivity | null }) {
  if (!tool) return null;
  const { status, labels } = tool;
  const asking = status === "awaiting_approval";
  const running = status === "running_tool";
  const text = running && labels.length > 1 ? `正在使用 ${labels.length} 項工具` : TOOL_STATUS[status];
  const names = [...new Set(labels)].join("、");
  return (
    <p className="tool-status" role="status" aria-atomic="true">
      <Icon name={running ? "tool" : "shield"} size={16} />
      <span className={asking ? undefined : "shimmer"}>{text}</span>
      {names && <span className="tool-status-names"> · {names}</span>}
    </p>
  );
}
