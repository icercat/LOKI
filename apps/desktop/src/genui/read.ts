// Everything here comes from a model that reads untrusted pages: each field is
// checked by hand, sizes are capped, and only plain strings and numbers pass.
export const LIMITS = { items: 50, columns: 8, text: 500, components: 12 } as const;

const MAX_NUMBER = 1e15;
/** Longer than any number worth reading; keeps the pattern below fast. */
const MAX_DIGITS = 40;

export type Raw = Record<string, unknown>;

export const isRecord = (value: unknown): value is Raw =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** A string, or a number or boolean written where a string belongs. */
export function text(value: unknown): string | undefined {
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  if (typeof value === "boolean") return String(value);
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  if (!trimmed) return undefined;
  return trimmed.length > LIMITS.text ? `${trimmed.slice(0, LIMITS.text - 1)}…` : trimmed;
}

/** A number, or one written as a string such as "1,234" or "12.5%". */
export function number(value: unknown): number | undefined {
  const parsed =
    typeof value === "number"
      ? value
      : typeof value === "string" && value.length <= MAX_DIGITS && /^\s*[-+]?[\d,]*\.?\d+\s*%?\s*$/.test(value)
        ? Number(value.replace(/[,%\s]/g, ""))
        : Number.NaN;
  return Number.isFinite(parsed) && Math.abs(parsed) <= MAX_NUMBER ? parsed : undefined;
}

export const flag = (value: unknown) => value === true || value === "true" || value === 1;

/** The entries of a list that survive `read`, up to the cap. */
export function list<T>(value: unknown, read: (entry: unknown) => T | undefined, max: number): T[] {
  if (!Array.isArray(value)) return [];
  return value
    .slice(0, max)
    .map(read)
    .filter((entry): entry is T => entry !== undefined);
}

export const entries = <T>(value: unknown, read: (entry: Raw) => T | undefined): T[] =>
  list(value, (entry) => (isRecord(entry) ? read(entry) : undefined), LIMITS.items);

/** One of a few words, however the model spells their case. */
export function word<T extends string>(value: unknown, known: readonly T[]): T | undefined {
  const spelled = typeof value === "string" ? value.trim().toLowerCase() : "";
  return known.find((each) => each === spelled);
}

export const options = (value: unknown) => [...new Set(list(value, text, LIMITS.items))];
