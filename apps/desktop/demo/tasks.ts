// Longer work: several steps before there is an answer.
import type { FileChange } from "../src/protocol/FileChange";
import type { Line, Tool } from "./script";

const NOTES = "D:\\notes";
const WEEKEND = `${NOTES}\\週末.md`;
/** As long as a site or a search takes. */
const AWAY_MS = 1_500;

const ui = (component: object): string => `\`\`\`ui\n${JSON.stringify(component)}\n\`\`\``;

const quiet = (name: string, values: Record<string, string>, output: string, takes = 700): Tool => ({
  name,
  arguments: values,
  asks: false,
  output,
  takes,
});

const CHANGE: FileChange = {
  path: WEEKEND,
  is_new: false,
  added: 5,
  removed: 1,
  diff: [
    " # 週末",
    " ",
    "-- 找個展覽看",
    "+- 10:30 街角攝影展，免費，看一小時",
    "+- 12:00 展場後面的麵店",
    "+- 13:30 陶藝市集，只收現金",
    " - 買貓砂",
    "@",
    " ## 帶著",
    " - 水壺",
    "+- 現金 1,000 元",
    "+- 雨傘，下午可能下雨",
    " ",
  ].join("\n"),
};

const PLAN = {
  type: "timeline",
  title: "週六",
  items: [
    { time: "10:30", title: "街角攝影展", note: "免費，人最少的時段" },
    { time: "12:00", title: "午餐", note: "展場後面的麵店" },
    { time: "13:30", title: "陶藝市集", note: "只收現金" },
  ],
};

export const TASKS: Line[] = [
  {
    match: /[\\/]inbox[\\/]/,
    tools: [quiet("read_file", { path: "{file}" }, "(the text of the file)")],
    reply: `{name} 讀完了，接下來要做什麼？\n\n${ui({
      type: "choices",
      options: ["整理重點", "列出要做的事", "改寫得短一點"],
    })}`,
  },
  {
    match: /整理進|整理到|寫進筆記/,
    tools: [
      quiet("web_search", { question: "台北這個週末有哪些展覽" }, "1. 週末展覽 https://weekend.example.com/taipei", AWAY_MS),
      quiet("read_web_page", { url: "https://weekend.example.com/taipei" }, "Three exhibitions this weekend.", AWAY_MS),
      quiet("read_web_page", { url: "https://market.example.org/pottery" }, "Cash only, from 13:30.", AWAY_MS),
      quiet("search_files", { text: "週末", folder: NOTES }, WEEKEND),
      quiet("read_file", { path: WEEKEND }, "# 週末\n\n- 找個展覽看\n- 買貓砂"),
      {
        name: "edit_file",
        arguments: { path: WEEKEND },
        asks: true,
        output: "changed",
        change: CHANGE,
      },
    ],
    reply: `寫進「週末.md」了。照這個順序走，兩個展都在步行範圍內。\n\n${ui(PLAN)}\n\n市集只收現金，我順手加進要帶的東西。`,
    denied: `好，筆記先不動。內容在這裡，要用再說。\n\n${ui(PLAN)}`,
  },
  {
    match: /只要免費|不要市集|改成週日/,
    tools: [quiet("read_web_page", { url: "https://weekend.example.com/free" }, "Two are free.", AWAY_MS)],
    reply: "只留免費的，就剩街角攝影展和河邊的裝置展，兩個走路 12 分鐘。要我改進筆記嗎？",
  },
];
