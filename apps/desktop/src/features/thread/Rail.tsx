import { moodOf } from "../../lib/mood";
import { useTheme } from "../../lib/theme";
import type { TurnView } from "../../protocol/TurnView";
import type { Moment } from "../../state/reduce";
import { inspect, useLoki } from "../../state/store";
import { Sprite } from "../../ui/Sprite";

const FIRST_BRANCH = 44;
const BRANCH_STEP = 40;

export const branchTop = (index: number) => FIRST_BRANCH + index * BRANCH_STEP;

const describe = ({ attempt, status }: TurnView) =>
  `第 ${attempt} 次${status === "failed" ? "失敗" : "已停止"}，查看過程`;

/**
 * The timeline. Every attempt that ended early leaves a side track; the line
 * carries on only through the answer that was kept.
 */
export function Rail({ moment, isNow }: { moment: Moment; isNow: boolean }) {
  const inspecting = useLoki((state) => state.inspecting);
  return (
    <div className="rail">
      <span className="rail-line" />
      <span className="rail-start" />
      {moment.branches.map((turn, index) => (
        <button
          key={turn.id}
          type="button"
          className={`branch is-${turn.status}`}
          style={{ top: branchTop(index) }}
          aria-label={describe(turn)}
          title={describe(turn)}
          aria-pressed={inspecting === turn.id}
          onClick={() => inspect(inspecting === turn.id ? null : turn.id)}
        >
          <svg width="40" height="34" fill="none" aria-hidden="true">
            <path className="spur-edge" d="M5 0C5 16 16 24 32 24" />
            <path className="spur" d="M5 0C5 16 16 24 32 24" />
            <path className="buffer" d="M33 16v16" />
          </svg>
        </button>
      ))}
      {isNow && <Now turn={moment.current} />}
    </div>
  );
}

/** The character stands where the timeline is now. */
function Now({ turn }: { turn: TurnView }) {
  const character = useTheme((state) => state.character);
  return (
    <span className="rail-now">
      <Sprite character={character} action={moodOf(turn.status)} height={66} />
    </span>
  );
}
