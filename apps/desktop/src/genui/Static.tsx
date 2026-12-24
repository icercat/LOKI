// Components that only show: figures, a table, a card and a timeline.
import { Icon } from "../ui/Icon";
import { Panel } from "./Panel";
import { Spark } from "./Spark";
import type { ComponentOf, Trend } from "./types";

const TREND_WORDS: Record<Trend, string> = { up: "上升", down: "下降", flat: "持平" };
const TREND_ICONS = { up: "rise", down: "fall", flat: "flat" } as const;

export function Stats({ items }: ComponentOf<"stats">) {
  return (
    <section className="panel is-stats">
      <dl className="stats">
        {items.map((item, place) => (
          <div className="panel-card stat" key={place}>
            <dt>{item.label}</dt>
            <dd className="stat-value">{item.value}</dd>
            {(item.change || item.trend) && (
              <dd className="stat-change">
                {item.trend && (
                  <>
                    <Icon name={TREND_ICONS[item.trend]} size={14} />
                    <span className="visually-hidden">{TREND_WORDS[item.trend]}</span>
                  </>
                )}
                {item.change}
              </dd>
            )}
            {item.points.length > 1 && <Spark points={item.points} />}
          </div>
        ))}
      </dl>
    </section>
  );
}

export function Table({ title, columns, rows }: ComponentOf<"table">) {
  // A column of numbers lines up on the right, heading included.
  const isNumeric = columns.map((_, at) => rows.every((row) => typeof row[at] === "number"));
  const sideOf = (at: number) => (isNumeric[at] ? "is-number" : undefined);
  return (
    <Panel kind="table" title={title}>
      <div className="table-scroll" tabIndex={0} role="group" aria-label={title ?? "表格"}>
        <table>
          <thead>
            <tr>
              {columns.map((column, at) => (
                <th key={at} scope="col" className={sideOf(at)}>
                  {column}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, place) => (
              <tr key={place}>
                {row.map((value, at) => (
                  <td key={at} className={sideOf(at)}>
                    {typeof value === "number" ? value.toLocaleString("zh-TW") : value}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Panel>
  );
}

export function Card({ title, text, facts }: ComponentOf<"card">) {
  return (
    <section className="panel is-card" aria-label={title}>
      <div className="panel-card">
        <h3 className="card-title">{title}</h3>
        {text && <p className="card-text">{text}</p>}
      </div>
      {facts.length > 0 && (
        <dl className="facts">
          {facts.map((fact, place) => (
            <div key={place}>
              <dt>{fact.label}</dt>
              <dd>{fact.value}</dd>
            </div>
          ))}
        </dl>
      )}
    </section>
  );
}

export function Timeline({ title, items }: ComponentOf<"timeline">) {
  return (
    <Panel kind="timeline" title={title}>
      <ol className="stops">
        {items.map((item, place) => (
          <li className="stop" key={place}>
            <span className="stop-time">{item.time}</span>
            <span className="stop-title">{item.title}</span>
            {item.note && <span className="stop-note">{item.note}</span>}
          </li>
        ))}
      </ol>
    </Panel>
  );
}
