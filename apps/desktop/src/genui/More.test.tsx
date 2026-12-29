import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Components } from "./Components";
import { type Fetch, PictureSource } from "./pictures";
import { readComponent } from "./validate";

// The test page has no layout, so nothing would ever come into sight.
vi.stubGlobal("IntersectionObserver", undefined);
afterEach(cleanup);

const here: Fetch = async (src) => {
  if (src.includes("gone")) throw new Error("no_picture");
  return { url: `data:image/jpeg;base64,${btoa(src)}`, width: 400, height: 300 };
};

let shown = 0;
const show = async (value: object, isLive = true, fetch = here, onSend = vi.fn(async () => true)) => {
  const component = readComponent(JSON.stringify(value));
  if (!component) throw new Error("not a component");
  const id = `more-${++shown}`;
  const view = (
    <PictureSource value={fetch}>
      <Components id={id} components={[component]} isOpen={false} isLive={isLive} onSend={onSend} />
    </PictureSource>
  );
  await act(async () => void render(view));
  return { onSend, view };
};
const button = (name: string | RegExp) => screen.getByRole("button", { name }) as HTMLButtonElement;
const press = (name: string | RegExp) => act(async () => void fireEvent.click(button(name)));

const album = {
  type: "photos",
  items: ["一", "二", "三"].map((caption, at) => ({ src: `web:${at}`, caption })),
};

it("leafs through a pile, with the keyboard too", async () => {
  await show(album);
  expect(screen.getByText("1 / 3")).toBeTruthy();
  await press("下一張");
  expect(screen.getByText("二")).toBeTruthy();
  fireEvent.keyDown(button("二"), { key: "ArrowLeft" });
  fireEvent.keyDown(button("一"), { key: "ArrowLeft" });
  expect(screen.getByText("3 / 3")).toBeTruthy();
  // One that lies below comes to the top first.
  await press("一");
  expect(screen.getByText("1 / 3")).toBeTruthy();
});

it("flicks the top photo away, and does not open it by mistake", async () => {
  await show(album);
  const top = button("一");
  fireEvent.pointerDown(top, { button: 0, clientX: 200, clientY: 10 });
  fireEvent.pointerMove(top, { buttons: 1, clientX: 90, clientY: 10 });
  fireEvent.pointerUp(top, { clientX: 90, clientY: 10 });
  fireEvent.click(top, { detail: 1 });
  expect(screen.getByText("2 / 3")).toBeTruthy();
  // The keyboard is not part of the drag.
  fireEvent.click(button("一"), { detail: 0 });
  expect(screen.getByText("1 / 3")).toBeTruthy();
});

it("lets go of a photo that was released somewhere else", async () => {
  await show(album);
  const top = button("一");
  fireEvent.pointerDown(top, { button: 0, clientX: 200, clientY: 10 });
  fireEvent.pointerMove(top, { buttons: 0, clientX: 20, clientY: 10 });
  fireEvent.pointerMove(top, { buttons: 0, clientX: 10, clientY: 10 });
  expect(top.style.translate).toBe("");
  expect(screen.getByText("1 / 3")).toBeTruthy();
});

it("keeps the keyboard on the photo on top", async () => {
  await show(album);
  button("一").focus();
  fireEvent.keyDown(button("一"), { key: "ArrowRight" });
  expect(document.activeElement).toBe(button("二"));
});

it("spreads a pile, and remembers it", async () => {
  const { view } = await show(album);
  await press("攤開照片");
  expect(screen.getByText("3 張照片")).toBeTruthy();
  cleanup();
  await act(async () => void render(view));
  expect(button("疊起照片")).toBeTruthy();
});

it("leaves out a photo that is gone, and says so when all are", async () => {
  await show({ type: "photos", items: [{ src: "web:gone" }, { src: "web:1", caption: "河" }] });
  expect(screen.getAllByRole("button")).toHaveLength(1);
  cleanup();
  await show({ type: "photos", layout: "stack", items: [{ src: "web:gone" }, { src: "web:1", caption: "河" }] });
  expect(screen.getAllByRole("button")).toHaveLength(1);
  cleanup();
  await show({ type: "photos", items: [{ src: "web:gone" }] });
  expect(screen.getByText("照片無法顯示")).toBeTruthy();
});

it("never loads a picture from an address the model wrote", async () => {
  const fetch = vi.fn(here);
  await show({ type: "photos", items: [{ src: "https://x.example/gone.png" }] }, true, fetch);
  expect(fetch).toHaveBeenCalledWith("https://x.example/gone.png", false);
  expect(document.querySelector("img")).toBeNull();
});

it("sends the one that was picked, once", async () => {
  const { onSend } = await show({ type: "compare", items: [{ name: "町屋", pick: true }, { name: "旅館" }] });
  const [, second] = screen.getAllByRole("button", { name: "選這個" });
  await act(async () => void fireEvent.click(second as HTMLElement));
  expect(onSend.mock.calls).toEqual([["選「旅館」"]]);
  expect(button("選這個").disabled).toBe(true);
});

it("goes through steps, and back", async () => {
  await show({ type: "steps", items: [{ title: "煮水", seconds: 60 }, { title: "放蛋" }] });
  await press(/開始計時/);
  expect(button(/暫停計時/)).toBeTruthy();
  await press("下一步");
  // It goes on in sight, and the keyboard is at the next step.
  expect(button(/煮水/).textContent).toContain("01:00");
  expect(document.activeElement).toBe(button("完成"));
  await press("完成");
  expect(screen.getByText("完成")).toBeTruthy();
  await press(/煮水/);
  expect(button(/暫停計時/)).toBeTruthy();
});

it("sends a changed draft along with the wish", async () => {
  const { onSend } = await show({ type: "draft", text: "您好", options: ["短一點"] });
  fireEvent.change(screen.getByLabelText("草稿"), { target: { value: "哈囉" } });
  await press("短一點");
  expect(onSend).toHaveBeenCalledWith("短一點\n\n哈囉");
  expect(document.querySelector('[data-update-dirty="true"]')).toBeNull();
});

it("protects draft edits even on older replies and lets the reader restore or discard them", async () => {
  const { view, onSend } = await show({ type: "draft", text: "原稿" }, false);
  const draft = () => screen.getByLabelText<HTMLTextAreaElement>("草稿");
  const dirty = () => document.querySelector('[data-update-dirty="true"]') !== null;
  expect(dirty()).toBe(false);
  fireEvent.change(draft(), { target: { value: "新版" } });
  expect(dirty()).toBe(true);
  fireEvent.change(draft(), { target: { value: "原稿" } });
  expect(dirty()).toBe(false);
  fireEvent.change(draft(), { target: { value: "" } });
  cleanup();
  render(view);
  expect(draft().value).toBe("");
  expect(dirty()).toBe(true);
  await press("放棄修改");
  expect(draft().value).toBe("原稿");
  expect(dirty()).toBe(false);
  expect(onSend).not.toHaveBeenCalled();
});

it("keeps a failed draft and protects newer edits made while a retry is pending", async () => {
  let finish!: (ok: boolean) => void;
  const send = vi.fn(() => new Promise<boolean>((resolve) => { finish = resolve; }));
  const { view } = await show({ type: "draft", text: "原稿", options: ["縮短"] }, true, here, send);
  const draft = () => screen.getByLabelText<HTMLTextAreaElement>("草稿");
  fireEvent.change(draft(), { target: { value: "第一版" } });
  fireEvent.click(button("縮短"));
  await act(async () => finish(false));
  expect(document.querySelector('[data-update-dirty="true"]')).toBeTruthy();
  fireEvent.click(button("縮短"));
  fireEvent.change(draft(), { target: { value: "第二版" } });
  cleanup();
  render(view);
  await act(async () => finish(true));
  expect(draft().value).toBe("第二版");
  expect(document.querySelector('[data-update-dirty="true"]')).toBeTruthy();
  await press("放棄修改");
  expect(draft().value).toBe("第一版");
  expect(document.querySelector('[data-update-dirty="true"]')).toBeNull();
});

it("offers free days only", async () => {
  const { onSend } = await show({
    type: "calendar",
    month: "2027-03",
    days: [{ date: "2027-03-12", end: "2027-03-14", label: "爸媽" }],
    pick: true,
  });
  expect(button("3 月 13 日，爸媽").disabled).toBe(true);
  await press("3 月 19 日");
  expect(onSend).toHaveBeenCalledWith("3 月 19 日");
});

it("counts what was answered right", async () => {
  const items = ["甲", "乙"].map((prompt) => ({ prompt, options: ["對", "錯"], answer: "對" }));
  await show({ type: "quiz", items });
  await press("對");
  await press("下一題");
  await press("錯");
  expect(screen.getByText("答案是「對」")).toBeTruthy();
  await press("看結果");
  expect(screen.getByText(/答對/).textContent).toBe("答對 1 / 2 題");
});

it("names every share, with the small ones together", async () => {
  const points = [50, 20, 10, 8, 6, 4, 2].map((value, at) => ({ label: `項${at}`, value }));
  await show({ type: "chart", kind: "share", points });
  expect(screen.getByText("其他").parentElement?.textContent).toBe("其他66%");
  expect(screen.getAllByRole("listitem")).toHaveLength(6);
});

it("measures a journey past midnight", async () => {
  const legs = [
    { mode: "train", from: "A", to: "B", start: "23:30", end: "00:10" },
    { mode: "walk", from: "B", to: "C", start: "00:10", end: "00:20" },
  ];
  await show({ type: "route", legs });
  expect(screen.getByText("全程 50 分")).toBeTruthy();
});

it("gives no journey time across time zones", async () => {
  const legs = [
    { mode: "train", from: "A", to: "B", start: "08:00", end: "09:00" },
    { mode: "flight", from: "B", to: "C", start: "11:00", end: "12:00" },
  ];
  await show({ type: "route", legs });
  expect(screen.queryByText(/全程/)).toBeNull();
  expect(screen.getByText("飛機")).toBeTruthy();
});

it("rounds a goal down, and never by one too many", async () => {
  const items = [29, 57, 99.6].map((value) => ({ label: `目標 ${value}`, value }));
  await show({ type: "progress", items });
  expect(["29%", "57%", "99%"].map((text) => screen.queryByText(text) !== null)).toEqual([true, true, true]);
});

it("gives the keyboard back to the photo that was seen last", async () => {
  await show(album);
  await press("一");
  fireEvent.keyDown(screen.getByRole("button", { name: "關閉" }), { key: "ArrowRight" });
  await press("關閉");
  expect(document.querySelector("dialog")).toBeNull();
  expect(document.activeElement).toBe(button("二"));
});

it("names the site that a result really leads to", async () => {
  const items = [
    { title: "銀行", url: "https://www.evil.example/login", source: "bank.example" },
    { title: "筆記", source: "文件" },
    { title: "壞的", url: "javascript:alert(1)" },
  ];
  await show({ type: "results", items });
  expect(screen.getByText("evil.example")).toBeTruthy();
  expect(screen.queryByText(/bank/)).toBeNull();
  expect(screen.getByText("文件")).toBeTruthy();
  expect(screen.getAllByRole("link")).toHaveLength(1);
});

it("shows a few results first", async () => {
  await show({ type: "results", items: Array.from({ length: 8 }, (_, at) => ({ title: `第 ${at} 篇` })) });
  expect(screen.getAllByRole("heading")).toHaveLength(5);
  await press("再看 3 筆");
  expect(screen.getAllByRole("heading")).toHaveLength(8);
  expect(document.activeElement?.textContent).toBe("第 5 篇");
});

it("shows the icon of a site, and holds a place for a picture", async () => {
  const asked: string[] = [];
  let bring = () => {};
  const slow: Fetch = async (src) => {
    asked.push(src);
    if (src === "icon:example.org") throw new Error("no_picture");
    if (src === "web:1") await new Promise<void>((resolve) => (bring = resolve));
    return here(src, false);
  };
  const items = [
    { title: "一", url: "https://www.example.com/a", src: "web:1" },
    { title: "二", url: "https://example.org/b" },
    { title: "三", source: "文件" },
  ];
  await show({ type: "results", items }, true, slow);
  expect(asked.sort()).toEqual(["icon:example.com", "icon:example.org", "web:1"]);
  expect(document.querySelectorAll(".result-icon img")).toHaveLength(1);
  expect(document.querySelectorAll(".result-icon svg")).toHaveLength(2);
  expect(document.querySelectorAll(".result-picture .glint")).toHaveLength(1);
  await act(async () => bring());
  expect(document.querySelectorAll(".result-picture img")).toHaveLength(1);
  expect(document.querySelector(".glint")).toBeNull();
});

it("keeps a long address whole, and leaves out one that is too long", async () => {
  const long = `https://example.com/?a=${"a".repeat(600)}&id=7`;
  const items = [{ title: "長", url: long }, { title: "太長", url: long + "b".repeat(2_000) }];
  await show({ type: "results", items });
  expect(screen.getAllByRole("link").map((link) => link.getAttribute("href"))).toEqual([long]);
});
