import { beforeEach, expect, it, vi } from "vitest";
import type { TurnView } from "../protocol/TurnView";

const noteUsage = vi.hoisted(() => vi.fn());
vi.mock("../lib/platform", async (original) => ({
  ...(await original<typeof import("../lib/platform")>()),
  isDesktop: true,
  onLooked: vi.fn(async () => () => undefined),
  noteUsage,
}));
const { useLoki } = await import("./store");
const { useWelcome } = await import("./welcome");
const { followUsage } = await import("./usage");
await followUsage("main");

const turn = (values: Partial<TurnView>) =>
  ({ id: "a", device: "me", status: "queued", reply_text: "", error: null, ...values }) as TurnView;
const see = (...turns: TurnView[]) => useLoki.setState({ turns });
const kinds = () => noteUsage.mock.calls.map(([event]) => event.feature ?? event.code ?? event.kind);

beforeEach(() => {
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  useLoki.setState({ turns: [], openId: "talk", loaded: true, welcome: { device_name: "me" } as never });
  noteUsage.mockClear();
});

it("times a reply without a word of it", () => {
  see(turn({ user_text: "secret" }));
  see(turn({ status: "streaming", reply_text: "sec" }));
  see(turn({ status: "streaming", reply_text: "secret" }));
  see(turn({ status: "completed", reply_text: "secret" }));
  expect(kinds()).toEqual(["first_token", "chat", "reply"]);
  expect(JSON.stringify(noteUsage.mock.calls)).not.toContain("secret");
});

it("counts tools once and leaves out the time the user took", () => {
  see(turn({}));
  see(turn({ status: "awaiting_approval" }));
  see(turn({ status: "running_tool" }));
  see(turn({ status: "calling_model" }));
  see(turn({ status: "running_tool" }));
  see(turn({ status: "completed", reply_text: "done" }));
  expect(kinds()).toEqual(["tools", "chat"]);
});

it("passes on the kind of an error, not its detail", () => {
  see(turn({}));
  see(turn({ status: "failed", error: { kind: "timed_out", stage: "model", detail: "secret" } }));
  expect(kinds()).toEqual(["chat", "timed_out"]);
  expect(JSON.stringify(noteUsage.mock.calls)).not.toContain("secret");
});

it("leaves alone what was asked elsewhere or before", () => {
  see(turn({ device: "phone" }));
  see(turn({ device: "phone", status: "completed", reply_text: "hi" }));
  vi.mocked(document.hasFocus).mockReturnValue(false);
  see(turn({ id: "b" }));
  see(turn({ id: "b", status: "completed", reply_text: "hi" }));
  vi.mocked(document.hasFocus).mockReturnValue(true);
  useLoki.setState({ loaded: false, turns: [] });
  useLoki.setState({ loaded: true, turns: [turn({ id: "c", status: "streaming" })] });
  see(turn({ id: "c", status: "completed", reply_text: "hi" }));
  expect(noteUsage).not.toHaveBeenCalled();
});

it("counts the last step again when the welcome closes, by when somebody may have agreed", () => {
  useWelcome.setState({ isOpen: true, step: "meet" });
  useWelcome.setState({ step: "ready" });
  useWelcome.setState({ isOpen: false });
  expect(noteUsage.mock.calls.map(([event]) => event.step)).toEqual([0, 5, 5]);
});
