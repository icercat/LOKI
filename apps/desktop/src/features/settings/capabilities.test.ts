import { expect, it } from "vitest";
import { maySee, modelLabel, type Lookup } from "./useModels";

it("never infers video from vision or drops an unknown model", () => {
  const lookup: Lookup = { state: "found", models: ["eyes","chat","unknown"], info: {
    eyes: { capabilities:["vision","tools","thinking"], vram: 2**32, loaded_context: 8192 },
    chat: { capabilities:["completion"], vram: null },
  } };
  expect(modelLabel(lookup,"eyes")).toContain("看圖 · 工具 · 思考");
  expect(modelLabel(lookup,"eyes")).toContain("4.0 GiB");
  expect(modelLabel(lookup,"eyes")).toContain("上下文 8,192");
  expect(modelLabel(lookup,"chat")).not.toContain("上下文");
  expect(modelLabel(lookup,"eyes")).not.toContain("影片");
  expect(maySee(lookup,"chat")).toBe(false);
  expect(maySee(lookup,"unknown")).toBe(true);
});

it("labels measured results, separates reported claims, and never treats a failed video probe as proof", () => {
  const lookup: Lookup = { state: "found", models: ["sample", "missing"], info: {
    sample: { capabilities: ["completion", "video", "thinking"], vram: null },
    missing: { capabilities: [], vram: null, error: 500 },
  }, measured: new Map([["sample", {
    verified: ["vision", "tools"], issues: { video: "未通過驗證" }, elapsed_ms: 25,
  }]]) };
  const label = modelLabel(lookup, "sample");
  expect(label).toContain("實測 看圖 · 工具");
  expect(label).toContain("宣告 對話 · 思考");
  expect(label).toContain("未確認 影片");
  expect(modelLabel(lookup, "missing")).toContain("讀取失敗 HTTP 500");
  expect(modelLabel(lookup, "other")).toContain("未實測");
  expect(maySee(lookup, "sample")).toBe(true);
});
