import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { loadCharacter, useTheme } from "../lib/theme";
import type { TurnView } from "../protocol/TurnView";
import { usePrivacy } from "../state/privacy";
import { ShapeSprite } from "./ShapeSprite";
import { dailyThemes } from "./formArt";
import { previewShift } from "./useIdleShift";
import { FORMS, setShapeOptions, setShapePace, setShapeShifting, shapeFor } from "./shapeShift";

vi.mock("../lib/theme", async original => ({
  ...await original<typeof import("../lib/theme")>(), loadCharacter: vi.fn(),
}));

const original = useTheme.getState();
const fox = { ...original.character, source: "fox.png" };
const ball = { ...original.character, source: "ball.png" };
const joke: TurnView = {
  id: "one", conversation_id: "chat", position: 0, attempt: 1, status: "completed",
  user_text: "我說只玩一場，沒說不能重開九次吧？", reply_text: "嗯，這點我可以替你作證。",
  device: "", error: null, usage: null, pending: null, created_at: 0, finished_at: 1,
};
const turnabout = { id: "two", user_text: "看吧，連你都站我這邊。", reply_text: "我作證的是「九次」。" };
const onEnd = vi.fn();
const draw = (turn: Partial<TurnView> = {}, action = "idle", showReply = true) =>
  <ShapeSprite turn={{ ...joke, ...turn }} showReply={showReply} character={useTheme.getState().character}
    poseKey="idle" action={action} height={120} onEnd={onEnd} />;
const sprite = () => document.querySelector<HTMLImageElement>(".pet-disguise + .sprite img") ??
  document.querySelector<HTMLImageElement>(".sprite img")!;
const source = () => sprite().getAttribute("src");
const loaded = () => act(async () => {});

beforeEach(() => {
  vi.useFakeTimers();
  useTheme.setState({ character: fox });
  vi.mocked(loadCharacter).mockImplementation(async id => id === "loki" ? fox :
    id === "loki-classic" ? ball : { ...fox, source: id + ".png" });
  setShapeOptions({ enabled: ["ball", "peek", "fox"], taunt: null });
  setShapeShifting(true);
});
afterEach(() => {
  cleanup();
  useTheme.setState(original);
  usePrivacy.setState({ paused: false });
  setShapeShifting(false);
  localStorage.removeItem("loki.shape-options.v1");
  localStorage.removeItem("loki.shape-pace.v1");
  vi.restoreAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("follows the words independently each time, including a reversal that sounds like support", () => {
  expect(shapeFor(joke.user_text, joke.reply_text)).toBe("ball");
  expect(shapeFor(turnabout.user_text, turnabout.reply_text)).toBe("fox");
  expect(shapeFor(turnabout.user_text, "這回我還是挺你。")).toBe("ball");
  expect(shapeFor("哈哈，這次你站哪邊？", "我先吃瓜。")).toBe("peek");
  expect(shapeFor("哈哈，這次你站哪邊？", "嗯。")).toBeNull();
  for (const text of ["別鬧了，幫我找存檔", "哈哈，說真的，幫我查一下", "請翻譯「我替你作證」", "早安", ""]) {
    expect(shapeFor(text, joke.reply_text)).toBeNull();
  }
  expect(shapeFor(joke.user_text, "```ui\n我替你作證\n```")).toBeNull();
});

it("shows the original tail behind the ball, keeps ordinary poses and returns on the original timer", async () => {
  const peek = { reply_text: "我先看戲。" };
  const { rerender } = render(draw(peek));
  await loaded();
  expect(loadCharacter).toHaveBeenCalledWith("loki-classic");
  expect(source()).toBe("ball.png");
  expect(document.querySelector("img")?.getAttribute("src")).toBe("fox.png");
  expect(useTheme.getState().character).toBe(fox);
  act(() => vi.advanceTimersByTime(4_000));
  expect(onEnd).not.toHaveBeenCalled();
  rerender(draw(peek, "talking"));
  expect(sprite().style.transform).toContain(`-${ball.actions.talking!.row * ball.frame.height}px`);
  act(() => vi.advanceTimersByTime(2_000));
  expect(source()).toBe("fox.png");
  expect(document.querySelectorAll("img")).toHaveLength(1);
  rerender(draw(peek));
  expect(source()).toBe("fox.png");
});

it("allows a direct reversal on classic, then restores it immediately on a serious follow-up", async () => {
  useTheme.setState({ theme: { ...original.theme, id: "loki-classic" }, character: ball });
  const { rerender } = render(draw(turnabout));
  await loaded();
  expect(source()).toBe("fox.png");
  rerender(draw({ id: "three", status: "queued", user_text: "別鬧了，幫我找存檔" }));
  expect(source()).toBe("ball.png");
  expect(useTheme.getState().character).toBe(ball);
});

it.each(["reviewing", "awaiting_approval", "running_tool"] as const)(
  "ignores the whole turn through %s and its final reply", status => {
    const { rerender } = render(draw({ status: "streaming" }));
    rerender(draw({ status }));
    rerender(draw());
    expect(loadCharacter).not.toHaveBeenCalled();
  },
);

it("drops the visual when another chat opens or privacy pauses, without reviving old replies", async () => {
  const { rerender } = render(draw());
  await loaded();
  expect(source()).toBe("ball.png");
  act(() => window.dispatchEvent(new StorageEvent("storage", { key: "loki.last-open", newValue: "new" })));
  expect(source()).toBe("fox.png");
  rerender(draw({ conversation_id: "new", user_text: "早安" }));
  expect(source()).toBe("fox.png");
  rerender(draw({ conversation_id: "new", id: "two" }));
  expect(source()).toBe("ball.png");
  act(() => usePrivacy.setState({ paused: true }));
  act(() => usePrivacy.setState({ paused: false }));
  expect(source()).toBe("fox.png");
});

it("discards a late sheet if the switch was turned off in another window", async () => {
  let finish!: (loaded: typeof ball) => void;
  vi.mocked(loadCharacter).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  render(draw());
  expect(loadCharacter).toHaveBeenCalledOnce();
  act(() => {
    localStorage.removeItem("loki.shape-shifting");
    window.dispatchEvent(new StorageEvent("storage", { key: "loki.shape-shifting" }));
  });
  await act(async () => { finish(ball); });
  act(() => setShapeShifting(true));
  expect(source()).toBe("fox.png");
  expect(loadCharacter).toHaveBeenCalledOnce();
});

it("skips hidden replies, disabled visuals, custom themes and reduced motion", () => {
  const { rerender, unmount } = render(draw({}, "idle", false));
  act(() => setShapeShifting(false));
  rerender(draw({ id: "off" }));
  act(() => setShapeShifting(true));
  act(() => useTheme.setState({ theme: { ...original.theme, built_in: false, id: "mine" } }));
  rerender(draw({ id: "custom" }));
  unmount();
  useTheme.setState({ theme: original.theme });
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  render(draw({ id: "still" }));
  expect(loadCharacter).not.toHaveBeenCalled();
});

it("keeps the real gesture and callback when a sheet cannot be loaded", async () => {
  vi.mocked(loadCharacter).mockRejectedValueOnce(new Error("missing"));
  render(draw({}, "happy"));
  await loaded();
  expect(source()).toBe("fox.png");
  act(() => vi.advanceTimersByTime(1_000));
  expect(onEnd).toHaveBeenCalledOnce();
});

const disguise = () => document.querySelector<HTMLImageElement>(".pet-disguise img");

it("plays the teasing row once and blinks while waiting for the original deadline", async () => {
  setShapeOptions({ enabled: FORMS, taunt: "rabbit" });
  render(draw(turnabout));
  await loaded();
  const portrait = disguise()!;
  expect(portrait.getAttribute("src")).toBe("frostey-rabbit.png");
  expect(source()).toBe("fox.png");
  expect(portrait.closest(".pet-disguise")?.hasAttribute("data-ready")).toBe(false);
  fireEvent.load(portrait);
  expect(portrait.closest(".pet-disguise")?.getAttribute("data-ready")).toBe("true");
  const row = fox.frame.height * fox.actions.mischievous!.row;
  expect(portrait.style.transform).toContain(`translate(0px, -${row}px)`);
  act(() => vi.advanceTimersByTime(250));
  expect(portrait.style.transform).toContain(`translate(-${fox.frame.width}px, -${row}px)`);
  act(() => vi.advanceTimersByTime(750));
  expect(portrait.style.transform).toContain("translate(0px, 0px)");
  expect(onEnd).not.toHaveBeenCalled();
  act(() => vi.advanceTimersByTime(500));
  expect(portrait.style.transform).toContain(`translate(-${fox.frame.width}px, 0px)`);
  act(() => vi.advanceTimersByTime(4_500));
  expect(disguise()).toBeNull();
});

it.each(["dragon", "owl", "rabbit"] as const)("uses the full %s sheet and keeps the underlying gesture deadline", async form => {
  setShapeOptions({ enabled: FORMS, taunt: form });
  const { rerender } = render(draw(turnabout, "happy"));
  await loaded();
  const picture = disguise()!;
  expect(picture.getAttribute("src")).toBe(dailyThemes[form] + ".png");
  fireEvent.load(picture);
  expect(source()).toBe("fox.png");
  act(() => vi.advanceTimersByTime(4_000));
  expect(onEnd).toHaveBeenCalledOnce();
  for (const [action, spec] of Object.entries(fox.actions)) {
    rerender(draw(turnabout, action));
    expect(disguise()).toBe(picture);
    if (spec && action !== "idle") expect(picture.style.transform).toContain(`-${spec.row * fox.frame.height}px`);
  }
  act(() => vi.advanceTimersByTime(2_000));
  expect(disguise()).toBeNull();
  expect(source()).toBe("fox.png");
  expect(loadCharacter).toHaveBeenCalledWith(dailyThemes[form]);
});

it("does not revive a joke on cross-window option changes or hide the pet on image error", async () => {
  setShapeOptions({ enabled: ["owl", "dragon"], taunt: "owl" });
  const { rerender } = render(draw(turnabout));
  await loaded();
  expect(disguise()?.getAttribute("src")).toBe("loki-night-owl.png");
  fireEvent.error(disguise()!);
  expect(disguise()?.closest(".pet-disguise")?.hasAttribute("data-ready")).toBe(false);
  expect(source()).toBe("fox.png");
  act(() => {
    localStorage.setItem("loki.shape-options.v1", JSON.stringify({ enabled: ["dragon"], taunt: "dragon" }));
    window.dispatchEvent(new StorageEvent("storage", { key: "loki.shape-options.v1" }));
  });
  expect(disguise()).toBeNull();
  rerender(draw({ id: "another" }));
  await loaded();
  expect(disguise()?.getAttribute("src")).toBe("loki-frostfire.png");
  act(() => usePrivacy.setState({ paused: true }));
  expect(disguise()).toBeNull();
  act(() => usePrivacy.setState({ paused: false }));
  expect(disguise()).toBeNull();
});

it("keeps the normal character if all forms are off or the user switches to serious work", async () => {
  setShapeOptions({ enabled: [], taunt: null });
  const { rerender } = render(draw());
  expect(disguise()).toBeNull();
  expect(loadCharacter).not.toHaveBeenCalled();
  act(() => setShapeOptions({ enabled: ["rabbit"], taunt: "rabbit" }));
  rerender(draw(turnabout));
  await loaded();
  expect(disguise()).not.toBeNull();
  rerender(draw({ id: "work", user_text: "別鬧了，幫我找存檔" }));
  expect(disguise()).toBeNull();
  expect(source()).toBe("fox.png");
});

it.each(Object.values(dailyThemes))("keeps %s as the daily pet through a peek and return", async id => {
  const pet = { ...fox, source: id + ".png" };
  useTheme.setState({ theme: { ...original.theme, id }, character: pet });
  const { rerender } = render(draw({ user_text: "早安" }));
  expect(source()).toBe(pet.source);
  rerender(draw({ id: "peek", reply_text: "我先吃瓜。" }));
  await loaded();
  expect(document.querySelector("img")?.getAttribute("src")).toBe("fox.png");
  expect(source()).toBe("ball.png");
  act(() => vi.advanceTimersByTime(6_000));
  expect(source()).toBe(pet.source);
  expect(useTheme.getState().theme.id).toBe(id);
});

it("reuses the frost rabbit for a taunt when selected as the daily character", () => {
  const pet = { ...fox, source: "rabbit.png" };
  useTheme.setState({ theme: { ...original.theme, id: dailyThemes.rabbit }, character: pet });
  setShapeOptions({ enabled: FORMS, taunt: "rabbit" });
  render(draw(turnabout));
  expect(disguise()?.getAttribute("src")).toBe(pet.source);
  expect(loadCharacter).not.toHaveBeenCalled();
});

function resting(free: boolean | undefined = true, action = "idle", turn: TurnView | null = null) {
  return <ShapeSprite turn={turn} showReply={false} idle={free} character={useTheme.getState().character}
    poseKey="idle" action={action} height={120} onEnd={onEnd} />;
}
const advance = async (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });

it.each([["lively", 20_000], ["natural", 60_000], ["rare", 180_000]] as const)(
  "starts after three idle seconds and spaces subsequent %s visits from the previous start", async (pace, gap) => {
    vi.spyOn(Math, "random").mockReturnValue(0);
    setShapePace(pace);
    setShapeOptions({ enabled: ["fox", "owl", "rabbit"], taunt: "rabbit" });
    const { rerender } = render(resting(true, "idle", joke));
    await advance(2_999);
    expect(loadCharacter).not.toHaveBeenCalled();
    await advance(1);
    expect(disguise()?.getAttribute("src")).toBe("loki-night-owl.png");
    await advance(2_000);
    fireEvent.load(disguise()!);
    rerender(resting(true, "walk", joke));
    await advance(5_999);
    expect(disguise()?.getAttribute("src")).toBe("loki-night-owl.png");
    await advance(1);
    expect(disguise()).toBeNull();
    rerender(resting(true, "idle", joke));
    await advance(gap - 8_001);
    expect(disguise()).toBeNull();
    await advance(1);
    expect(disguise()?.getAttribute("src")).toBe("frostey-rabbit.png");
    expect(useTheme.getState().character).toBe(fox);
  },
);

it("cancels idle shifts during work and never revives an interrupted costume", async () => {
  setShapeOptions({ enabled: ["dragon"], taunt: null });
  const { rerender } = render(resting());
  await advance(3_000);
  fireEvent.load(disguise()!);
  rerender(resting(false, "tool", { ...joke, status: "running_tool" }));
  expect(disguise()).toBeNull();
  rerender(resting());
  await advance(10_000);
  expect(disguise()).toBeNull();
  act(() => usePrivacy.setState({ paused: true }));
  await advance(150_000);
  expect(disguise()).toBeNull();
  act(() => usePrivacy.setState({ paused: false }));
  await advance(3_000);
  expect(disguise()).not.toBeNull();
  act(() => setShapeShifting(false));
  expect(disguise()).toBeNull();
  await advance(180_000);
  expect(disguise()).toBeNull();
});

it("does not fetch disguises for the current form alone, disabled forms, reduced motion, or a custom theme", async () => {
  setShapeOptions({ enabled: ["fox"], taunt: null });
  const { unmount } = render(resting());
  await advance(300_000);
  act(() => setShapeOptions({ enabled: [], taunt: null }));
  await advance(300_000);
  act(() => useTheme.setState({ theme: { ...original.theme, built_in: false, id: "mine" } }));
  act(() => setShapeOptions({ enabled: FORMS, taunt: null }));
  await advance(300_000);
  unmount();
  useTheme.setState(original);
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  render(resting());
  await advance(300_000);
  expect(loadCharacter).not.toHaveBeenCalled();
});

it("can preview in chat-only mode and acknowledges only a loaded form", async () => {
  const channels = new Set<Channel>();
  class Channel {
    onmessage?: (event: { data: unknown }) => void;
    constructor() { channels.add(this); }
    postMessage(data: unknown) {
      for (const other of channels) if (other !== this) other.onmessage?.({ data });
    }
    close() { channels.delete(this); }
  }
  vi.stubGlobal("BroadcastChannel", Channel);
  setShapePace("chat");
  setShapeOptions({ enabled: ["ball"], taunt: null });
  const { rerender, unmount } = render(resting());
  await advance(300_000);
  expect(loadCharacter).not.toHaveBeenCalled();
  const report = vi.fn();
  await act(async () => { previewShift(report); });
  expect(disguise()?.getAttribute("src")).toBe("ball.png");
  expect(report).not.toHaveBeenCalled();
  fireEvent.load(disguise()!);
  expect(report).toHaveBeenCalledWith("shown");
  await advance(6_000);
  expect(disguise()).toBeNull();
  rerender(resting(false));
  act(() => { previewShift(report); });
  expect(report).toHaveBeenLastCalledWith("busy");
  unmount();
  expect(channels.size).toBe(0);
});

it("handles a missed cross-window load and stops on settings and quick chat changes", async () => {
  vi.mocked(loadCharacter).mockRejectedValueOnce(new Error("missing"));
  setShapeOptions({ enabled: ["owl"], taunt: null });
  render(resting());
  await advance(3_000);
  expect(loadCharacter).toHaveBeenCalledOnce();
  await advance(8_000);
  expect(disguise()).toBeNull();
  expect(source()).toBe("fox.png");
  act(() => {
    localStorage.setItem("loki.shape-pace.v1", "lively");
    window.dispatchEvent(new StorageEvent("storage", { key: "loki.shape-pace.v1" }));
  });
  await advance(3_000);
  expect(disguise()).not.toBeNull();
  act(() => window.dispatchEvent(new StorageEvent("storage", { key: "loki.quick", newValue: "open" })));
  expect(disguise()).toBeNull();
  act(() => setShapePace("chat"));
  await advance(90_000);
  expect(disguise()).toBeNull();
});
