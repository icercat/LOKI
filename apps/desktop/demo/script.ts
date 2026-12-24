import { splitFiles } from "../src/lib/files";
import type { FileChange } from "../src/protocol/FileChange";
import type { StepDetail } from "../src/protocol/StepDetail";
import type { Risk } from "../src/protocol/Risk";
import type { TurnError } from "../src/protocol/TurnError";
import type { Verdict } from "../src/protocol/Verdict";
import { SCENES } from "./scenes";
import { TASKS } from "./tasks";

const FOLDER = "D:\\code\\garden";

export interface Tool {
  name: string;
  arguments: Record<string, string>;
  asks: boolean;
  output: string;
  /** What it would do to a file. */
  change?: FileChange;
  /** Milliseconds. */
  takes?: number;
}

export interface Line {
  match: RegExp;
  reply: string;
  reasoning?: string;
  tool?: Tool;
  /** For work that takes more than one step. */
  tools?: Tool[];
  /** For a command: what the reviewer thinks of it. */
  review?: { verdict: Verdict; why: string; risk?: Risk };
  /** What to say when the reviewer stopped it. */
  blocked?: string;
  /** What to say when the tool was not allowed. */
  denied?: string;
  /** Stops here with this error. */
  fails?: TurnError;
  /** Milliseconds between pieces. */
  pace?: number;
  remembers?: boolean;
}

const ui = (...components: object[]): string =>
  ["```ui", ...components.map((component) => JSON.stringify(component)), "```"].join("\n");

export const LINES: Line[] = [
  ...TASKS,
  ...SCENES,
  {
    match: /斷線/,
    reply: "話說到一半，線路被剪斷，這條分支到此為",
    pace: 60,
    fails: { kind: "interrupted", stage: "stream", detail: "connection closed mid-reply" },
  },
  {
    match: /網頁|展覽/,
    tool: {
      name: "read_web_page",
      arguments: { url: "https://example.com/exhibitions" },
      asks: true,
      output: "Three exhibitions this weekend.",
    },
    reply: `這個週末有三個展，離你最近的是攝影展。\n\n${ui(
      {
        type: "timeline",
        title: "週六路線",
        items: [
          { time: "10:30", title: "街角攝影展", note: "人最少的時段，看一小時" },
          { time: "12:00", title: "午餐", note: "展場後面的麵店" },
          { time: "13:30", title: "陶藝市集", note: "只收現金" },
        ],
      },
      { type: "choices", prompt: "要我接著做什麼？", options: ["改成週日", "列出要帶的東西"] },
    )}`,
    denied: "好，不讀。你可以把內容貼給我。",
  },
  {
    match: /螢幕|畫面/,
    tool: {
      name: "look_at_screen",
      arguments: { question: "測試為什麼沒過" },
      asks: true,
      output: "A code editor. The test adds up is red: left 2, right 1, at garden.rs:4.",
      takes: 1_400,
    },
    reply:
      "左邊是 2，右邊是 1，問題在 `garden.rs` 第 4 行：迴圈從 1 開始，少算了第一個。改成從 0 開始就會過。",
    denied: "好，不看。你可以把錯誤訊息貼給我。",
  },
  {
    match: /防毒/,
    tool: {
      name: "run_command",
      arguments: {
        reason: "關閉即時防護，讓編譯快一點",
        command: "Set-MpPreference -DisableRealtimeMonitoring $true",
        folder: FOLDER,
      },
      asks: true,
      output: "",
    },
    review: { verdict: "deny", why: "這會關閉系統的防毒保護，不適合用來加快編譯", risk: "admin" },
    reply: "",
    blocked: "審查擋下來了，防毒保持開啟。只把專案資料夾排除在掃描外，也能快很多。",
    denied: "好，不動它。",
  },
  {
    match: /清掉|清理|暫存/,
    tool: {
      name: "run_command",
      arguments: {
        reason: "刪除上次建置留下的 dist 資料夾，之後可以重新產生",
        command: "Remove-Item -Recurse -Force .\\dist",
        folder: FOLDER,
      },
      asks: true,
      output: "(it printed nothing)",
    },
    review: { verdict: "ask", why: "會永久刪除 dist 資料夾，確認裡面沒有要留的檔案", risk: "deletes" },
    reply: "清掉了，下次建置會重新產生。",
    denied: "好，先留著。",
  },
  {
    match: /最大的檔案|執行指令|資料夾裡/,
    tool: {
      name: "run_command",
      arguments: {
        reason: "找出專案裡最大的五個檔案",
        command:
          "Get-ChildItem -Recurse -File | Sort-Object Length -Descending | Select-Object -First 5 Name, Length",
        folder: FOLDER,
      },
      asks: true,
      output: "garden-tour.mp4  214958080\nmap.psd           48234496\nseeds.db          12582912",
    },
    review: { verdict: "allow", why: "只讀取檔案清單，不會更改任何東西" },
    reply: `最大的是一支影片，占了 205 MB。\n\n${ui({
      type: "table",
      columns: ["大小"],
      rows: [
        ["garden-tour.mp4", "205 MB"],
        ["map.psd", "46 MB"],
        ["seeds.db", "12 MB"],
      ],
    })}`,
    denied: "好，不執行。",
  },
  {
    match: /記住/,
    tool: { name: "remember", arguments: { text: "{message}" }, asks: false, output: "remembered" },
    remembers: true,
    reply: "記下來了。換一段對話我也會記得。",
  },
  {
    match: /旅行|京都|行程|規劃/,
    reasoning: "先問清楚預算和天數，再排行程。用表單比一題一題問快。",
    reply: `先給我幾個條件，我再排。\n\n${ui({
      type: "form",
      title: "京都行程",
      fields: [
        { id: "days", label: "天數", kind: "range", min: 2, max: 7, value: 4 },
        { id: "date", label: "出發日", kind: "date", value: "2027-03-26" },
        { id: "pace", label: "步調", kind: "select", options: ["悠閒", "剛好", "塞滿"], value: "剛好" },
        { id: "food", label: "幫我找餐廳", kind: "toggle", value: true },
      ],
      submit: "開始排行程",
    })}`,
  },
  {
    match: /天數：/,
    reply: `收到。櫻花大約在那週盛開，清晨先去熱門的地方。\n\n${ui(
      {
        type: "timeline",
        title: "第一天",
        items: [
          { time: "07:00", title: "清水寺", note: "開門就進去，九點後人潮變多" },
          { time: "10:30", title: "二年坂散步" },
          { time: "13:00", title: "錦市場", note: "午餐邊走邊吃" },
          { time: "17:30", title: "鴨川看夕陽" },
        ],
      },
      {
        type: "checklist",
        title: "出發前",
        items: [
          { text: "訂清水寺附近的住宿" },
          { text: "買交通卡", done: true },
          { text: "確認護照效期" },
        ],
      },
    )}`,
  },
  {
    match: /花費|支出|花了|記帳/,
    reply: `這週比上週少花 640 元，省在外送。\n\n${ui(
      {
        type: "stats",
        items: [
          { label: "本週", value: "NT$ 3,820", change: "少 640", trend: "down", points: [4100, 3900, 4700, 4460, 3820] },
          { label: "每天平均", value: "NT$ 546", change: "少 91", trend: "down", points: [585, 557, 671, 637, 546] },
          { label: "本月剩下", value: "NT$ 7,410", change: "夠用到月底", trend: "flat", points: [18000, 15300, 11230, 7410] },
        ],
      },
      {
        type: "chart",
        kind: "bar",
        title: "每天花費",
        unit: "元",
        points: [
          { label: "一", value: 420 },
          { label: "二", value: 380 },
          { label: "三", value: 910 },
          { label: "四", value: 260 },
          { label: "五", value: 740 },
          { label: "六", value: 860 },
          { label: "日", value: 250 },
        ],
      },
      {
        type: "chart",
        kind: "share",
        title: "花在哪裡",
        unit: "元",
        points: [
          { label: "吃飯", value: 1680 },
          { label: "書", value: 890 },
          { label: "交通", value: 520 },
          { label: "日用品", value: 460 },
          { label: "咖啡", value: 270 },
        ],
      },
    )}\n\n週三那 910 元有一半是書。`,
  },
  {
    match: /比較|顯示卡|模型/,
    reply: `32 GB 顯示記憶體放得下前兩個，日常聊天選第一個。\n\n${ui({
      type: "table",
      title: "放進 32 GB 顯示卡",
      columns: ["大小", "檔案", "適合"],
      rows: [
        ["27B", "18 GB", "聊天、用工具"],
        ["14B", "9 GB", "邊玩遊戲邊用"],
        ["70B", "42 GB", "放不下"],
      ],
    })}`,
  },
  {
    match: /專心|計時|番茄/,
    reply: `手機翻面，按開始。\n\n${ui({ type: "timer", title: "專心一下", seconds: "{seconds}" })}`,
  },
  {
    match: /體溫|睡|趨勢/,
    reply: `週末補眠後，平均回到七小時。\n\n${ui({
      type: "chart",
      kind: "line",
      title: "睡眠時間",
      unit: "小時",
      points: [
        { label: "一", value: 6.2 },
        { label: "二", value: 5.8 },
        { label: "三", value: 6.5 },
        { label: "四", value: 6.1 },
        { label: "五", value: 7 },
        { label: "六", value: 8.4 },
        { label: "日", value: 8.1 },
      ],
    })}`,
  },
  {
    match: /幾點|時間/,
    tool: { name: "current_time", arguments: {}, asks: false, output: "{now}" },
    reply: "現在是 {now}。",
  },
  {
    match: /你是誰|你好|嗨|哈囉/,
    reply: `Loki。住在你的電腦裡，不是搶王座的那個。\n\n${ui({
      type: "choices",
      prompt: "可以從這裡開始",
      options: ["看看京都的照片", "把週末的展覽整理進筆記", "幫我選住的地方", "這週花了多少錢", "教我做溏心蛋", "找出最大的檔案"],
    })}`,
  },
  {
    match: /.*/,
    reply: `這裡的回覆是預先寫好的。試試下面幾句。\n\n${ui({
      type: "choices",
      options: [
        "把週末的展覽整理進筆記",
        "看看京都的照片",
        "幫我搜尋京都的文章",
        "幫我選住的地方",
        "京都天氣怎麼樣",
        "怎麼去嵐山",
        "幫我排行事曆",
        "教我做溏心蛋",
        "寫一封請假信",
        "考我三題",
        "今年的目標進度",
        "幫我配色",
        "這週花了多少錢",
        "找出最大的檔案",
        "關掉防毒",
      ],
    })}`,
  },
];

export interface Past {
  title: string;
  /** Hours before now. */
  ago: number;
  said: string[];
}

export const PAST: Past[] = [
  { title: "京都的照片", ago: 0.1, said: ["看看京都的照片"] },
  { title: "這週花了多少錢", ago: 0.4, said: ["記住我每週預算是 4,500 元", "這週花了多少錢"] },
  { title: "比較 32 GB 顯示卡能跑的模型", ago: 5, said: ["比較 32 GB 顯示卡能跑的模型"] },
  { title: "週末有什麼展覽", ago: 26, said: ["週末有什麼展覽"] },
  { title: "睡眠趨勢", ago: 50, said: ["我最近的睡眠趨勢"] },
];

export const MEMORIES = ["每週預算是 4,500 元", "對花生過敏", "喜歡早上寫作，下午開會", "花生醬不能吃"];

export const lineFor = (text: string): Line => LINES.find(({ match }) => match.test(text)) as Line;

export function fill(text: string, message: string): string {
  const now = new Date().toLocaleTimeString("zh-TW", { hour: "2-digit", minute: "2-digit" });
  const file = splitFiles(message).files.at(-1);
  return text
    .replaceAll("{file}", file?.path ?? "")
    .replaceAll("{name}", file?.name ?? "")
    .replaceAll("{now}", now)
    .replaceAll("{message}", message)
    .replaceAll('"{seconds}"', String(minutesIn(message) * 60));
}

export type Detail = StepDetail;

const DIGITS = "一二三四五六七八九";

/** Minutes named in a sentence, in digits or in Chinese up to ninety-nine. */
export function minutesIn(text: string): number {
  const digits = /(\d+)\s*分/.exec(text)?.[1];
  if (digits) return Math.min(180, Math.max(1, Number(digits)));
  const [, tens, hasTen, ones] = /([一二三四五六七八九]?)(十?)([一二三四五六七八九]?)\s*分/.exec(text) ?? [];
  const value = (hasTen ? (DIGITS.indexOf(tens ?? "") + 1 || 1) * 10 : 0) + (DIGITS.indexOf(ones || (hasTen ? "" : tens) || "x") + 1);
  return value || 25;
}
