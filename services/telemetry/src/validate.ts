// What a report may look like. Everything else is refused, so that no version
// of the app, and nobody else, can store text here.

/** Anything longer than the fullest report is not one. */
export const MOST_BYTES = 4096;
const MOST = 100_000;
const DAY_MS = 86_400_000;
/** A computer that was off sends its last day late. */
const OLDEST_DAYS = 90;

const TOOK = ["under_500ms", "under_1s", "under_2s", "under_5s", "under_15s", "under_60s", "over_60s"];
const FEATURES = [
  "chat",
  "voice",
  "hearing",
  "quick_window",
  "tools",
  "watch",
  "dream",
  "themes",
  "pet_drawing",
];
const OUTCOMES = ["ok", "network", "damaged", "disk_full", "other"];
const CODES = [
  "unreachable",
  "unauthorized",
  "rate_limited",
  "timed_out",
  "unpaid",
  "rejected",
  "tools_unsupported",
  "invalid_response",
  "interrupted",
  "message_too_long",
  "context_failed",
  "host_stopped",
  "host_failed",
  "speech_failed",
  "hearing_failed",
];

type Tally = Record<string, number>;

export interface Report {
  format: 1;
  id: string;
  day: string;
  about: {
    version: string;
    os: string;
    arch: string;
    graphics: { name: string; memory_gb: number } | null;
    model: string;
    voice: string;
    hearing: string;
  };
  counts: {
    features: Tally;
    first_token: Tally;
    reply: Tally;
    speech: Tally;
    installs: Tally;
    errors: Tally;
    onboarding: number | null;
  };
}

type Check = (value: unknown) => boolean;

const matches =
  (pattern: RegExp): Check =>
  (value) =>
    typeof value === "string" && pattern.test(value);
const oneOf =
  (...known: string[]): Check =>
  (value) =>
    typeof value === "string" && known.includes(value);
const upTo =
  (most: number, least = 0): Check =>
  (value) =>
    Number.isInteger(value) && (value as number) >= least && (value as number) <= most;
const orNull =
  (check: Check): Check =>
  (value) =>
    value === null || check(value);

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** Every field is there and there is no other one. */
const shape =
  (fields: Record<string, Check>): Check =>
  (value) =>
    isRecord(value) &&
    Object.keys(value).length === Object.keys(fields).length &&
    Object.entries(fields).every(([name, check]) => Object.hasOwn(value, name) && check(value[name]));
const tally =
  (known: string[]): Check =>
  (value) =>
    isRecord(value) &&
    Object.entries(value).every(([name, count]) => known.includes(name) && upTo(MOST, 1)(count));

const day =
  (now: number): Check =>
  (value) => {
    if (typeof value !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
    const at = Date.parse(`${value}T00:00:00Z`);
    // Days such as February 30 are moved on or refused, depending on the engine.
    if (Number.isNaN(at) || new Date(at).toISOString().slice(0, 10) !== value) return false;
    return at <= now + DAY_MS && at >= now - OLDEST_DAYS * DAY_MS;
  };

const SOUND = oneOf("off", "built_in", "codex", "other");
const report = (now: number): Check =>
  shape({
    format: (value) => value === 1,
    id: matches(/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/),
    day: day(now),
    about: shape({
      version: matches(/^\d{1,4}\.\d{1,4}\.\d{1,4}$/),
      os: oneOf("windows", "macos", "linux"),
      arch: oneOf("x86_64", "aarch64"),
      graphics: orNull(
        shape({ name: matches(/^[A-Za-z0-9 \-_.()/]{0,64}$/), memory_gb: upTo(4096) }),
      ),
      model: oneOf("scripted", "codex", "ollama", "other"),
      voice: SOUND,
      hearing: SOUND,
    }),
    counts: shape({
      features: tally(FEATURES),
      first_token: tally(TOOK),
      reply: tally(TOOK),
      speech: tally(TOOK),
      installs: tally(OUTCOMES),
      errors: tally(CODES),
      onboarding: orNull(upTo(9)),
    }),
  });

/** The report in a request's body, or `null` when it is not one. */
export function parseReport(text: string, now = Date.now()): Report | null {
  try {
    const value: unknown = JSON.parse(text);
    return report(now)(value) ? (value as Report) : null;
  } catch {
    return null;
  }
}
