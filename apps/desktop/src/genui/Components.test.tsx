import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useLoki } from "../state/store";
import { Components } from "./Components";
import { splitReply } from "./parse";
import type { Component } from "./types";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

let shown = 0;
const show = (component: object, isLive = true, onSend = vi.fn(async () => true)) => {
  const [part] = splitReply(`\`\`\`ui\n${JSON.stringify(component)}\n\`\`\`\n`);
  const components: Component[] = part?.kind === "ui" ? part.components : [];
  render(<Components id={`test-${++shown}`} components={components} isOpen={false} isLive={isLive} onSend={onSend} />);
  return onSend;
};

const button = (name: string | RegExp) =>
  screen.getByRole("button", { name }) as HTMLButtonElement;

it("sends the chosen option once", async () => {
  const onSend = show({ type: "choices", options: ["改成週日", "不用"] });
  await act(async () => fireEvent.click(button("改成週日")));
  fireEvent.click(button("不用"));
  expect(onSend.mock.calls).toEqual([["改成週日"]]);
});

it("lets a choice be made again when the message was not taken", async () => {
  show({ type: "choices", options: ["好"] }, true, vi.fn(async () => false));
  await act(async () => fireEvent.click(button("好")));
  expect(button("好").disabled).toBe(false);
});

it("sends a form as one readable message", async () => {
  const onSend = show({
    type: "form",
    fields: [
      { id: "d", label: "天數", kind: "range", min: 2, max: 8, value: 4 },
      { id: "n", label: "備註", kind: "text" },
      { id: "f", label: "找餐廳", kind: "toggle" },
    ],
    submit: "排行程",
  });
  fireEvent.click(screen.getByRole("switch", { name: "找餐廳" }));
  await act(async () => fireEvent.click(button("排行程")));
  expect(onSend).toHaveBeenCalledWith("天數：4\n找餐廳：是");
  expect(screen.getByText("已送出")).toBeTruthy();
});

it("clears the update guard only when all form fields match their displayed defaults or are discarded", () => {
  const onSend = show({
    type: "form",
    fields: [
      { id: "n", label: "備註", value: "原文" },
      { id: "f", label: "找餐廳", kind: "toggle" },
      { id: "d", label: "天數", kind: "range", min: 1, max: 10, value: 50 },
    ],
  });
  const note = screen.getByLabelText<HTMLInputElement>("備註");
  const toggle = screen.getByRole("switch");
  const dirty = () => document.querySelector('[data-update-dirty="true"]') !== null;
  expect(dirty()).toBe(false);
  fireEvent.click(toggle);
  expect(dirty()).toBe(true);
  fireEvent.change(note, { target: { value: "" } });
  fireEvent.click(toggle);
  expect(dirty()).toBe(true);
  fireEvent.change(note, { target: { value: "原文" } });
  expect(dirty()).toBe(false);
  fireEvent.change(note, { target: { value: "新版" } });
  fireEvent.click(toggle);
  fireEvent.click(button("放棄修改"));
  expect(note.value).toBe("原文");
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(dirty()).toBe(false);
  expect(onSend).not.toHaveBeenCalled();
});

it("protects an unconfirmed form through a failed send and clears it on acceptance", async () => {
  let finish!: (ok: boolean) => void;
  const send = vi.fn(() => new Promise<boolean>((resolve) => { finish = resolve; }));
  show({ type: "form", fields: [{ id: "n", label: "備註" }] }, true, send);
  const note = screen.getByLabelText<HTMLInputElement>("備註");
  const form = note.closest("form")!;
  fireEvent.change(note, { target: { value: "尚未送出" } });
  fireEvent.click(button("送出"));
  expect(form.dataset.updateDirty).toBe("true");
  expect(screen.queryByText("已送出")).toBeNull();
  await act(async () => finish(false));
  expect(note.value).toBe("尚未送出");
  expect(form.dataset.updateDirty).toBe("true");
  fireEvent.click(button("送出"));
  await act(async () => finish(true));
  expect(screen.getByText("已送出")).toBeTruthy();
  expect(form.dataset.updateDirty).toBe("false");
});

it("keeps unsent edits protected in another conversation until discarded or deleted", () => {
  const before = useLoki.getState();
  const conversation = { id: "a", title: "", created_at: 1, updated_at: 1 };
  const fields = [{ id: "n", label: "備註", kind: "text" as const, options: [] }];
  const form = <Components id="background" components={[{ type: "form", fields }]}
    isOpen={false} isLive onSend={vi.fn()} />;
  const note = () => screen.getByLabelText<HTMLInputElement>("備註");
  const dirty = () => document.querySelector('[data-update-dirty="true"]');
  try {
    useLoki.setState({ openId: "a", conversations: [conversation] });
    const view = render(form);
    fireEvent.change(note(), { target: { value: "保留內容" } });
    view.unmount();
    useLoki.setState({ openId: "b" });
    expect(dirty()?.textContent).toBe("");
    useLoki.setState({ openId: "a" });
    const reopened = render(form);
    expect(note().value).toBe("保留內容");
    fireEvent.click(button("放棄修改"));
    expect(dirty()).toBeNull();
    fireEvent.change(note(), { target: { value: "再次編輯" } });
    reopened.unmount();
    useLoki.setState({ openId: "b" });
    expect(dirty()).toBeTruthy();
    useLoki.setState({ conversations: [] });
    expect(dirty()).toBeNull();
  } finally {
    useLoki.setState(before);
  }
});

it("shows older replies as settled", () => {
  show({ type: "choices", options: ["好"] }, false);
  show({ type: "checklist", items: ["帶傘"] }, false);
  show({ type: "form", fields: [{ id: "n", label: "備註" }] }, false);
  expect(button("好").disabled).toBe(true);
  expect((screen.getByRole("checkbox") as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByLabelText("備註").closest("fieldset")?.disabled).toBe(true);
});

it("ticks a list in the view only", () => {
  const onSend = show({ type: "checklist", items: [{ text: "帶傘" }, { text: "帶錢", done: true }] });
  expect(screen.getByText("1 / 2")).toBeTruthy();
  fireEvent.click(screen.getByRole("checkbox", { name: "帶傘" }));
  expect(screen.getByText("2 / 2")).toBeTruthy();
  expect(onSend).not.toHaveBeenCalled();
});

it("counts down, pauses and starts over", () => {
  vi.useFakeTimers();
  show({ type: "timer", seconds: 3 });
  const clock = () => screen.getByRole("timer").textContent;
  fireEvent.click(button("開始"));
  act(() => void vi.advanceTimersByTime(1_000));
  fireEvent.click(button("暫停"));
  act(() => void vi.advanceTimersByTime(5_000));
  expect(clock()).toBe("00:02");
  fireEvent.click(button("繼續"));
  act(() => void vi.advanceTimersByTime(2_500));
  expect(screen.getByText("時間到")).toBeTruthy();
  fireEvent.click(button("重設"));
  expect(clock()).toBe("00:03");
});

it("reads a chart's values from the keyboard", () => {
  show({
    type: "chart",
    unit: "元",
    points: [
      { label: "一", value: 1 },
      { label: "二", value: 2 },
    ],
  });
  const last = screen.getByRole("img", { name: "二 2 元" });
  expect(last.getAttribute("tabindex")).toBe("0");
  fireEvent.keyDown(last, { key: "ArrowLeft" });
  expect(screen.getByRole("img", { name: "一 1 元" }).getAttribute("tabindex")).toBe("0");
});

it("survives any id the model picks for a field", async () => {
  const onSend = show({ type: "form", fields: [{ id: "constructor", label: "名字", value: "小明" }] });
  await act(async () => fireEvent.click(button("送出")));
  expect(onSend).toHaveBeenCalledWith("名字：小明");
});

it("sends the value a slider shows", async () => {
  const field = { id: "d", label: "天數", kind: "range", min: 1, max: 10, value: 50 };
  const onSend = show({ type: "form", fields: [field] });
  await act(async () => fireEvent.click(button("送出")));
  expect(onSend).toHaveBeenCalledWith("天數：10");
});

it("keeps a timer going while its conversation is closed", () => {
  vi.useFakeTimers();
  const timer = <Components id="kept" components={[{ type: "timer", seconds: 60 }]} isOpen={false} isLive onSend={vi.fn()} />;
  render(timer);
  fireEvent.click(button("開始"));
  cleanup();
  vi.advanceTimersByTime(20_000);
  render(timer);
  expect(screen.getByRole("timer").textContent).toBe("00:40");
});
