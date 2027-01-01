import { afterEach, expect, it } from "vitest";
import { FORMS, readShapeOptions, selectForm, setShapeOptions, shapeFor } from "./shapeShift";

const key = "loki.shape-options.v1";
afterEach(() => localStorage.removeItem(key));

it("defaults to the frost rabbit for teasing and accepts only enabled, known forms", () => {
  expect(selectForm("fox", "a", readShapeOptions(null))).toBe("rabbit");
  expect(readShapeOptions("bad")).toEqual(readShapeOptions(null));
  expect(readShapeOptions('{"enabled":["owl","owl","bad"],"taunt":"bad"}'))
    .toEqual({ enabled: ["owl"], taunt: null });
  for (const form of FORMS) {
    expect(selectForm("fox", "t", { taunt: form, enabled: [form] })).toBe(form);
  }
});

it("keeps support, spectating and teasing separate even when no forms remain", () => {
  const options = { enabled: ["owl", "dragon", "rabbit"], taunt: null } as const;
  expect(selectForm("peek", "a", options)).toBe("owl");
  expect(selectForm("ball", "b", options)).toBe("dragon");
  expect(selectForm("fox", "c", options)).toBe("rabbit");
  for (const stance of ["ball", "peek", "fox"] as const) {
    expect(selectForm(stance, "d", { enabled: [], taunt: "owl" })).toBeNull();
  }
  const rotating = { enabled: FORMS, taunt: null };
  expect(selectForm("peek", "a", rotating)).not.toBe(selectForm("peek", "b", rotating));
});

it("clears the chosen taunt when disabling it and preserves intentionally empty choices", () => {
  setShapeOptions({ enabled: ["fox"], taunt: "rabbit" });
  expect(readShapeOptions(localStorage.getItem(key))).toEqual({ enabled: ["fox"], taunt: null });
  setShapeOptions({ enabled: [], taunt: null });
  expect(readShapeOptions(localStorage.getItem(key)).enabled).toEqual([]);
});

it("recognizes an invited tease and still backs off for refusal or serious requests", () => {
  expect(shapeFor("來，嘲諷我啊", "這可是你說的。")).toBe("fox");
  expect(shapeFor("吐槽我一下", "那我就吐槽你這局。")).toBe("fox");
  expect(shapeFor("別嘲諷我", "這可是你說的。")).toBeNull();
  expect(shapeFor("笑死，別鬧了", "破綻。")).toBeNull();
  expect(shapeFor("來嘴我", "我先確認一下。")).toBeNull();
});
