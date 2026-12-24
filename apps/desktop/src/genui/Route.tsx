import { Icon } from "../ui/Icon";
import { Panel } from "./Panel";
import type { ComponentOf, Leg, Mode } from "./types";

const DAY = 24 * 60;
const WORDS: Record<Mode, string> = {
  walk: "步行",
  train: "火車",
  bus: "巴士",
  flight: "飛機",
  car: "開車",
  boat: "船",
  bike: "自行車",
};

const minuteOf = (clock?: string) => {
  if (!clock) return undefined;
  const [hours = 0, minutes = 0] = clock.split(":").map(Number);
  return hours * 60 + minutes;
};

/** Minutes from one clock time to the next, past midnight too. */
const between = (from?: string, to?: string) => {
  const [start, end] = [minuteOf(from), minuteOf(to)];
  return start === undefined || end === undefined ? undefined : (end - start + DAY) % DAY;
};

const spoken = (minutes: number) => {
  const [hours, rest] = [Math.floor(minutes / 60), minutes % 60];
  return [hours && `${hours} 小時`, (rest || !hours) && `${rest} 分`].filter(Boolean).join(" ");
};

const lengthOf = ({ start, end, duration }: Leg) => {
  const minutes = between(start, end);
  return duration ?? (minutes ? spoken(minutes) : undefined);
};

/** How to get there: the whole way as one bar cut by time, then each leg. */
export function Route({ title, legs }: ComponentOf<"route">) {
  const [first, last] = [legs[0], legs.at(-1)];
  const parts = legs.map(({ start, end }) => between(start, end));
  // Waiting counts into the whole, so the bar is only drawn when all is known.
  const isTimed = legs.length > 1 && parts.every((part) => part !== undefined && part > 0);
  const whole = between(first?.start, last?.end);
  return (
    <Panel
      kind="route"
      title={title ?? `${first?.from} 到 ${last?.to}`}
      aside={whole ? <span className="panel-aside">{`全程 ${spoken(whole)}`}</span> : undefined}
    >
      {isTimed && (
        <div className="way" aria-hidden="true">
          {legs.map(({ mode }, at) => (
            <span key={at} className={`way-part is-${mode}`} style={{ flexGrow: parts[at] }}>
              <Icon name={mode} size={16} />
            </span>
          ))}
        </div>
      )}
      <ol className="legs">
        {legs.map((leg, at) => (
          <li key={at} className="leg">
            <span className={`leg-mode is-${leg.mode}`}>
              <Icon name={leg.mode} size={18} />
            </span>
            <div>
              <p className="leg-ends">
                {leg.from}
                <Icon name="next" size={14} />
                <span className="visually-hidden">到</span>
                {leg.to}
              </p>
              <p className="leg-note">
                {[leg.name ?? WORDS[leg.mode], lengthOf(leg), leg.note].filter(Boolean).join("，")}
              </p>
            </div>
            {(leg.start || leg.end) && (
              <p className="leg-time">
                {[leg.start, leg.end].filter(Boolean).join(leg.start && leg.end ? " – " : "")}
              </p>
            )}
          </li>
        ))}
      </ol>
    </Panel>
  );
}
