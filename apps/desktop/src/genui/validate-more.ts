// Readers of the components for looking, planning and learning. Each name is
// a component type.
import { flag, LIMITS, list, entries, number, options, type Raw, text, word } from "./read";
import type { Component, Day, Found, Goal, Leg, Mark, Offer, Photo, Question, Step } from "./types";

type Read = Component | undefined;

const MAX_PHOTOS = 24;
const MAX_OFFERS = 6;
const MAX_POINTS = 5;
const MAX_DAYS = 14;
const MAX_DRAFT = 8_000;
const MAX_STEP_SECONDS = 24 * 60 * 60;
/** Hotter or colder than anywhere; keeps the bars drawable. */
const MAX_DEGREES = 150;

const items = <T>(raw: Raw, read: (entry: Raw) => T | undefined, max: number = LIMITS.items) =>
  entries(raw.items, read).slice(0, max);

export function photos(raw: Raw): Read {
  const found = items<Photo>(
    raw,
    (entry) => {
      const src = text(entry.src);
      return src ? { src, caption: text(entry.caption) } : undefined;
    },
    MAX_PHOTOS,
  );
  const known = new Set<string>();
  const once = found.filter(({ src }) => !known.has(src) && known.add(src));
  if (!once.length) return undefined;
  const layout = word(raw.layout, ["stack", "grid"]) ?? (once.length > 2 ? "stack" : "grid");
  return { type: "photos", title: text(raw.title), layout, items: once };
}

export function compare(raw: Raw): Read {
  const found = items<Offer>(
    raw,
    (entry) => {
      const name = text(entry.name) ?? text(entry.title);
      if (!name) return undefined;
      return {
        name,
        price: text(entry.price),
        text: text(entry.text),
        src: text(entry.src),
        good: options(entry.good).slice(0, MAX_POINTS),
        bad: options(entry.bad).slice(0, MAX_POINTS),
        pick: flag(entry.pick),
      };
    },
    MAX_OFFERS,
  );
  return found.length ? { type: "compare", title: text(raw.title), items: found } : undefined;
}

const MAX_ADDRESS = 2_048;

/** Only addresses a browser may open. One that is too long is left out: cut
    short, it would lead somewhere else. */
function address(value: unknown): string | undefined {
  const given = typeof value === "string" ? value.trim() : "";
  if (given.length > MAX_ADDRESS || !URL.canParse(given)) return undefined;
  const { protocol, href } = new URL(given);
  return protocol === "https:" || protocol === "http:" ? href : undefined;
}

export function results(raw: Raw): Read {
  const found = items<Found>(raw, (entry) => {
    const url = address(entry.url);
    const title = text(entry.title) ?? text(url);
    if (!title) return undefined;
    const [source, date] = [text(entry.source), text(entry.date)];
    return { title, url, source, date, text: text(entry.text), src: text(entry.src) };
  });
  return found.length ? { type: "results", title: text(raw.title), items: found } : undefined;
}

export function steps(raw: Raw): Read {
  const found = items<Step>(raw, (entry) => {
    const title = text(entry.title) ?? text(entry.text);
    if (!title) return undefined;
    const seconds = Math.round(number(entry.seconds) ?? 0);
    return {
      title,
      text: text(entry.title) ? text(entry.text) : undefined,
      seconds: seconds > 0 && seconds <= MAX_STEP_SECONDS ? seconds : undefined,
    };
  });
  return found.length ? { type: "steps", title: text(raw.title), items: found } : undefined;
}

export function draft(raw: Raw): Read {
  // Longer than other texts, and its lines matter.
  const body = typeof raw.text === "string" ? raw.text.trim().slice(0, MAX_DRAFT) : "";
  if (!body) return undefined;
  const [to, subject] = [text(raw.to), text(raw.subject)];
  return { type: "draft", to, subject, text: body, options: options(raw.options).slice(0, 4) };
}

const SKIES = ["sun", "partly", "cloud", "rain", "storm", "snow", "fog"] as const;

const degrees = (value: unknown) => {
  const found = number(value);
  return found !== undefined && Math.abs(found) <= MAX_DEGREES ? found : undefined;
};

export function weather(raw: Raw): Read {
  const days = entries<Day>(raw.days, (entry) => {
    const label = text(entry.label);
    const [low, high] = [degrees(entry.low), degrees(entry.high)];
    if (!label || low === undefined || high === undefined) return undefined;
    const rain = number(entry.rain);
    return {
      label,
      low: Math.min(low, high),
      high: Math.max(low, high),
      sky: word(entry.sky, SKIES) ?? "cloud",
      rain: rain !== undefined && rain >= 0 && rain <= 100 ? Math.round(rain) : undefined,
    };
  }).slice(0, MAX_DAYS);
  const now = degrees(raw.now);
  if (now === undefined && !days.length) return undefined;
  const sky = word(raw.sky, SKIES) ?? days[0]?.sky ?? "cloud";
  return { type: "weather", place: text(raw.place), now, sky, text: text(raw.text), days };
}

export function progress(raw: Raw): Read {
  const found = items<Goal>(raw, (entry) => {
    const label = text(entry.label);
    const value = number(entry.value);
    const max = number(entry.max) ?? 100;
    if (!label || value === undefined || value < 0 || max <= 0) return undefined;
    const unit = text(entry.unit) ?? (entry.max === undefined ? "%" : undefined);
    return { label, value, max, unit };
  });
  return found.length ? { type: "progress", title: text(raw.title), items: found } : undefined;
}

const MODES = ["walk", "train", "bus", "flight", "car", "boat", "bike"] as const;

const clock = (value: unknown) => {
  const found = /^(\d{1,2}):(\d{2})$/.exec(text(value) ?? "");
  const [hours, minutes] = [Number(found?.[1]), Number(found?.[2])];
  if (!found || hours > 23 || minutes > 59) return undefined;
  return `${String(hours).padStart(2, "0")}:${found[2]}`;
};

export function route(raw: Raw): Read {
  const legs = entries<Leg>(raw.legs, (entry) => {
    const [from, to] = [text(entry.from), text(entry.to)];
    if (!from || !to) return undefined;
    return {
      mode: word(entry.mode, MODES) ?? "train",
      name: text(entry.name),
      from,
      to,
      start: clock(entry.start),
      end: clock(entry.end),
      duration: text(entry.duration),
      note: text(entry.note),
    };
  });
  return legs.length ? { type: "route", title: text(raw.title), legs } : undefined;
}

/** `undefined` for a day that is on no calendar, such as February 30. */
const date = (value: unknown) => {
  const written = text(value) ?? "";
  if (!/^\d{4}-\d{2}-\d{2}$/.test(written)) return undefined;
  const day = new Date(`${written}T00:00:00Z`);
  return !Number.isNaN(day.getTime()) && day.toISOString().startsWith(written) ? written : undefined;
};

export function calendar(raw: Raw): Read {
  const days = entries<Mark>(raw.days, (entry) => {
    const start = date(entry.date);
    const label = text(entry.label);
    if (!start || !label) return undefined;
    const end = date(entry.end);
    return { date: start, end: end && end > start ? end : start, label };
  });
  const asked = date(`${text(raw.month) ?? ""}-01`)?.slice(0, 7);
  const month = asked ?? days[0]?.date.slice(0, 7);
  if (!month) return undefined;
  return { type: "calendar", title: text(raw.title), month, days, pick: flag(raw.pick) };
}

export function quiz(raw: Raw): Read {
  const found = items<Question>(raw, (entry) => {
    const prompt = text(entry.prompt);
    const offered = options(entry.options);
    const answer = text(entry.answer);
    // A question without its answer among the options cannot be won.
    if (!prompt || !answer || offered.length < 2 || !offered.includes(answer)) return undefined;
    return { prompt, options: offered, answer, why: text(entry.why) };
  });
  return found.length ? { type: "quiz", title: text(raw.title), items: found } : undefined;
}

export function colors(raw: Raw): Read {
  const found = list(
    raw.items,
    (entry) => {
      const source = typeof entry === "string" ? { hex: entry } : (entry as Raw | null);
      const hex = text(source?.hex)?.replace(/^#?/, "#").toLowerCase();
      if (!hex || !/^#([0-9a-f]{3}|[0-9a-f]{6})$/.test(hex)) return undefined;
      const full = hex.length === 4 ? hex.replace(/[0-9a-f]/g, "$&$&") : hex;
      return { hex: full, name: text((source as Raw).name) };
    },
    12,
  );
  return found.length ? { type: "colors", title: text(raw.title), items: found } : undefined;
}
