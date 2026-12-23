import { expect, test } from "vitest";
import { minutesIn } from "./script";

test.each([
  ["計時五分鐘", 5],
  ["陪我專心 25 分鐘", 25],
  ["十分鐘", 10],
  ["十五分", 15],
  ["二十五分鐘", 25],
  ["四十分鐘", 40],
  ["番茄鐘", 25],
])("%s", (text, minutes) => expect(minutesIn(text)).toBe(minutes));
