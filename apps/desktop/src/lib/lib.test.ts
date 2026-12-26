import { describe, expect, it } from "vitest";
import type { StepDetail } from "../protocol/StepDetail";
import type { TraceStep } from "../protocol/TraceStep";
import { follow, lastWords, QUIET } from "../avatar/activity";
import type { TurnView } from "../protocol/TurnView";
import { dayGroup, seconds } from "./format";
import { acceleratorFrom, keycaps } from "./accelerator";
import { phasesOf } from "./phases";
import { hostUrl } from "./platform";
import { cutSentences } from "./sentences";
import { contrast, themeCss } from "./theme";

const steps = (...items: [number, StepDetail][]): TraceStep[] =>
  items.map(([elapsed_ms, detail], seq) => ({ turn_id: "t", seq, elapsed_ms, detail }));
const received: StepDetail = { kind: "received", device: "mac" };
const called: StepDetail = {
  kind: "model_called",
  slot: "scripted",
  model: "m",
  endpoint: "e",
  body: {},
};
const first: StepDetail = { kind: "first_token", reasoning: false };

describe("phasesOf", () => {
  it("shows the running phase as open", () => {
    expect(phasesOf(steps([0, received], [20, called]))).toMatchObject([
      { kind: "prepare", from: 0, to: 20, end: "done" },
      { kind: "wait", from: 20, to: null, end: "running" },
    ]);
  });

  it("ends in the phase that failed", () => {
    const failed: StepDetail = {
      kind: "failed",
      error: { kind: "unreachable", stage: "model", detail: "" },
      response: null,
      reasoning: "",
    };
    expect(phasesOf(steps([0, received], [5, called], [90, failed])).at(-1)).toMatchObject({
      kind: "wait",
      from: 5,
      to: 90,
      end: "failed",
    });
  });

  it("covers a finished reply without gaps", () => {
    const done: StepDetail = {
      kind: "completed",
      finish: "stop",
      usage: null,
      reply: "x",
      reasoning: "",
    };
    const phases = phasesOf(steps([0, received], [5, called], [40, first], [100, done]));
    expect(phases.map(({ from, to }) => [from, to])).toEqual([
      [0, 5],
      [5, 40],
      [40, 100],
    ]);
  });

  it("is empty before anything is known", () => expect(phasesOf([])).toEqual([]));
});

it("accepts host addresses the way people write them", () => {
  expect(hostUrl("192.168.1.5")).toBe("ws://192.168.1.5:25654/v1/ws");
  expect(hostUrl(" mac-mini.local:9000 ")).toBe("ws://mac-mini.local:9000/v1/ws");
  expect(hostUrl("http://mac-mini.local:9000/")).toBe("ws://mac-mini.local:9000/v1/ws");
  expect(hostUrl("wss://loki.example/v1/ws")).toBe("wss://loki.example/v1/ws");
  for (const bad of ["", "  ", "ftp://x", "http://"]) expect(hostUrl(bad)).toBeNull();
});

it("groups by calendar day, not by 24 hours", () => {
  const now = new Date(2026, 11, 24, 0, 30).getTime();
  expect(dayGroup(now - 20 * 60_000, now)).toBe("今天");
  expect(dayGroup(now - 60 * 60_000, now)).toBe("昨天");
  expect(dayGroup(now - 4 * 86_400_000, now)).toBe("本週");
  expect(dayGroup(now - 30 * 86_400_000, now)).toBe("更早");
  expect(seconds(1836)).toBe("1.84 秒");
});

it("shows each round of a turn that uses a tool", () => {
  const call = { call_id: "k", name: "current_time", arguments: {} };
  const phases = phasesOf(
    steps(
      [0, received],
      [5, called],
      [40, first],
      [50, { kind: "tool_requested", call, needs_approval: false }],
      [60, { kind: "tool_finished", call_id: "k", outcome: "failed", output: "" }],
      [61, called],
    ),
  );
  expect(phases.map(({ kind, end }) => `${kind} ${end}`)).toEqual([
    "prepare done",
    "wait done",
    "choose done",
    "tool failed",
    "wait running",
  ]);
});

describe("cutSentences", () => {
  it("waits for the end of a sentence, then says the rest", () => {
    const early = cutSentences("你好。我在", 0, false);
    expect(early).toEqual({ sentences: ["你好。"], next: 3 });
    expect(cutSentences("你好。我在這", early.next, true).sentences).toEqual(["我在這"]);
  });

  it("leaves out code, addresses and marks", () => {
    const text = "**看這裡**：[說明](https://a.example)。\n```js\nlet a = 1;\n```\n好了！";
    expect(cutSentences(text, 0, true).sentences).toEqual(["看這裡：說明。", "好了！"]);
  });

  it("does not read a code block that is still being written", () => {
    expect(cutSentences("好。\n```js\nlet a;", 0, false).sentences).toEqual(["好。"]);
  });

  it("splits what is too long for one breath and loses nothing", () => {
    const text = `${"很長的話，".repeat(60)}完。`;
    const { sentences } = cutSentences(text, 0, true);
    expect(sentences.join("")).toBe(text);
    expect(Math.max(...sentences.map((sentence) => sentence.length))).toBeLessThanOrEqual(120);
  });
});

it("only lets real colours into the page's styles", () => {
  const good = { accent: "#ffd84d", ground: "#ffffff", ink: "#000000" };
  expect(themeCss({ light: good, dark: { ...good, ink: "red}body{}" } })).not.toContain("body");
  expect(contrast("#ffffff", "#000000")).toBeCloseTo(21);
});

describe("the avatar", () => {
  const turn = (over: Partial<TurnView>) =>
    ({ id: "a", status: "streaming", reply_text: "", ...over }) as TurnView;
  const status = (over: Partial<TurnView>) =>
    ({ type: "turn.status", data: { turn: turn(over) } }) as const;

  it("does not redisplay an archived desktop remark over the watch bubble", () => {
    const archived = status({ id: "remark-abc", conversation_id: "remarks-a", user_text: "", status: "completed", reply_text: "好球" });
    expect(follow(QUIET, archived)).toBe(QUIET);
  });

  it("stays with the turn at hand while another one waits", () => {
    const busy = follow(QUIET, status({}));
    expect(follow(busy, status({ id: "b", status: "queued" })).turn?.id).toBe("a");
    expect(follow(busy, status({ id: "b", status: "streaming" })).turn?.id).toBe("b");
  });

  it("repeats a gesture that is asked for twice", () => {
    const wave = { type: "avatar.play", data: { action: "happy" } } as const;
    expect(follow(follow(QUIET, wave), wave).gesture).toEqual({ action: "happy", count: 2 });
  });

  it("shows the end of a long reply without marks", () => {
    expect(lastWords("**好**的")).toBe("好的");
    expect(lastWords(`${"字".repeat(90)}。最後一句`).length).toBeLessThanOrEqual(82);
  });
});

describe("the quick window's shortcut", () => {
  const keys = { code: "KeyL", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false };

  it("is recorded in Tauri's names, never without Ctrl, Alt or the system key", () => {
    expect(acceleratorFrom({ ...keys, ctrlKey: true, altKey: true }, false)).toBe("Control+Alt+KeyL");
    expect(acceleratorFrom({ ...keys, metaKey: true, shiftKey: true }, true)).toBe(
      "Shift+Command+KeyL",
    );
    expect(acceleratorFrom({ ...keys, shiftKey: true }, false)).toBeNull();
    expect(acceleratorFrom({ ...keys, code: "ControlLeft", ctrlKey: true }, false)).toBeNull();
  });

  it("is shown as what is printed on the keys", () => {
    expect(keycaps("Control+Alt+KeyL", false)).toEqual(["Ctrl", "Alt", "L"]);
    expect(keycaps("Control+Alt+KeyL", true)).toEqual(["⌃", "⌥", "L"]);
  });
});
