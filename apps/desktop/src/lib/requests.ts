import type { TraceStep } from "../protocol/TraceStep";
import type { JsonValue } from "../protocol/serde_json/JsonValue";

type Fields = { [key: string]: JsonValue | undefined };

const isFields = (value: JsonValue | undefined): value is Fields =>
  typeof value === "object" && value !== null && !Array.isArray(value);

function restored(before: JsonValue | undefined, entries: JsonValue[]): JsonValue[] {
  const old = Array.isArray(before) ? before : [];
  return entries.reduce<JsonValue[]>((list, entry) => {
    const same = isFields(entry) && Object.keys(entry).length === 1 ? entry.as_before : undefined;
    return typeof same === "number"
      ? [...list, ...old.slice(list.length, list.length + same)]
      : [...list, entry];
  }, []);
}

/** The last request of a turn, whole. The host records only what differs from the one before. */
export function lastRequest(steps: readonly TraceStep[]): JsonValue | undefined {
  return steps.reduce<JsonValue | undefined>((before, { detail }) => {
    if (detail.kind !== "model_called") return before;
    const { body } = detail;
    if (!isFields(body)) return body;
    const old: Fields = isFields(before) ? before : {};
    return Object.fromEntries(
      Object.entries(body).map(([name, value]) => [
        name,
        Array.isArray(value) ? restored(old[name], value) : value,
      ]),
    );
  }, undefined);
}
