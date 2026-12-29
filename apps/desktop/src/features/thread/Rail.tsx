import { poseFor } from "../../lib/companion";
import type { Mood } from "../../lib/mood";
import { useTheme } from "../../lib/theme";
import type { TurnView } from "../../protocol/TurnView";
import type { Moment } from "../../state/reduce";
import { inspect, useLoki } from "../../state/store";
import { Sprite } from "../../ui/Sprite";

const nameOf = ({ attempt, status }: TurnView) =>
  `第 ${attempt} 次${status === "failed" ? "失敗" : "已停止"}`;

/**
 * All attempts at one message on a hairline, once there is more than one: those
 * that ended early, then the one that was kept, if any.
 */
export function Rail({ moment: { current, branches } }: { moment: Moment }) {
  const inspecting = useLoki((state) => state.inspecting);
  const isKept = !branches.includes(current);
  if (branches.length + Number(isKept) < 2) return null;
  return (
    <div className="rail">
      {branches.map((turn) => (
        <button
          key={turn.id}
          type="button"
          className={`rail-stop is-${turn.status}`}
          aria-label={`${nameOf(turn)}，查看過程`}
          title="查看過程"
          aria-pressed={inspecting === turn.id}
          onClick={() => inspect(inspecting === turn.id ? null : turn.id)}
        >
          {nameOf(turn)}
        </button>
      ))}
      {isKept && <span className="rail-stop is-kept">第 {current.attempt} 次</span>}
    </div>
  );
}

/** The character stands beside the answer in progress, then the newest one. */
export function Now({ mood }: { mood: Mood }) {
  const character = useTheme((state) => state.character);
  return (
    <span className="rail-now">
      <Sprite character={character} action={poseFor(character.actions, mood)} height={44} />
    </span>
  );
}
