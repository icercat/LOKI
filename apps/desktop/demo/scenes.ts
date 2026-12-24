// One line for each kind of thing Loki can lay out in a reply.
import type { Line } from "./script";

const ui = (...components: object[]): string =>
  ["```ui", ...components.map((component) => JSON.stringify(component)), "```"].join("\n");

export const SCENES: Line[] = [
  {
    match: /搜尋|找.*(資料|文章|餐廳|咖啡)|查一下/,
    reply: `找到六篇，前兩篇最實用。\n\n${ui({
      type: "results",
      items: [
        {
          title: "京都賞楓，避開人潮的七個時段",
          url: "https://example.com/kyoto/autumn",
          date: "2026 年 11 月",
          text: "清晨六點半到八點人最少。嵐山建議從渡月橋北側進竹林，走到底再折返，可以避開大部分旅行團。",
          src: "web:bamboo",
        },
        {
          title: "市場裡值得排隊的五個攤位",
          url: "https://travel.example.org/market",
          date: "2026 年 9 月",
          text: "十點前到，串燒和醃菜最齊。多數攤位只收現金，週三有一半公休。",
          src: "web:market",
        },
        {
          title: "一間只有八個座位的抹茶店",
          url: "https://notes.example.net/matcha",
          text: "不接受訂位，下午三點後通常不用等。和菓子每天換，賣完就關門。",
          src: "web:matcha",
        },
        {
          title: "京都行程.md",
          source: "文件/旅行",
          date: "上週修改",
          text: "第二天早上去嵐山，下午回市區。旅館在車站北口，走路七分鐘。",
        },
        {
          title: "老街點燈的時間表",
          url: "https://example.com/lights",
          text: "冬季五點半亮燈，十點熄燈。雨天照常。",
        },
        {
          title: "嵐電一日券怎麼買最划算",
          url: "https://travel.example.org/tram",
          text: "搭三趟以上就回本，車站自動售票機可以刷卡。",
        },
      ],
    })}\n\n你存的行程和第一篇的時段對得上，可以直接照走。`,
  },
  {
    match: /照片|相片|圖片/,
    tool: {
      name: "read_web_page",
      arguments: { url: "https://example.com/kyoto-in-spring" },
      asks: true,
      output: "Kyoto in spring.\n\nPictures on this page, for the photos component:\nweb:pagoda ...",
    },
    reply: `挑了六張，從清晨到晚上。\n\n${ui({
      type: "photos",
      title: "京都的一天",
      items: [
        { src: "web:pagoda", caption: "清晨的山邊，霧還沒散" },
        { src: "web:bamboo", caption: "竹林，八點前幾乎沒有人" },
        { src: "web:market", caption: "市場的串燒和醃菜" },
        { src: "web:matcha", caption: "下午茶，抹茶配和菓子" },
        { src: "web:river", caption: "河邊的夕陽" },
        { src: "web:street", caption: "老街點燈後最好拍" },
      ],
    })}\n\n想避開人潮，竹林和山邊排在同一個早上。`,
    denied: "好，不讀。你也可以把照片放進開放給我的資料夾。",
  },
  {
    match: /住的地方|住宿|旅館|飯店/,
    reply: `兩個人住三晚，我會選町屋：離車站近，也有廚房。\n\n${ui({
      type: "compare",
      title: "京都住宿",
      items: [
        {
          name: "整棟町屋",
          price: "NT$ 4,200",
          text: "每晚，兩人",
          src: "web:townhouse",
          good: ["走到車站 6 分鐘", "有廚房和洗衣機"],
          bad: ["樓梯很陡"],
          pick: true,
        },
        {
          name: "日式旅館",
          price: "NT$ 6,800",
          text: "每晚，含早晚餐",
          src: "web:room",
          good: ["有庭園和溫泉", "晚餐在房間吃"],
          bad: ["晚上六點前要入住"],
        },
        {
          name: "商務旅館",
          price: "NT$ 2,600",
          text: "每晚，兩人",
          src: "web:hotel",
          good: ["最便宜", "可以晚入住"],
          bad: ["房間只有 14 平方公尺"],
        },
      ],
    })}`,
  },
  {
    match: /^選「/,
    reply: `好，就這間。入住那週的房價會漲，建議這週訂。\n\n${ui({
      type: "choices",
      options: ["京都天氣怎麼樣", "怎麼去嵐山", "幫我排行事曆"],
    })}`,
  },
  {
    match: /天氣|下雨|溫度/,
    reply: `週末放晴，週五帶傘。\n\n${ui({
      type: "weather",
      place: "京都",
      now: 14,
      sky: "partly",
      text: "傍晚轉涼，加一件薄外套",
      days: [
        { label: "今天", low: 7, high: 16, sky: "partly", rain: 10 },
        { label: "週五", low: 9, high: 13, sky: "rain", rain: 80 },
        { label: "週六", low: 6, high: 17, sky: "sun", rain: 0 },
        { label: "週日", low: 8, high: 20, sky: "sun", rain: 0 },
        { label: "週一", low: 11, high: 19, sky: "cloud", rain: 30 },
      ],
    })}`,
  },
  {
    match: /怎麼去|怎麼到|路線|搭車/,
    reply: `搭 07:40 那班，到竹林時還沒什麼人。\n\n${ui({
      type: "route",
      title: "到嵐山竹林",
      legs: [
        { mode: "walk", from: "住處", to: "京都車站", start: "07:30", end: "07:36", note: "從北口進站" },
        { mode: "train", name: "嵯峨野線", from: "京都", to: "嵯峨嵐山", start: "07:40", end: "07:56" },
        { mode: "walk", from: "嵯峨嵐山", to: "竹林", start: "07:56", end: "08:06" },
      ],
    })}`,
  },
  {
    match: /行事曆|月曆|哪一天|日期/,
    reply: `那個月還有兩個週末空著。選一天，我幫你排牙醫。\n\n${ui({
      type: "calendar",
      month: "2027-03",
      days: [
        { date: "2027-03-05", label: "交報告" },
        { date: "2027-03-12", end: "2027-03-14", label: "爸媽來訪" },
        { date: "2027-03-26", end: "2027-03-29", label: "京都" },
      ],
      pick: true,
    })}`,
  },
  {
    match: /^\d+ 月 \d+ 日$/,
    reply: "好，{message}。早上十點還是下午三點？",
  },
  {
    match: /溏心蛋|食譜|怎麼做|怎麼煮|教我做/,
    reply: `六分半是關鍵，其他都可以隨意。\n\n${ui({
      type: "steps",
      title: "溏心蛋",
      items: [
        { title: "水煮滾", text: "水要蓋過蛋兩公分，加一匙鹽。" },
        { title: "放蛋，煮六分半", text: "蛋從冰箱直接下鍋，前兩分鐘輕輕攪動，蛋黃會在正中間。", seconds: 390 },
        { title: "冰水泡五分鐘", text: "馬上停止加熱，殼也比較好剝。", seconds: 300 },
        { title: "泡醬油一晚", text: "醬油、味醂和水各一份，蓋過蛋就好。" },
      ],
    })}`,
  },
  {
    match: /請假信|寫一封|草稿|回信/,
    reply: ui({
      type: "draft",
      to: "主管",
      subject: "3 月 26 日至 29 日請假",
      text: "您好：\n\n我想在 3 月 26 日（五）到 29 日（一）請假四天。\n\n手上的報告會在 24 日前交出，請假期間由同事代理。緊急的事可以傳訊息給我，我每天晚上會看一次。\n\n謝謝。",
      options: ["短一點", "語氣輕鬆一點", "改成英文"],
    }),
  },
  {
    match: /^短一點/,
    reply: ui({
      type: "draft",
      to: "主管",
      subject: "3 月 26 日至 29 日請假",
      text: "您好：\n\n3 月 26 日到 29 日我想請假四天，報告會在 24 日前交出，期間由同事代理。\n\n謝謝。",
      options: ["語氣輕鬆一點", "改成英文"],
    }),
  },
  {
    match: /考我|測驗|出題/,
    reply: ui({
      type: "quiz",
      title: "日文敬語",
      items: [
        {
          prompt: "在店裡請人稍等，怎麼說最合適？",
          options: ["待って", "少々お待ちください", "待っている"],
          answer: "少々お待ちください",
          why: "「少々」比「ちょっと」正式，店員和客人都能用。",
        },
        {
          prompt: "「食べる」的尊敬語是哪一個？",
          options: ["いただく", "召し上がる", "食べます"],
          answer: "召し上がる",
          why: "「いただく」是說自己吃的時候用的。",
        },
        {
          prompt: "離開餐廳時對店家說什麼？",
          options: ["ごちそうさまでした", "いただきます", "お邪魔します"],
          answer: "ごちそうさまでした",
          why: "「いただきます」是開動前說的。",
        },
      ],
    }),
  },
  {
    match: /目標|進度/,
    reply: `跑步已經達成，日文還不到一半。\n\n${ui({
      type: "progress",
      title: "目標進度",
      items: [
        { label: "跑步", value: 500, max: 500, unit: "公里" },
        { label: "看書", value: 14, max: 24, unit: "本" },
        { label: "存錢", value: 82000, max: 120000, unit: "元" },
        { label: "日文 N3", value: 45 },
      ],
    })}`,
  },
  {
    match: /配色|顏色|色票/,
    reply: `從那張老街的照片取的色，淺色當底，燈籠的黃只用在按鈕。\n\n${ui({
      type: "colors",
      title: "點燈的老街",
      items: [
        { name: "底色", hex: "#f4efe6" },
        { name: "燈籠", hex: "#f2b84b" },
        { name: "暮色", hex: "#c98f7a" },
        { name: "石板", hex: "#5f6b7a" },
        { name: "木頭", hex: "#2b2420" },
      ],
    })}`,
  },
];
