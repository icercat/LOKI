import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import type { TraceStep } from "../../protocol/TraceStep";
import { Record } from "./Record";

const called = (body: unknown) =>
  [
    { turn_id: "t", seq: 0, elapsed_ms: 0, detail: { kind: "model_called", model: "m", endpoint: "x", body } },
  ] as unknown as TraceStep[];

it("keeps long instructions out of the line with the settings", () => {
  const long = "你是 Loki。".repeat(200);
  const { container } = render(
    <Record steps={called({ model: "m", system: long, messages: [{ role: "user", content: [{ type: "text", text: "嗨" }] }] })} />,
  );
  expect(container.querySelector(".record-settings")?.textContent).toBe("model m");
  expect(screen.queryByText(long)).not.toBeNull();
  expect(screen.queryByText("嗨")).not.toBeNull();
});
