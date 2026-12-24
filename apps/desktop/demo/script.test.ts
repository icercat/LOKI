import { expect, test } from "vitest";
import { readComponent } from "../src/genui/validate";
import { fill, LINES, minutesIn } from "./script";

test.each([
  ["計時五分鐘", 5],
  ["陪我專心 25 分鐘", 25],
  ["十分鐘", 10],
  ["十五分", 15],
  ["二十五分鐘", 25],
  ["四十分鐘", 40],
  ["番茄鐘", 25],
])("%s", (text, minutes) => expect(minutesIn(text)).toBe(minutes));

test("every component in the script can be shown", () => {
  const written = LINES.flatMap(({ reply }) => fill(reply, "25 分鐘").split("\n")).filter((line) =>
    line.startsWith("{"),
  );
  expect(written.length).toBeGreaterThan(20);
  expect(written.filter((line) => !readComponent(line))).toEqual([]);
  const kinds = new Set(written.map((line) => readComponent(line)?.type));
  // Only the plain card has no scene of its own.
  expect(kinds.size).toBe(19);
});

test.each([
  ["幫我搜尋京都的文章", "results"],
  ["天數：4\n出發日：2027-03-26\n步調：剛好\n幫我找餐廳：是", "timeline"],
])("%s", (asked, type) =>
  expect(LINES.find(({ match }) => match.test(asked))?.reply).toContain(`"type":"${type}"`),
);
