// One reader for each component: a line of JSON in, a checked component out.
import * as more from "./validate-more";
import { entries, flag, isRecord, LIMITS, list, number, options, type Raw, text, word } from "./read";
import type { Cell, Component, Field, FieldKind, Point, Stat } from "./types";

export { LIMITS } from "./read";

const MAX_SECONDS = 24 * 60 * 60;
const MAX_TREND = 60;

function stat(raw: Raw): Stat | undefined {
  const label = text(raw.label);
  const value = text(raw.value);
  if (!label || value === undefined) return undefined;
  const trend = word(raw.trend, ["up", "down", "flat"]);
  return { label, value, change: text(raw.change), trend, points: list(raw.points, number, MAX_TREND) };
}

const cell = (value: unknown): Cell =>
  typeof value === "number" && Number.isFinite(value) ? value : (text(value) ?? "");

function table(raw: Raw): Component | undefined {
  const columns = list(raw.columns, (name) => text(name) ?? "", LIMITS.columns);
  const rows = list(
    raw.rows,
    (row) => (Array.isArray(row) ? columns.map((_, place) => cell(row[place])) : undefined),
    LIMITS.items,
  );
  if (!columns.length || !rows.length) return undefined;
  return { type: "table", title: text(raw.title), columns, rows };
}

function point(raw: Raw): Point | undefined {
  const label = text(raw.label);
  const value = number(raw.value);
  return label && value !== undefined ? { label, value } : undefined;
}

function chart(raw: Raw): Component | undefined {
  const points = entries(raw.points, point);
  if (!points.length) return undefined;
  const asked = word(raw.kind, ["bar", "line", "share"]) ?? "bar";
  // Shares of a whole: with less than nothing there is no whole.
  const isWhole = points.every(({ value }) => value >= 0) && points.some(({ value }) => value > 0);
  const kind = asked === "share" && !isWhole ? "bar" : asked;
  return { type: "chart", kind, title: text(raw.title), unit: text(raw.unit), points };
}

function card(raw: Raw): Component | undefined {
  const title = text(raw.title);
  if (!title) return undefined;
  const facts = entries(raw.facts, (fact) => {
    const label = text(fact.label);
    const value = text(fact.value);
    return label && value !== undefined ? { label, value } : undefined;
  });
  return { type: "card", title, text: text(raw.text), facts };
}

function checklist(raw: Raw): Component | undefined {
  const items = list(
    raw.items,
    (entry) => {
      const source = isRecord(entry) ? entry : { text: entry };
      const words = text(source.text);
      return words ? { text: words, done: flag(source.done) } : undefined;
    },
    LIMITS.items,
  );
  return items.length ? { type: "checklist", title: text(raw.title), items } : undefined;
}

function timeline(raw: Raw): Component | undefined {
  const items = entries(raw.items, (entry) => {
    const title = text(entry.title);
    if (!title) return undefined;
    return { time: text(entry.time) ?? "", title, note: text(entry.note) };
  });
  return items.length ? { type: "timeline", title: text(raw.title), items } : undefined;
}

function choices(raw: Raw): Component | undefined {
  const offered = options(raw.options);
  if (!offered.length) return undefined;
  return { type: "choices", prompt: text(raw.prompt), options: offered };
}

const KINDS = ["text", "number", "select", "date", "toggle", "range"] as const;

function field(raw: Raw): Field | undefined {
  const id = text(raw.id) ?? text(raw.label);
  const label = text(raw.label) ?? id;
  if (!id || !label) return undefined;
  const offered = options(raw.options);
  let kind: FieldKind = word(raw.kind, KINDS) ?? "text";
  if (kind === "select" && !offered.length) kind = "text";
  const min = number(raw.min);
  const max = number(raw.max);
  const isOrdered = min === undefined || max === undefined || min < max;
  return {
    id,
    label,
    kind,
    options: offered,
    min: isOrdered ? min : undefined,
    max: isOrdered ? max : undefined,
    value: text(raw.value),
  };
}

function form(raw: Raw): Component | undefined {
  const seen = new Set<string>();
  const fields = entries(raw.fields, field).filter(({ id }) => !seen.has(id) && seen.add(id));
  if (!fields.length) return undefined;
  return { type: "form", title: text(raw.title), fields, submit: text(raw.submit) };
}

function timer(raw: Raw): Component | undefined {
  const seconds = Math.round(number(raw.seconds) ?? 0);
  if (seconds <= 0 || seconds > MAX_SECONDS) return undefined;
  return { type: "timer", title: text(raw.title), seconds };
}

const READERS: Record<Component["type"], (raw: Raw) => Component | undefined> = {
  stats: (raw) => {
    const items = entries(raw.items, stat);
    return items.length ? { type: "stats", items } : undefined;
  },
  table,
  chart,
  card,
  checklist,
  timeline,
  choices,
  form,
  timer,
  ...more,
};

/** One line of a `ui` block, or `undefined` when it is not a whole component. */
export function readComponent(line: string): Component | undefined {
  let raw: unknown;
  try {
    // Small models like to end a line with a comma.
    raw = JSON.parse(line.trim().replace(/,$/, ""));
  } catch {
    return undefined;
  }
  if (!isRecord(raw) || typeof raw.type !== "string") return undefined;
  if (!Object.hasOwn(READERS, raw.type)) return undefined;
  return READERS[raw.type as Component["type"]](raw);
}
