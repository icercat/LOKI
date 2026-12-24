import { useState } from "react";
import { Panel } from "./Panel";
import { valueLabel } from "./scale";
import type { ComponentOf } from "./types";

const MOST = 6;

const percent = (share: number) => (share > 0 && share < 0.01 ? "<1%" : `${Math.round(share * 100)}%`);

/** Parts of a whole: one bar cut to size, and each part named below it. */
export function Share({ title, unit, points }: ComponentOf<"chart">) {
  const [chosen, setChosen] = useState<number | null>(null);
  const sorted = points.toSorted((a, b) => b.value - a.value);
  const rest = sorted.slice(MOST - 1);
  const parts =
    sorted.length > MOST
      ? [
          ...sorted.slice(0, MOST - 1),
          { label: "其他", value: rest.reduce((sum, { value }) => sum + value, 0) },
        ]
      : sorted;
  const whole = parts.reduce((sum, { value }) => sum + value, 0);
  const active = chosen ?? 0;
  const classOf = (name: string, place: number) =>
    `${name} shade-${place}${place === active ? " is-active" : ""}`;

  return (
    <Panel
      kind="share"
      title={title}
      aside={<span className="panel-aside">{`共 ${valueLabel(whole)}${unit ? ` ${unit}` : ""}`}</span>}
    >
      <div onPointerLeave={() => setChosen(null)}>
        <div className="share-bar" aria-hidden="true">
          {parts.map(({ value }, place) => (
            <span
              key={place}
              className={classOf("share-part", place)}
              style={{ flexGrow: value }}
              onPointerEnter={() => setChosen(place)}
            />
          ))}
        </div>
        <ul className="share-list">
          {parts.map(({ label, value }, place) => (
            <li
              key={place}
              className={classOf("share-row", place)}
              onPointerEnter={() => setChosen(place)}
            >
              <span className="share-key" aria-hidden="true" />
              <span className="share-label">{label}</span>
              <span className="share-value">
                {valueLabel(value)}
                {unit && ` ${unit}`}
              </span>
              <strong>{percent(value / whole)}</strong>
            </li>
          ))}
        </ul>
      </div>
    </Panel>
  );
}
