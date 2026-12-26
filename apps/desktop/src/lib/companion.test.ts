import { expect, it } from "vitest";
import { expressionOf, poseFor } from "./companion";

it("chooses a supported action and goes quiet for a missing one", () => {
  expect(expressionOf("嘿嘿，這局換我了")).toBe("mischievous");
  expect(poseFor({ happy: {}, idle: {} }, "mischievous")).toBe("happy");
  expect(poseFor({ idle: {} }, "worried")).toBe("idle");
  expect(poseFor({ idle: {} }, "__proto__")).toBe("idle");
});
