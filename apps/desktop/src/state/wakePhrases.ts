/** Spellings a local transcript can produce, also shown in Settings. */
export const wakeNames: readonly string[] = Object.freeze([
  "Loki", "Lo Ki", "Lo Key", "Low Key", "Lowkey", "Low-key", "洛Key", "洛 Key", "洛Ki", "洛 Ki",
  "洛基", "洛奇", "洛琪", "洛吉", "洛姬", "洛克", "洛磯", "洛矶", "洛機", "洛机",
  "洛琦", "洛棋", "洛祺", "洛綺", "洛绮", "洛崎", "洛齊", "洛齐",
  "落基", "落奇", "落琪", "落吉", "落磯", "落矶",
  "羅基", "罗基", "羅奇", "罗奇", "羅琪", "罗琪", "羅吉", "罗吉",
]);

const builtIn = new Set(wakeNames.map(name => name.toLowerCase()));
const greetings = ["喂", "餵", "嘿", "嗨", "哈囉", "哈啰", "哈嘍", "哈喽", "hey", "hi", "hello"];

// These are also ordinary words or surnames. Only accept specific ASR mistakes,
// never a custom name or the entire list of Loki spellings after one of them.
export const wakeMishearings: readonly string[] = Object.freeze([
  "黑洛基", "黑落基", "黑洛奇", "黑落奇", "黑洛琪", "黑loki", "黑lo ki",
  "魏洛基", "魏落基", "魏洛奇", "魏loki",
  "威洛基", "威洛奇", "唯洛基", "唯洛奇", "嗐洛基", "嗐洛奇",
  // Whole clips from the local Taiwanese voice at three speeds. Do not
  // interpret 拍/魏/黑 as general prefixes for arbitrary aliases.
  "魏洛琪", "魏洛吉", "拍落基", "黑裸旗", "黑羅奇", "黑罗奇",
  "黑邏輯", "黑逻辑", "黑落吉", "黑洛吉",
  "為loki", "为loki", "喂邏輯", "喂逻辑", "喂陸基", "喂陆基",
  "維錄吉", "维录吉",
]);
const misheard = new Set(wakeMishearings);
const weakPrefixes = new Set([...misheard].map(phrase => phrase.charAt(0)));
const prefixes = [...greetings, ...weakPrefixes];
// Only these whole ASR outputs, never "快樂" or "Key" on their own.
const observed = /^(?:快樂|快乐|hello) ?(?:key|ki)$/;
const uncertain = /^(?:(?:快樂|快乐)(?:奇|琪|基|雞|鸡)|(?:黑|嘿|喂|嗨|hey) ?(?:locky|lowki)|(?:哈囉|哈啰|哈喽|哈嘍) ?key|(?:well|wait),? ?loki)$/;
export type WakeMatch = "sure" | "maybe" | "none";

const invalidName = "每個別名請用 2 到 8 個中文字或 2 到 16 個英文字母，以逗號或換行分隔。";
const nameOnly = "請只填名字，不要加喚醒詞或指令。";
const command = /^(?:請|请|快|去|不要|幫|帮|開|开|關|关|說|说|查)|幫我|帮我|給我|给我|打開|打开|[開开關关][燈灯機机]|停止|暫停|暂停|開始|开始|啟動|启动|執行|执行|刪除|删除|搜尋|搜索|播放|錄音|录音|重啟|重启|退出|取消|閉嘴|闭嘴|醒醒|念出|唸出/;
const englishCommand = /^(?:stop|start|open|close|run|delete|shutdown|restart|play|pause|cancel|exit|quit|help|wake|listen|record|execute|please|ignore|speak|mute|unmute)/;

function checkNames(parts: string[]): { names: string[]; error: string } {
  const unique = new Map<string, string>();
  for (const part of parts) {
    // Check before trim so tabs, line separators and zero-width marks cannot disappear.
    if (typeof part !== "string" || /[^A-Za-z\p{Unified_Ideograph} 　]/u.test(part)) {
      return { names: [], error: invalidName };
    }
    const name = part.trim();
    if (!name) continue;
    const key = name.toLowerCase();
    if (prefixes.some(prefix => key.startsWith(prefix)) || command.test(key) || englishCommand.test(key)) {
      return { names: [], error: nameOnly };
    }
    if (!/^(?:\p{Unified_Ideograph}{2,8}|[a-z]{2,16})$/u.test(key)) {
      return { names: [], error: invalidName };
    }
    if (!unique.has(key)) unique.set(key, name);
    if (unique.size > 12) return { names: [], error: "最多可以設定 12 個不同的喚醒別名。" };
  }
  return { names: [...unique.values()], error: "" };
}

export function parseWakeAliases(input: string): { names: string[]; error: string } {
  return checkNames(input.split(/\r?\n|[,，]/));
}

function single(line: string, aliases: Set<string>): WakeMatch {
  if (observed.test(line) || line === "“嘿”loki" || line === "「嘿」loki") return "sure";
  if (uncertain.test(line)) return "maybe";
  const prefix = prefixes.find(word => line.startsWith(word));
  if (!prefix) return "none";
  const name = line.slice(prefix.length).trimStart().replace(/^[,，、.!?。！？~～] */, "");
  const exact = misheard.has(prefix + name) ||
    (greetings.includes(prefix) && (builtIn.has(name) || aliases.has(name)));
  return exact ? "sure" : "none";
}

// ASR sometimes concatenates ten calls with no word boundaries. Every character
// must belong to a whole call or to punctuation between calls. No substring match.
export function wakeMatch(text: string, custom: string[] = [], requireRepeat = false): WakeMatch {
  if (typeof text !== "string" || text.length > 192 ||
      /[^A-Za-zＡ-Ｚａ-ｚ\p{Unified_Ideograph} 　,，、.。!！?？~～“”「」-]/u.test(text)) return "none";
  const line = text.replace(/[Ａ-Ｚａ-ｚ]/g, c => String.fromCharCode(c.charCodeAt(0) - 0xfee0))
    .toLowerCase().replaceAll("　", " ").trim().replace(/ +/g, " ").replace(/(?:\.\.\.|[,，、.!?。！？~～])$/, "").trimEnd();
  const aliases = new Set(checkNames(custom).names.map(name => name.toLowerCase()));
  const whole = single(line, aliases);
  if (whole !== "none") return requireRepeat ? "none" : whole;
  // Walk reachable word boundaries. Bound the work even for ambiguous custom names.
  const starts = new Set([0]);
  for (const start of starts) {
    for (let end = start + 3; end <= Math.min(line.length, start + 26); ++end) {
      if (single(line.slice(start, end), aliases) === "none") continue;
      if (end === line.length && start > 0) return "sure";
      const rest = line.slice(end).replace(/^ *[,，、.!?。！？~～]? */, "");
      if (rest) starts.add(line.length - rest.length);
    }
  }
  return "none";
}

export function isWake(text: string, custom?: string[]): boolean {
  return wakeMatch(text, custom) === "sure";
}
