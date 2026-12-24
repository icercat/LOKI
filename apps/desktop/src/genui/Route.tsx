import { Icon } from "../ui/Icon";
import { Panel } from "./Panel";
import type { ComponentOf, Leg, Mode } from "./types";

const DAY = 24 * 60;
const MOST_IN_BAR = 12;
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

/** Clock times of a flight are often in two time zones. */
const lengthOf = ({ mode, start, end, duration }: Leg) => {
  const minutes = mode === "flight" ? undefined : between(start, end);
  return duration ?? (minutes ? spoken(minutes) : undefined);
};

/** How to get there: the whole way as one bar cut by time, then each leg. */
export function Route({ title, legs }: ComponentOf<"route">) {
  const [first, last] = [legs[0], legs.at(-1)];
  const parts = legs.map(({ start, end }) => between(start, end));
  const isKnown = legs.every(({ mode }, at) => mode !== "flight" && parts[at]);
  const hasBar = isKnown && legs.length > 1 && legs.length <= MOST_IN_BAR;
  // Added up with the waits in between, so that it can take more than a day.
  const waits = legs.map(({ start }, at) => (at ? between(legs[at - 1]?.end, start) : 0));
  const whole = [...parts, ...waits].reduce<number>((sum, part) => sum + (part ?? 0), 0);
  return (
    <Panel
      kind="route"
      title={title ?? `${first?.from} 到 ${last?.to}`}
      aside={isKnown ? <span className="panel-aside">{`全程 ${spoken(whole)}`}</span> : undefined}
    >
      {hasBar && (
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
