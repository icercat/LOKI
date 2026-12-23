import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { axisLabel, ticksFor, valueLabel } from "./scale";
import { Panel } from "./Panel";
import type { ComponentOf, Point } from "./types";

const HEIGHT = 190;
const TOP = 8;
const BOTTOM = 26;
const RIGHT = 8;
const AXIS_CHAR = 7;
const LABEL_CHAR = 12;
const STEP: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1 };

interface Plot {
  points: Point[];
  x(place: number): number;
  y(value: number): number;
  slot: number;
  active: number;
}

/** Follows the width of the chart's box, so text is never scaled. */
function useWidth() {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(520);
  useEffect(() => {
    const element = box.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const watcher = new ResizeObserver(([entry]) => {
      if (entry && entry.contentRect.width > 0) setWidth(entry.contentRect.width);
    });
    watcher.observe(element);
    return () => watcher.disconnect();
  }, []);
  return { box, width };
}

export function Chart({ kind, title, unit, points }: ComponentOf<"chart">) {
  const { box, width } = useWidth();
  const [chosen, setChosen] = useState<number | null>(null);
  const active = Math.min(chosen ?? points.length - 1, points.length - 1);
  const ticks = ticksFor(points.map(({ value }) => value));
  const low = ticks[0] ?? 0;
  const high = ticks.at(-1) ?? 1;
  const left = Math.max(...ticks.map((tick) => axisLabel(tick).length)) * AXIS_CHAR + 12;
  const slot = (width - left - RIGHT) / points.length;
  const x = (place: number) => left + slot * (place + 0.5);
  const y = (value: number) => TOP + ((high - value) / (high - low)) * (HEIGHT - TOP - BOTTOM);
  const band = Math.min(slot, 64);
  const plot: Plot = { points, x, y, slot, active };
  const shown = points[active];

  // Every label that has room; the rest are still read on hover and focus.
  const longest = Math.min(Math.max(...points.map(({ label }) => label.length)), 6);
  const every = Math.max(1, Math.ceil((longest * LABEL_CHAR + 8) / slot));

  const move = (event: KeyboardEvent<SVGGElement>) => {
    const step = STEP[event.key];
    if (!step) return;
    event.preventDefault();
    const next = (active + step + points.length) % points.length;
    setChosen(next);
    box.current?.querySelectorAll<SVGRectElement>(".chart-hit")[next]?.focus();
  };

  const readout = shown && (
    <p className="chart-readout">
      <span>{shown.label}</span>
      <strong>{valueLabel(shown.value)}</strong>
      {unit && <span>{unit}</span>}
    </p>
  );

  return (
    <Panel kind="chart" title={title} aside={readout}>
      <div ref={box} className="chart">
        <svg width={width} height={HEIGHT} role="group" aria-label={title ?? "圖表"}>
          <rect
            className="chart-band"
            x={x(active) - band / 2}
            y={TOP - 4}
            width={band}
            height={HEIGHT - TOP - BOTTOM + 4}
            rx={6}
            aria-hidden="true"
          />
          {ticks.map((tick) => (
            <g key={tick} aria-hidden="true">
              <line
                className={tick === 0 ? "chart-zero" : "chart-rule"}
                x1={left}
                x2={width - RIGHT}
                y1={y(tick)}
                y2={y(tick)}
              />
              <text className="chart-tick" x={left - 8} y={y(tick) + 4} textAnchor="end">
                {axisLabel(tick)}
              </text>
            </g>
          ))}
          {kind === "bar" ? <Bars {...plot} /> : <Route {...plot} />}
          {points.map(({ label }, place) =>
            place % every === 0 ? (
              <text
                key={place}
                className={place === active ? "chart-label is-active" : "chart-label"}
                x={x(place)}
                y={HEIGHT - 6}
                textAnchor="middle"
                aria-hidden="true"
              >
                {label.length > 6 ? `${label.slice(0, 5)}…` : label}
              </text>
            ) : null,
          )}
          <g onKeyDown={move} onPointerLeave={() => setChosen(null)}>
            {points.map((point, place) => (
              <rect
                key={place}
                className="chart-hit"
                x={left + slot * place}
                y={0}
                width={slot}
                height={HEIGHT}
                role="img"
                tabIndex={place === active ? 0 : -1}
                aria-label={`${point.label} ${valueLabel(point.value)}${unit ? ` ${unit}` : ""}`}
                onPointerEnter={() => setChosen(place)}
                onFocus={() => setChosen(place)}
              />
            ))}
          </g>
        </svg>
      </div>
    </Panel>
  );
}

function Bars({ points, x, y, slot, active }: Plot) {
  const wide = Math.max(2, Math.min(slot * 0.5, 36));
  return (
    <g aria-hidden="true">
      {points.map(({ value }, place) => {
        const end = y(value);
        const base = y(0);
        // Rounded at the far end only; the near end sits on the zero line.
        const r = Math.min(5, wide / 2, Math.abs(base - end));
        const up = value >= 0 ? 1 : -1;
        const from = x(place) - wide / 2;
        const path = `M${from} ${base}V${end + r * up}Q${from} ${end} ${from + r} ${end}H${
          from + wide - r
        }Q${from + wide} ${end} ${from + wide} ${end + r * up}V${base}Z`;
        return (
          <path
            key={place}
            className={place === active ? "chart-bar is-active" : "chart-bar"}
            d={path}
          />
        );
      })}
    </g>
  );
}

function Route({ points, x, y, slot, active }: Plot) {
  const path = points
    .map(({ value }, place) => `${place ? "L" : "M"}${x(place)} ${y(value)}`)
    .join("");
  const [first, last] = [x(0), x(points.length - 1)];
  const hasPoints = slot >= 14;
  return (
    <g aria-hidden="true">
      <path className="chart-area" d={`${path}L${last} ${y(0)}L${first} ${y(0)}Z`} />
      <line className="chart-guide" x1={x(active)} x2={x(active)} y1={TOP} y2={y(0)} />
      <path className="chart-route" d={path} />
      {points.map(({ value }, place) =>
        hasPoints || place === active ? (
          <circle
            key={place}
            className={place === active ? "chart-point is-active" : "chart-point"}
            cx={x(place)}
            cy={y(value)}
            r={place === active ? 5 : 3}
          />
        ) : null,
      )}
    </g>
  );
}
