import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Look } from "../lib/platform";
import type { TurnView } from "../protocol/TurnView";
import { Avatar } from "./Avatar";
import { QUIET } from "./activity";
import { setShapeOptions, setShapeShifting } from "./shapeShift";
import { useTheme } from "../lib/theme";

vi.mock("../lib/theme", async original => ({
  ...await original<typeof import("../lib/theme")>(),
  loadCharacter: async (id: string) => ({ ...useTheme.getState().character, source: id + ".png" }),
}));
import { useWatch } from "./useActivity";
import { bubbleDurationMs } from "./useBubble";

const api = vi.hoisted(() => ({
  openMain: vi.fn(),
  showAvatarBubble: vi.fn(async (_shown: boolean) => {}),
  onLooked: vi.fn(async (_receive: (look: Look) => void) => () => {}),
  onWatchChanged: vi.fn(async (_receive: (watch: { enabled: boolean }) => void) => () => {}),
}));
vi.mock("../lib/platform", () => ({
  ...api, isDesktop: false, loadSettings: async () => ({ watch: { enabled: true } }),
}));
vi.mock("../ui/Sprite", () => ({
  Sprite: ({ character }: { character: { source: string } }) => <img src={character.source} alt="" />,
}));

let speak: (text: string | null) => void;
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("BroadcastChannel", class {
    onmessage?: (message: { data: unknown }) => void;
    constructor(name: string) {
      if (name === "loki-character-speech") {
        speak = text => act(() => {
          this.onmessage?.({ data: text === null ? null : { text, energy: 0.3 } });
        });
      }
    }
    close() {}
  });
});
afterEach(() => {
  cleanup();
  setShapeShifting(false);
  localStorage.removeItem("loki.shape-options.v1");
  vi.unstubAllGlobals();
  vi.useRealTimers();
  vi.clearAllMocks();
});

const advance = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });
const displayed = () => screen.queryByRole("status")?.textContent;
const remark = (at: number, text: string): Look =>
  ({ at, took_ms: 10, picture: null, outcome: { kind: "said", text } });
const props = { height: 120, roams: false, isWatching: false, look: null, onAnswer: vi.fn(async () => {}) };
function reply(text: string, override: Partial<TurnView> = {}, look: Look | null = null) {
  const turn: TurnView = {
    id: "one", conversation_id: "chat", position: 0, attempt: 1, status: "completed",
    user_text: "早", reply_text: text, device: "", error: null, usage: null, pending: null,
    created_at: 0, finished_at: 1, ...override,
  };
  return <Avatar {...props} activity={{ ...QUIET, turn }} look={look} />;
}

it("counts visible graphemes, with a ten second floor and forty second cap", () => {
  expect(bubbleDurationMs(" \n\u200b\u2060")).toBe(10_000);
  expect(bubbleDurationMs("好")).toBe(10_400);
  expect(bubbleDurationMs("好 👨‍👩‍👧‍👦 e\u0301 🇹🇼")).toBe(11_600);
  expect(bubbleDurationMs("字".repeat(20))).toBe(18_000);
  expect(bubbleDurationMs("字".repeat(60))).toBe(34_000);
  expect(bubbleDurationMs("字".repeat(75))).toBe(40_000);
  expect(bubbleDurationMs("字".repeat(500))).toBe(40_000);
});

it("shows a tool indication without exposing the call and returns to the reply", () => {
  const { rerender } = render(reply("", { status: "running_tool" }));
  expect(displayed()).toBe("正在使用工具");
  fireEvent.click(screen.getByRole("button", { name: "正在使用工具" }));
  rerender(reply("查到了。"));
  expect(displayed()).toBe("查到了。");
});

it("times the actual reply button after streaming finishes, excluding markup and hidden code", () => {
  const text = "[早安](https://example.org)\n```js\n" + "x".repeat(200) + "\n```";
  const { rerender } = render(reply(text, { status: "streaming" }));
  advance(60_000);
  expect(displayed()).toBe("早安");
  rerender(reply(text));
  advance(10_799);
  expect(displayed()).toBe("早安");
  advance(1);
  expect(displayed()).toBeUndefined();
  expect(api.showAvatarBubble.mock.calls).toEqual([[true], [false]]);
});

it("uses the error title and the fallback label when the raw reply is hidden", () => {
  const { rerender } = render(reply("字".repeat(100), {
    status: "failed", error: { kind: "unreachable", stage: "model", detail: "detail" },
  }));
  expect(displayed()).toBe("連不到模型服務");
  advance(12_800);
  expect(displayed()).toBeUndefined();
  rerender(reply("```js\n" + "x".repeat(200) + "\n```", { id: "two" }));
  expect(displayed()).toBe("整理好了，點一下查看");
  advance(14_000);
  expect(displayed()).toBeUndefined();
});

it("leaves studio captions tied to playback without resizing the desktop pet", () => {
  render(<Avatar {...props} studio activity={QUIET} look={remark(1, "好球")} />);
  expect(displayed()).toBeUndefined();
  speak("現在的字幕");
  expect(displayed()).toBe("現在的字幕");
  speak(null);
  expect(displayed()).toBeUndefined();
  expect(api.showAvatarBubble).not.toHaveBeenCalled();
});

it("gives revised words and new turns their own time, without resetting on identical updates", () => {
  const { rerender } = render(reply("你好"));
  advance(10_000);
  rerender(reply("早安"));
  advance(10_000);
  expect(displayed()).toBe("早安");
  rerender(reply("早安", { id: "two" }));
  advance(10_000);
  expect(displayed()).toBe("早安");
  rerender(reply("早安", { id: "two" }));
  advance(800);
  expect(displayed()).toBeUndefined();
  rerender(reply("晚安", { id: "two" }));
  expect(displayed()).toBe("晚安");
});

it("holds through a voiced sentence before the visible tail and leaves ten seconds after it", () => {
  render(reply("**第**一句。" + "看".repeat(80)));
  expect(displayed()).toBe("…" + "看".repeat(80));
  advance(39_500);
  speak("第一句。");
  advance(900);
  speak("第一句。");
  advance(900);
  expect(displayed()).toBeDefined();
  speak(null);
  advance(9_999);
  expect(displayed()).toBeDefined();
  advance(1);
  expect(displayed()).toBeUndefined();
});

it("keeps the longer reading deadline when speech is brief and ignores unrelated speech", () => {
  render(reply("早安。" + "字".repeat(17)));
  speak("早安。");
  advance(900);
  speak(null);
  advance(16_100);
  speak("我在這裡。");
  expect(displayed()).toBeDefined();
  advance(1_000);
  expect(displayed()).toBeUndefined();
});

it("lets a click open the conversation during speech without reopening on later updates", () => {
  const { rerender } = render(reply("早安"));
  speak("早安");
  fireEvent.click(screen.getByText("早安"));
  expect(api.openMain).toHaveBeenCalledWith("chat");
  speak(null);
  rerender(reply("早安！"));
  expect(displayed()).toBeUndefined();
  rerender(reply("早安！", { id: "two" }));
  expect(displayed()).toBe("早安！");
});

it("keeps the latest remark through quiet checks but clears it when watching stops", async () => {
  function Watching() {
    return <Avatar {...props} {...useWatch()} activity={QUIET} />;
  }
  render(<Watching />);
  await act(async () => {});
  const receive = api.onLooked.mock.calls[0]![0];
  act(() => receive(remark(1, "好球")));
  advance(10_000);
  const words = "漂亮的一球".repeat(4);
  act(() => receive(remark(2, words)));
  advance(10_000);
  act(() => receive({ ...remark(3, ""), outcome: { kind: "quiet" } }));
  advance(7_999);
  expect(displayed()).toBe(words);
  advance(1);
  expect(displayed()).toBeUndefined();
  act(() => receive(remark(4, "再來！")));
  expect(displayed()).toBe("再來！");
  act(() => api.onWatchChanged.mock.calls[0]![0]({ enabled: false }));
  expect(displayed()).toBeUndefined();
});

it("releases a voiced remark after lost speech updates and lets a click dismiss the next one", () => {
  const { rerender } = render(<Avatar {...props} activity={QUIET} look={remark(1, "好球")} />);
  advance(10_000);
  speak("好球");
  advance(1_800); // Existing speech heartbeat expiry.
  advance(9_999);
  expect(displayed()).toBe("好球");
  advance(1);
  expect(displayed()).toBeUndefined();
  rerender(<Avatar {...props} activity={QUIET} look={remark(2, "好球")} />);
  fireEvent.click(screen.getByText("好球"));
  expect(displayed()).toBeUndefined();
  expect(api.openMain).not.toHaveBeenCalled();
});

it("keeps approvals and memory reports until acted upon and never revives a displaced remark", () => {
  const { rerender } = render(reply("", {
    status: "awaiting_approval",
    pending: { name: "read_file", call_id: "q", arguments: { path: "test" }, may_last: false, risk: null, doubt: null },
  }));
  advance(90_000);
  fireEvent.click(screen.getByText("不允許"));
  expect(props.onAnswer).toHaveBeenCalledWith(false);
  const look = remark(1, "好球");
  rerender(<Avatar {...props} activity={QUIET} look={look} />);
  expect(displayed()).toBe("好球");
  rerender(reply("早安", {}, look));
  expect(displayed()).toBe("早安");
  advance(10_800);
  expect(displayed()).toBeUndefined();
  rerender(<Avatar {...props} activity={{ ...QUIET, dream: { added: 1, merged: 0, conflicts: 0 } }} />);
  advance(90_000);
  fireEvent.click(screen.getByText(/我整理過記憶了/));
  expect(displayed()).toBeUndefined();
});
it("uses the local teasing form for an opted-in automatic roast, never a manual or helpful glance", async () => {
  setShapeShifting(true);
  const auto = (at: number, text: string, manual = false): Look => ({
    ...remark(at, text), feedback_id: String(at),
    debug: { manual, commentary: ["helpful", "roast"], route: "host", model: "fixture", frames: 1,
      capture_ms: 1, request_ms: 2, report: {} },
  });
  const watching = (look: Look, studio = false) =>
    <Avatar {...props} activity={QUIET} isWatching look={look} studio={studio} />;
  const art = () => document.querySelector(".pet-disguise img")?.getAttribute("src");
  const { rerender } = render(watching(auto(1, "你又空大啦？", true)));
  expect(art()).toBeUndefined();
  rerender(watching(auto(2, "你可以先換彈匣。")));
  expect(art()).toBeUndefined();
  rerender(watching(auto(3, "你又空大啦？")));
  await act(async () => {});
  expect(art()).toBe("frostey-rabbit.png");
  advance(6_000);
  expect(art()).toBeUndefined();
  rerender(watching(auto(4, "又翻車了？"), true));
  expect(art()).toBeUndefined();
  rerender(watching(auto(5, "又翻車了？")));
  await act(async () => {});
  expect(art()).toBe("frostey-rabbit.png");
  rerender(<Avatar {...props} isWatching look={auto(5, "又翻車了？")} activity={{ ...QUIET, turn: {
    id: "next", conversation_id: "chat", position: 0, attempt: 1, status: "queued",
    user_text: "別鬧了", reply_text: "", device: "", error: null, usage: null, pending: null,
    created_at: 0, finished_at: null,
  } }} />);
  expect(art()).toBeUndefined();
});

it("allows idle visits without a conversation or walking, keeps them out of OBS and yields to speech", async () => {
  setShapeShifting(true);
  setShapeOptions({ enabled: ["owl"], taunt: null });
  const { rerender } = render(<Avatar {...props} studio activity={QUIET} />);
  const portrait = () => document.querySelector(".pet-disguise img")?.getAttribute("src");
  await act(async () => { await vi.advanceTimersByTimeAsync(5_000); });
  expect(portrait()).toBeUndefined();
  rerender(<Avatar {...props} activity={QUIET} />);
  await act(async () => { await vi.advanceTimersByTimeAsync(3_000); });
  expect(portrait()).toBe("loki-night-owl.png");
  speak("早安");
  expect(portrait()).toBeUndefined();
  speak(null);
  rerender(reply("今天先處理正事。"));
  await act(async () => { await vi.advanceTimersByTimeAsync(4_000); });
  expect(portrait()).toBeUndefined();
});
