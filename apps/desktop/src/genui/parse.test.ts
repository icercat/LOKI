import { describe, expect, it } from "vitest";
import { plainText, splitReply } from "./parse";
import type { Component, Part } from "./types";
import { LIMITS } from "./validate";

const block = (...lines: string[]) => ["```ui", ...lines, "```", ""].join("\n");
const line = (value: object) => JSON.stringify(value);
const componentsOf = (parts: Part[]): Component[] =>
  parts.flatMap((part) => (part.kind === "ui" ? part.components : []));
const read = (value: object) => componentsOf(splitReply(block(line(value))))[0];

const choices = line({ type: "choices", options: ["好"] });

describe("splitting a reply", () => {
  it("keeps prose and components in order", () => {
    const parts = splitReply(`先看這個\n${block(choices)}然後呢`);
    expect(parts.map(({ kind }) => kind)).toEqual(["text", "ui", "text"]);
  });

  it("leaves other code blocks alone, even one that shows a ui block", () => {
    const reply = `\`\`\`\`md\n${block(choices)}\`\`\`\`\n`;
    expect(splitReply(reply)).toEqual([{ kind: "text", text: reply }]);
  });

  it("never shows half a line while the reply arrives", () => {
    const whole = `好\n${block(choices, line({ type: "timer", seconds: 60 }))}`;
    let count = 0;
    for (let end = 0; end <= whole.length; end += 1) {
      const parts = splitReply(whole.slice(0, end));
      const text = parts.map((part) => (part.kind === "text" ? part.text : "")).join("");
      expect(text).not.toMatch(/[{`]/);
      // What has appeared stays.
      expect(componentsOf(parts).length).toBeGreaterThanOrEqual(count);
      count = componentsOf(parts).length;
    }
    expect(count).toBe(2);
  });

  it("marks a block that is still open", () => {
    expect(splitReply(`\`\`\`ui\n${choices}\n{"type":"ta`)).toMatchObject([
      { kind: "ui", isOpen: true, components: [{ type: "choices" }] },
    ]);
  });

  it("skips a bad line and keeps the rest", () => {
    const parts = splitReply(block("not json", '{"type":"nope"}', '{"type":"toString"}', choices));
    expect(componentsOf(parts).map(({ type }) => type)).toEqual(["choices"]);
  });

  it("takes no more components than the cap, across blocks", () => {
    const many = Array.from({ length: LIMITS.components }, () => choices);
    expect(componentsOf(splitReply(block(...many) + block(choices)))).toHaveLength(12);
  });
});

describe("reading a component", () => {
  it("accepts numbers written as strings, and strings as numbers", () => {
    expect(
      read({ type: "chart", kind: "bar", points: [{ label: 1, value: "1,200" }] }),
    ).toMatchObject({ points: [{ label: "1", value: 1200 }] });
    expect(read({ type: "timer", seconds: "90" })).toMatchObject({ seconds: 90 });
    expect(read({ type: "stats", items: [{ label: "人", value: 3 }] })).toMatchObject({
      items: [{ value: "3" }],
    });
    expect(read({ type: "checklist", items: ["帶傘", { text: "帶錢", done: "true" }] })).toMatchObject(
      { items: [{ text: "帶傘", done: false }, { text: "帶錢", done: true }] },
    );
  });

  it("caps sizes", () => {
    const table = read({
      type: "table",
      columns: Array.from({ length: 20 }, (_, at) => `c${at}`),
      rows: Array.from({ length: 80 }, () => ["x".repeat(900)]),
    });
    if (table?.type !== "table") throw new Error("no table");
    expect(table.columns).toHaveLength(8);
    expect(table.rows).toHaveLength(50);
    expect(table.rows[0]).toHaveLength(8);
    expect(String(table.rows[0]?.[0])).toHaveLength(500);
  });

  it("drops what it cannot use", () => {
    expect(read({ type: "timer", seconds: -1 })).toBeUndefined();
    expect(read({ type: "card", title: { html: "<b>" } })).toBeUndefined();
    expect(read({ type: "chart", points: [{ label: "a", value: "很多" }] })).toBeUndefined();
    expect(read({ type: "stats", items: "x" })).toBeUndefined();
  });

  it("keeps only known fields of a form, once each", () => {
    const form = read({
      type: "form",
      fields: [
        { id: "a", label: "甲", kind: "password", href: "https://x.example" },
        { id: "a", label: "重複" },
        { id: "b", label: "乙", kind: "select" },
      ],
    });
    expect(form).toMatchObject({
      fields: [
        { id: "a", kind: "text" },
        { id: "b", kind: "text" },
      ],
    });
    expect(JSON.stringify(form)).not.toContain("x.example");
  });
});

it("leaves components out of the text that is read and copied", () => {
  expect(plainText(`前面\n${block(choices)}後面`)).toBe("前面\n後面");
  expect(plainText(block(choices))).toBe("");
});

it("puts up with a careless fence without losing words", () => {
  const card = '{"type":"card","title":"A"}';
  for (const reply of [
    `\`\`\`UI json\n${card}\n\`\`\`\nafter`,
    `~~~ui\n${card}\n~~~\nafter`,
    `\`\`\`ui\n${card}\`\`\`\nafter`,
    `\`\`\`ui\n${card}\nafter`,
  ]) {
    const [block, rest] = splitReply(reply);
    expect(block, reply).toMatchObject({ kind: "ui", isOpen: false, components: [{ title: "A" }] });
    expect(rest, reply).toEqual({ kind: "text", text: "after" });
  }
});

it("reads a runaway number without stalling", () => {
  const started = performance.now();
  splitReply(`\`\`\`ui\n{"type":"timer","seconds":"${"1".repeat(200_000)}x"}\n`);
  expect(performance.now() - started).toBeLessThan(200);
});

it("shows a card even if the model used a JSON fence, and never speaks the JSON", () => {
  const card = '{"type":"card","title":"The Anime Vault","text":"7.3 TB, 98% Full","facts":[{"label":"Biggest folder","value":"NAOKI-Raws"},{"label":"Mood","value":"Chaotic but cute"}]}';
  for (const reply of [card, ["```json", card, "```"].join("\n")]) {
    expect(splitReply(reply)).toMatchObject([{ kind: "ui", components: [{ type: "card", title: "The Anime Vault" }] }]);
    expect(plainText(reply)).toBe("");
  }
  const unfinished = '說明。\n{"type":"card","title":"好！還沒寫完';
  expect(plainText(unfinished, true)).toBe("說明。\n");
  const ordinary = '```json\n{"name":"Loki"}\n```';
  expect(plainText(ordinary)).toBe(ordinary);
});
