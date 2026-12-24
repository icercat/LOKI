import { describe, expect, it } from "vitest";
import { readComponent } from "./validate";

const read = (value: object) => readComponent(JSON.stringify(value));

describe("reading the parts for looking, planning and learning", () => {
  it("keeps each photo once, and piles up three or more", () => {
    const items = [{ src: "web:1" }, { src: "web:1" }, { src: "web:2", caption: "山" }, { src: "web:3" }, {}];
    expect(read({ type: "photos", items })).toEqual({
      type: "photos",
      title: undefined,
      layout: "stack",
      items: [
        { src: "web:1", caption: undefined },
        { src: "web:2", caption: "山" },
        { src: "web:3", caption: undefined },
      ],
    });
    expect(read({ type: "photos", items: [{ src: "web:1" }] })).toMatchObject({ layout: "grid" });
    expect(read({ type: "photos", layout: "grid", items })).toMatchObject({ layout: "grid" });
    expect(read({ type: "photos", items: [] })).toBeUndefined();
  });

  it("turns shares that make no whole into bars", () => {
    const points = [{ label: "a", value: 3 }, { label: "b", value: -1 }];
    expect(read({ type: "chart", kind: "share", points })).toMatchObject({ kind: "bar" });
    expect(read({ type: "chart", kind: "share", points: points.slice(0, 1) })).toMatchObject({ kind: "share" });
  });

  it("puts low before high, and leaves out weather nobody could have", () => {
    const days = [
      { label: "一", low: 20, high: "12", sky: "Rain", rain: 80 },
      { label: "二", low: 5, high: 9000 },
      { label: "三", low: 1, high: 2, sky: "明天", rain: 900 },
    ];
    expect(read({ type: "weather", days })).toMatchObject({
      sky: "rain",
      days: [
        { label: "一", low: 12, high: 20, sky: "rain", rain: 80 },
        { label: "三", sky: "cloud", rain: undefined },
      ],
    });
    expect(read({ type: "weather", place: "京都" })).toBeUndefined();
  });

  it("takes only days that exist", () => {
    const days = [
      { date: "2027-02-30", label: "沒有這天" },
      { date: "2027-03-26", end: "2027-03-20", label: "倒過來" },
      { date: "2027-03-12", end: "2027-03-14", label: "爸媽" },
    ];
    expect(read({ type: "calendar", days })).toMatchObject({
      month: "2027-03",
      pick: false,
      days: [
        { date: "2027-03-26", end: "2027-03-26" },
        { date: "2027-03-12", end: "2027-03-14" },
      ],
    });
    expect(read({ type: "calendar", month: "2027-13" })).toBeUndefined();
  });

  it("drops a question whose answer is not offered", () => {
    const items = [
      { prompt: "一", options: ["對", "錯"], answer: "也許" },
      { prompt: "二", options: ["對", "錯"], answer: "對" },
    ];
    expect(read({ type: "quiz", items })).toMatchObject({ items: [{ prompt: "二" }] });
  });

  it("lets no colour through that is more than a colour", () => {
    const items = ["#ABC", { hex: "f2b84b", name: "燈籠" }, "url(https://x.example)", null, "#12345", {}];
    expect(read({ type: "colors", items })).toMatchObject({
      items: [{ hex: "#aabbcc" }, { hex: "#f2b84b", name: "燈籠" }],
    });
  });

  it("reads clock times and leaves out the rest", () => {
    const legs = [{ mode: "Train", from: "A", to: "B", start: "7:40", end: "25:00" }, { from: "A" }];
    expect(read({ type: "route", legs })).toMatchObject({
      legs: [{ mode: "train", start: "07:40", end: undefined }],
    });
  });

  it("takes percent when a goal names no whole", () => {
    const items = [{ label: "甲", value: 45 }, { label: "乙", value: 3, max: 0 }, { label: "丙", value: 14, max: 24, unit: "本" }];
    expect(read({ type: "progress", items })).toMatchObject({
      items: [{ max: 100, unit: "%" }, { max: 24, unit: "本" }],
    });
  });

  it("keeps the lines of a draft", () => {
    expect(read({ type: "draft", text: "您好：\n\n謝謝。" })).toMatchObject({ text: "您好：\n\n謝謝。" });
    expect(read({ type: "draft", text: "  " })).toBeUndefined();
  });
});
