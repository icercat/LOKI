import { Icon } from "../ui/Icon";
import { Panel } from "./Panel";
import { valueLabel } from "./scale";
import type { ComponentOf, Goal } from "./types";

const MOST_RINGS = 4;
const RADIUS = 31;
const AROUND = 2 * Math.PI * RADIUS;

const partOf = ({ value, max }: Goal) => Math.min(1, value / max);
/** Rounded down, so that nothing is done before it is. The bit more keeps 29
    of 100 from becoming 28. */
const percentOf = ({ value, max }: Goal) => Math.floor((value * 100) / max + 1e-9);
const isPercent = ({ unit, max }: Goal) => unit === "%" && max === 100;
const amountOf = (goal: Goal) => {
  const { value, max, unit } = goal;
  if (isPercent(goal)) return `${valueLabel(value)}%`;
  return `${valueLabel(value)} / ${valueLabel(max)}${unit ? ` ${unit}` : ""}`;
};

/** How far along: a ring for a few, bars for many. */
export function Progress({ title, items }: ComponentOf<"progress">) {
  const hasRings = items.length <= MOST_RINGS;
  return (
    <Panel kind="progress" title={title}>
      <ul className={hasRings ? "goals" : "goals is-bars"}>
        {items.map((goal, place) => (
          <li key={place} className="goal">
            {hasRings && <Ring {...goal} />}
            <span className="goal-label">{goal.label}</span>
            {!(hasRings && isPercent(goal)) && <span className="goal-amount">{amountOf(goal)}</span>}
            {!hasRings && (
              <span className="goal-track" aria-hidden="true">
                <span style={{ transform: `scaleX(${partOf(goal)})` }} />
              </span>
            )}
          </li>
        ))}
      </ul>
    </Panel>
  );
}

function Ring(goal: Goal) {
  const part = partOf(goal);
  return (
    <span className="ring">
      <svg viewBox="0 0 76 76" width={76} height={76} aria-hidden="true">
        <circle className="ring-bed" cx={38} cy={38} r={RADIUS} />
        {part > 0 && (
          <circle
            className="ring-part"
            cx={38}
            cy={38}
            r={RADIUS}
            strokeDasharray={`${part * AROUND} ${AROUND}`}
          />
        )}
      </svg>
      <strong>
        {part === 1 ? <Icon name="check" size={24} /> : `${percentOf(goal)}%`}
        {part === 1 && <span className="visually-hidden">達成</span>}
      </strong>
    </span>
  );
}
