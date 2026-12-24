import { useState } from "react";
import type { Acting } from "./Actions";
import { Part } from "./Part";
import type { ComponentOf, Mark } from "./types";

const WEEK = ["日", "一", "二", "三", "四", "五", "六"];
const DAY_MS = 86_400_000;

const wordsFor = (date: string) => `${Number(date.slice(5, 7))} 月 ${Number(date.slice(8))} 日`;
const isoOf = (time: number) => new Date(time).toISOString().slice(0, 10);

const today = () => {
  const now = new Date();
  return isoOf(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()));
};

const spanOf = ({ date, end }: Mark) =>
  date === end
    ? wordsFor(date)
    : `${wordsFor(date)} – ${date.slice(0, 7) === end.slice(0, 7) ? `${Number(end.slice(8))} 日` : wordsFor(end)}`;

/** One month, with what happens in it. A free day can be offered to pick. */
export function Calendar({ title, month, days, pick, isLive, onSend }: ComponentOf<"calendar"> & Acting) {
  const [chosen, setChosen] = useState<string | null>(null);
  const [pointed, setPointed] = useState<number | null>(null);
  const [year = 0, number = 1] = month.split("-").map(Number);
  const first = Date.UTC(year, number - 1, 1);
  const count = new Date(Date.UTC(year, number, 0)).getUTCDate();
  const dates = Array.from({ length: count }, (_, at) => isoOf(first + at * DAY_MS));
  const now = today();

  const choose = async (date: string) => {
    setChosen(date);
    if (!(await onSend(wordsFor(date)))) setChosen(null);
  };

  return (
    <Part
      kind="calendar"
      title={title ?? `${year} 年 ${number} 月`}
      aside={title && <span className="part-aside">{`${year} 年 ${number} 月`}</span>}
    >
      <div className="calendar">
        <div className="month">
          {WEEK.map((name) => (
            <span key={name} className="month-name">
              {name}
            </span>
          ))}
          {dates.map((date, at) => {
            const mark = days.findIndex((day) => day.date <= date && date <= day.end);
            const found = days[mark];
            const classes = [
              "day",
              found && "is-marked",
              found?.date === date && "is-start",
              found?.end === date && "is-end",
              mark >= 0 && mark === pointed && "is-pointed",
              date === now && "is-today",
              chosen === date && "is-chosen",
            ];
            const shared = {
              className: classes.filter(Boolean).join(" "),
              style: at === 0 ? { gridColumnStart: new Date(first).getUTCDay() + 1 } : undefined,
              "aria-label": [wordsFor(date), found?.label].filter(Boolean).join("，"),
              onPointerEnter: () => setPointed(mark < 0 ? null : mark),
              onPointerLeave: () => setPointed(null),
            };
            return pick ? (
              <button
                key={date}
                type="button"
                {...shared}
                aria-pressed={chosen === date}
                disabled={!isLive || chosen !== null || !!found}
                onClick={() => void choose(date)}
              >
                <span>{at + 1}</span>
              </button>
            ) : (
              <span key={date} role="img" {...shared}>
                <span>{at + 1}</span>
              </span>
            );
          })}
        </div>
        {days.length > 0 && (
          <ul className="month-list">
            {days.map((day, at) => (
              <li
                key={at}
                className={at === pointed ? "is-pointed" : undefined}
                onPointerEnter={() => setPointed(at)}
                onPointerLeave={() => setPointed(null)}
              >
                <span className="month-span">{spanOf(day)}</span>
                {day.label}
              </li>
            ))}
          </ul>
        )}
      </div>
    </Part>
  );
}
