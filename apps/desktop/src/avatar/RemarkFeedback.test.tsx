import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Avatar } from "./Avatar";
import { QUIET } from "./activity";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", async (original) => ({
  ...await original<typeof import("@tauri-apps/api/core")>(), invoke,
}));
vi.mock("../lib/platform", async original => ({
  ...await original<typeof import("../lib/platform")>(), isDesktop: false, showAvatarBubble: async () => {},
}));
vi.mock("../ui/Sprite", () => ({ Sprite: () => null }));

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

function bubble(at: number, manual = false, studio = false) {
  const look = {
    at, feedback_id: `id-${at}`, took_ms: 1, picture: "private-jpeg",
    outcome: { kind: "said" as const, text: `私密話題 ${at}` },
    debug: { manual, route: "server", frames: 1, model: "vision", capture_ms: 1, request_ms: 1, report: {} },
  };
  return <Avatar studio={studio} activity={QUIET} height={120} roams={false}
    isWatching look={look} onAnswer={async () => {}} />;
}

it.each([["少聊這個", "less", /7 天/], ["這張看錯了", "wrong", /不存檔/]] as const)(
  "sends only the native offer id and %s decision", async (label, kind, confirmation) => {
    invoke.mockResolvedValue(undefined);
    render(bubble(1));
    fireEvent.click(screen.getByRole("button", { name: label }));
    await screen.findByText(confirmation);
    expect(invoke).toHaveBeenCalledExactlyOnceWith("rate_remark", { id: "id-1", kind });
    expect(screen.queryByText("私密話題 1")).toBeNull();
  },
);

it("does not accept a second vote or move a late acknowledgement to a replacement bubble", async () => {
  let finish!: () => void;
  invoke.mockReturnValueOnce(new Promise<void>(resolve => { finish = resolve; }));
  const { rerender } = render(bubble(1));
  fireEvent.click(screen.getByText("這張看錯了"));
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "少聊這個" }).disabled).toBe(true);
  rerender(bubble(2));
  await act(async () => finish());
  expect(screen.getByText("私密話題 2")).toBeTruthy();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "少聊這個" }).disabled).toBe(false);
  invoke.mockRejectedValueOnce("這則搭話已失效");
  fireEvent.click(screen.getByText("少聊這個"));
  await screen.findByText("這則搭話已失效");
});

it("never offers feedback on manual descriptions or in studio and keeps plain dismissal neutral", () => {
  invoke.mockResolvedValue(undefined);
  const { rerender } = render(bubble(1, true));
  expect(screen.queryByText("少聊這個")).toBeNull();
  fireEvent.click(screen.getByText("私密話題 1"));
  rerender(bubble(2, false, true));
  expect(screen.queryByText("這張看錯了")).toBeNull();
  rerender(bubble(3));
  fireEvent.click(screen.getByText("私密話題 3"));
  expect(invoke).toHaveBeenCalledExactlyOnceWith("rate_remark", { id: "id-3", kind: null });
});
