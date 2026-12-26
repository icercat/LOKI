import { expect, it } from "vitest";
import { speechCues } from "./narration";

it("keeps the same caption across Japanese pauses", () => {
  const display = "嘿嘿，被我抓到了！";
  expect(speechCues([display], [{ display, japanese: "ふふっ。見つけた！" }])).toEqual([
    { caption: display, speech: "ふふっ。" },
    { caption: display, speech: "見つけた！" },
  ]);
});

it("rejects stale and incomplete scripts before speaking their first line", () => {
  const text = ["等等。", "你又來了。"];
  const first = { display: "等等。", japanese: "待って。" };
  const original = text.map(caption => ({ caption, speech: caption }));
  expect(speechCues(text, [first])).toEqual(original);
  expect(speechCues(text, [first, { display: "好。", japanese: "うん。" }])).toEqual(original);
});

it("falls back to the display line for silence and excludes code and links from speech", () => {
  const display = "好了！";
  for (const japanese of ["  ", "```js\nfoo()\n```", "https://example.org"]) {
    expect(speechCues([display], [{ display, japanese }])).toEqual([{ caption: display, speech: display }]);
  }
});
