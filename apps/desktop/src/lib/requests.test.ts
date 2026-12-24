import { expect, test } from "vitest";
import type { TraceStep } from "../protocol/TraceStep";
import type { JsonValue } from "../protocol/serde_json/JsonValue";
import { lastRequest } from "./requests";

const called = (seq: number, body: JsonValue): TraceStep => ({
  turn_id: "t",
  seq,
  elapsed_ms: 0,
  detail: { kind: "model_called", slot: "s", model: "m", endpoint: "e", body },
});

test("a request is put together from those before it", () => {
  const steps = [
    called(0, { model: "m", messages: ["a", "b", "c"], tools: ["t"] }),
    called(1, {
      model: "m",
      messages: [{ as_before: 1 }, "B", { as_before: 1 }, "d"],
      tools: [{ as_before: 1 }],
    }),
    called(2, { model: "m", messages: [{ as_before: 4 }, "e"] }),
  ];
  expect(lastRequest(steps)).toEqual({ model: "m", messages: ["a", "B", "c", "d", "e"] });
  expect(lastRequest(steps.slice(0, 1))).toEqual({
    model: "m",
    messages: ["a", "b", "c"],
    tools: ["t"],
  });
  expect(lastRequest([])).toBeUndefined();
});
