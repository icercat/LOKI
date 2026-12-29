import { expect, it } from "vitest";
import { expressionOf, poseFor } from "./companion";

it("chooses a supported action and goes quiet for a missing one", () => {
  expect(expressionOf("嘿嘿，這局換我了")).toBe("mischievous");
  expect(poseFor({ happy: {}, idle: {} }, "mischievous")).toBe("happy");
  expect(poseFor({ idle: {} }, "worried")).toBe("idle");
  expect(poseFor({ idle: {} }, "__proto__")).toBe("idle");
});

it("uses the tool pose and falls back in order for older or minimal themes", () => {
  const old = { idle: {}, thinking: {}, working: {} };
  expect(poseFor({ ...old, tool: {} }, "tool")).toBe("tool");
  expect(poseFor(old, "tool")).toBe("working");
  expect(poseFor({ ...old, tool: undefined, working: undefined }, "tool")).toBe("thinking");
  expect(poseFor({ idle: {} }, "tool")).toBe("idle");
});
