// Everything here comes from a model that reads untrusted pages: each field is
// checked by hand, sizes are capped, and only plain strings and numbers pass.
import type { Cell, Component, Field, FieldKind, Point, Stat, Trend } from "./types";

export const LIMITS = { items: 50, columns: 8, text: 500, components: 12 } as const;

const MAX_SECONDS = 24 * 60 * 60;
const MAX_NUMBER = 1e15;
/** Longer than any number worth reading; keeps the pattern below fast. */
const MAX_DIGITS = 40;

type Raw = Record<string, unknown>;

const isRecord = (value: unknown): value is Raw =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** A string, or a number or boolean written where a string belongs. */
function text(value: unknown): string | undefined {
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  if (typeof value === "boolean") return String(value);
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  if (!trimmed) return undefined;
  return trimmed.length > LIMITS.text ? `${trimmed.slice(0, LIMITS.text - 1)}…` : trimmed;
}

/** A number, or one written as a string such as "1,234" or "12.5%". */
function number(value: unknown): number | undefined {
  const parsed =
    typeof value === "number"
      ? value
      : typeof value === "string" && value.length <= MAX_DIGITS && /^\s*[-+]?[\d,]*\.?\d+\s*%?\s*$/.test(value)
        ? Number(value.replace(/[,%\s]/g, ""))
        : Number.NaN;
  return Number.isFinite(parsed) && Math.abs(parsed) <= MAX_NUMBER ? parsed : undefined;
}

const flag = (value: unknown) => value === true || value === "true" || value === 1;

/** The entries of a list that survive `read`, up to the cap. */
function list<T>(value: unknown, read: (entry: unknown) => T | undefined, max: number): T[] {
  if (!Array.isArray(value)) return [];
  return value
    .slice(0, max)
    .map(read)
    .filter((entry): entry is T => entry !== undefined);
}

const entries = <T>(value: unknown, read: (entry: Raw) => T | undefined): T[] =>
  list(value, (entry) => (isRecord(entry) ? read(entry) : undefined), LIMITS.items);

const TRENDS: readonly string[] = ["up", "down", "flat"];

function stat(raw: Raw): Stat | undefined {
  const label = text(raw.label);
  const value = text(raw.value);
  if (!label || value === undefined) return undefined;
  const trend = TRENDS.includes(raw.trend as string) ? (raw.trend as Trend) : undefined;
  return { label, value, change: text(raw.change), trend };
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
  const kind = raw.kind === "line" ? "line" : "bar";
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

const options = (value: unknown) => [...new Set(list(value, text, LIMITS.items))];

function choices(raw: Raw): Component | undefined {
  const offered = options(raw.options);
  if (!offered.length) return undefined;
  return { type: "choices", prompt: text(raw.prompt), options: offered };
}

const KINDS: readonly string[] = ["text", "number", "select", "date", "toggle", "range"];

function field(raw: Raw): Field | undefined {
  const id = text(raw.id) ?? text(raw.label);
  const label = text(raw.label) ?? id;
  if (!id || !label) return undefined;
  const offered = options(raw.options);
  let kind = (KINDS.includes(raw.kind as string) ? raw.kind : "text") as FieldKind;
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
