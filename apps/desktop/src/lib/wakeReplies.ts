// The only wake payload shared with Quick is the index of a fixed response.
export const wakeReplies: readonly string[] = Object.freeze([
  "我在！",
  "嗯？找我嗎？",
  "來啦，怎麼了？",
  "在呢，想聊什麼？",
  "到！今天有什麼任務？",
  "叫我呀？",
  "有聽到，怎麼啦？",
  "我在這兒！",
]);

/** Keep the same index and visible reply. A wake never waits on translation. */
export const japaneseWakeReplies: readonly string[] = Object.freeze([
  "はーい！",
  "ん？ 呼んだ？",
  "はいはーい、どうしたの？",
  "いるよ。何の話をしよっか？",
  "はいっ！ 今日の任務は何かな？",
  "ボクのこと、呼んだ？",
  "聞こえてるよ。どうしたの？",
  "ここにいるよ！",
]);

export function nextWakeReply(previous: number): number {
  const count = wakeReplies.length;
  if (previous < 0 || previous >= count) return 0;
  return (previous + 1 + Math.floor(Math.random() * (count - 1))) % count;
}
