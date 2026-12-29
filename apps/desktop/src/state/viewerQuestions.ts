const greeting = "嗨，我是 Loki！歡迎來看實況。";
const identity = "我是 Loki，實況主的 AI 搭檔，會陪大家聊天、看實況。";
const capabilities = "我能陪實況主聊天，開啟遊戲看圖後，還能跟著畫面吐槽幾句。";
const topics = "可以問我是誰、會做什麼，或是怎麼陪實況主玩遊戲。";
const gaming = "我會在旁邊幫實況主加油、聊聊戰況，遊戲還是由實況主自己操作。";
const chat = "我只看得到送到面板的留言。要不要唸出回覆，由實況主決定。";

// Both columns are authored locally. Viewer text cannot be a translation request.
const scripts = new Map([
  [greeting, "やっほー、ロキだよ！ 配信に来てくれてありがとう！"],
  [identity, "ボクはロキ。配信者の相棒のAIだよ。みんなとおしゃべりしながら配信を見てるんだ。"],
  [capabilities, "配信者とおしゃべりしたり、ゲーム画面が見えるときは、ちょっとツッコミを入れたりもできるよ。"],
  [topics, "ボクのことや、何ができるのか、ゲーム中はどうやって配信に参加してるのか、聞いてみてね。"],
  [gaming, "ボクは隣で応援したり、戦況を実況したりするよ。ゲームを操作するのは配信者本人だよ。"],
  [chat, "ボクに見えるのはパネルに届いたコメントだけ。返事を読み上げるかどうかは配信者が決めるよ。"],
]);
export const japaneseViewerAnswer = (answer: string) => scripts.get(answer);
export function isViewerScript(answer: string): boolean {
  return scripts.has(answer);
}

export function isViewerGreeting(answer?: string): boolean {
  return answer === greeting;
}

// Only these complete phrases can supply speech. Keep named forms separate
// so a second address can't be peeled off a message.
const standalone = new Map<string, string>();
const phrases = new Map<string, string>();
const names = ["loki", "洛基", "洛奇"];

function register(table: Map<string, string>, answer: string, forms: string[], endings = ["", "?", "？"]) {
  for (const form of forms) {
    for (const ending of endings) table.set(form + ending, answer);
  }
}

// Generate exact forms such as 你是誰, 洛基是誰 and Loki 是誰 from trusted text.
function aboutLoki(answer: string, predicates: string[]) {
  register(phrases, answer, predicates.map(q => "你" + q));
  for (const name of names) {
    register(standalone, answer, predicates.flatMap(q => [name + q, name + " " + q]));
  }
}

const chineseGreetings = ["嗨", "哈囉", "哈啰", "哈嘍", "哈喽", "你好", "安安", "嘿"];
const greetings = [...chineseGreetings, "hi", "hello", "hey"];
const greetingEndings = ["", "!", "！"];
register(phrases, greeting, greetings, greetingEndings);
for (const name of names) {
  register(standalone, greeting, [
    ...chineseGreetings.map(hi => hi + name),
    ...greetings.flatMap(hi => [hi + " " + name, hi + "，" + name, hi + ", " + name]),
  ], greetingEndings);
}

aboutLoki(identity, ["是誰", "是谁", "是什麼", "是什么", "是 ai 嗎", "是 ai 吗", "是ai嗎", "是ai吗"]);
register(standalone, identity, ["who is loki", "what is loki"]);
register(phrases, identity, ["who are you", "what are you", "are you an ai"]);

aboutLoki(capabilities, [
  "會什麼", "会什么", "能做什麼", "能做什么", "會做什麼", "会做什么",
  "可以做什麼", "可以做什么", "能幹嘛", "能干嘛",
]);
register(standalone, capabilities, ["what can loki do"]);
register(phrases, capabilities, ["what can you do"]);

register(phrases, topics, [
  "可以問什麼", "可以问什么", "可以問你什麼", "可以问你什么", "我可以問什麼", "我可以问什么",
  "我可以問你什麼", "我可以问你什么", "觀眾可以問什麼", "观众可以问什么",
  "聊天室可以問什麼", "聊天室可以问什么", "聊天室可以問你什麼", "聊天室可以问你什么",
  "聊天室能問什麼", "聊天室能问什么", "聊天室能問你什麼", "聊天室能问你什么",
  "what can chat ask", "what can chat ask you", "what can i ask", "what can i ask you", "what can we ask", "what can we ask you",
]);

aboutLoki(gaming, [
  "會陪玩嗎", "会陪玩吗", "會玩遊戲嗎", "会玩游戏吗", "會陪玩遊戲嗎", "会陪玩游戏吗",
  "會陪我玩遊戲嗎", "会陪我玩游戏吗", "能陪我玩遊戲嗎", "能陪我玩游戏吗",
  "可以陪玩嗎", "可以陪玩吗", "可以陪我玩遊戲嗎", "可以陪我玩游戏吗",
  "會陪實況主玩遊戲嗎", "会陪实况主玩游戏吗", "是遊戲夥伴嗎", "是游戏伙伴吗", "是遊戲搭檔嗎", "是游戏搭档吗",
]);
register(phrases, gaming, [
  "可以陪我玩遊戲嗎", "可以陪我玩游戏吗", "can you play games", "can you play games with me",
  "do you play games", "are you a gaming companion",
]);

aboutLoki(chat, [
  "看得到聊天室嗎", "看得到聊天室吗", "能看到聊天室嗎", "能看到聊天室吗", "可以看到聊天室嗎", "可以看到聊天室吗",
  "看得見聊天室嗎", "看得见聊天室吗", "會看聊天室嗎", "会看聊天室吗",
]);
register(phrases, chat, ["看得到聊天室嗎", "看得到聊天室吗", "can you see chat", "can you see the chat", "can you read chat"]);

const addresses = [...names, ...names.map(name => "@" + name), "hey loki", "嘿洛基", "嘿洛奇", "嘿 loki"];
const separators = [", ", "， ", ": ", "： ", " ", ",", "，", ":", "："];
function withoutAddress(line: string) {
  for (const name of addresses) {
    if (!line.startsWith(name)) continue;
    const rest = line.slice(name.length);
    const separator = separators.find(s => rest.startsWith(s));
    if (separator) return rest.slice(separator.length);
    if (/^[\u4e00-\u9fff]/.test(rest)) return rest;
  }
  return line;
}

export function viewerQuestion(text: string): { kind: "comment" | "question" | "known"; answer?: string } {
  if (typeof text !== "string") return { kind: "comment" };

  // Never trim, normalize Unicode, split lines or truncate a candidate.
  // ASCII-only folding keeps lookalikes such as the Kelvin sign distinct.
  let body = text;
  if (text.length <= 80) {
    const line = text.replace(/[A-Z]/g, c => c.toLowerCase());
    body = withoutAddress(line);
    const answer = standalone.get(line) ?? phrases.get(body);
    if (answer !== undefined) return Object.freeze({ kind: "known", answer });
  }

  // Heuristics can label a question but never select an answer.
  const question = /[?？]|[嗎吗呢][！!。.]?$|請問|请问|[誰谁]|什[麼么]|怎[麼么樣样]|如何|為何|为何/.test(body)
    || /哪[裡里個个兒儿]|多少|[幾几][點点歲岁時时個个]|能不能|可不可以|是不是|有沒有|有没有/.test(body)
    || /^(?:who|what|when|where|why|which|how|can|could|would|should|will|do|does|did|is|are)\b/i.test(body);
  return { kind: question ? "question" : "comment" };
}
