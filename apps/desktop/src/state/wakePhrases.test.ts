import { describe, expect, it } from "vitest";
import { isWake, parseWakeAliases, wakeMatch, wakeMishearings, wakeNames } from "./wakePhrases";

describe("isWake", () => {
  it("matches a run of complete calls, including merged Mandarin and English mishearings", () => {
    const transcript = "快樂Key，快樂Key快樂Key快樂Key快樂Key快樂Key快樂KeyHello KeyHello Key快樂Key";
    for (const text of [transcript, "Hey Loki. Hey Loki.", "快樂 keyHELLO key", "嘿洛奇！喂洛基", "喂小奇嘿小奇"]) {
      expect(wakeMatch(text, ["小奇"], true), text).toBe("sure");
      expect(isWake(text + "開燈", ["小奇"])).toBe(false);
      expect(isWake("請" + text, ["小奇"])).toBe(false);
    }
    for (const text of ["快樂Key", "快樂 Key", "快乐Ｋｅｙ", "Hello Key", "HelloKey", "Hello Loki!", "Hey, low-key.", "“嘿”Loki。"]) {
      expect(isWake(text)).toBe(true);
      expect(wakeMatch(text, [], true)).toBe("none");
    }
    for (const text of ["快樂", "Hello Kitty", "Hey Lucky!", "Hey Lucky Hey Lucky", "快樂Key，打開檔案，Hello Key",
      "Hello Keyboard", "Hello", "Key", "你好快樂Key", "快樂Key\nHello Key", "快樂Key".repeat(100)]) {
      expect(wakeMatch(text), text).toBe("none");
    }
    expect(wakeMatch("快樂琪")).toBe("maybe");
    expect(wakeMatch("快樂琪 快樂琪")).toBe("sure");
  });
  it("only accepts the exact local ASR mishearings as complete calls", () => {
    for (const phrase of wakeMishearings) {
      expect(isWake(phrase), phrase).toBe(true);
      expect(isWake(phrase + "打開檔案")).toBe(false);
      expect(isWake("我剛剛說" + phrase)).toBe(false);
    }
    expect(isWake("拍小奇", ["小奇"])).toBe(false);
  });
  it("keeps the original phrases and accepts Mandarin speech punctuation", () => {
    for (const text of [
      "喂，洛基！", "嘿 Loki", "Hey, Loki!", "喂洛姬", "喂洛克", "黑落基", "黑洛基", "黑 Loki", "魏洛基", "喂落基",
      "喂!Loki!", "嘿！洛奇～", "嘿，洛奇。", "喂！Ｌｏｋｉ！", "　ＨＥＹ， ＬＯＫＩ。　", "餵！ 洛奇！",
      "嗨洛奇", "黑，洛奇！", "魏洛奇", "喂落奇", "嘿洛琦", "哈囉，洛棋", "哈啰洛琪", "哈喽罗奇",
      "餵洛吉", "喂羅基", "喂罗基", "嘿洛磯", "嘿洛矶", "Hi Lo Ki", "HEY, low key!", "嘿洛Key", "嗨 洛 KEY",
    ]) {
      expect(isWake(text), text).toBe(true);
    }
  });

  it("requires a greeting for every name displayed in Settings", () => {
    for (const name of wakeNames) {
      expect(isWake(name), name).toBe(false);
      expect(isWake("喂！" + name), name).toBe(true);
    }
  });

  it("rejects commands, quoted speech, longer sentences and unlikely combinations", () => {
    for (const text of [
      "", "Loki", "洛基", "你剛剛說喂洛基嗎", "hey look", "嘿", "Hey Loki, stop", "落基", "黑落基山脈", "魏洛基你好",
      "你說嘿！洛奇～", "「喂!Loki!」", "喂！洛奇！打開音樂", "嘿洛奇幫我開燈", "喂！洛奇～你在嗎",
      "嘿！洛。奇", "喂!Lo!ki!", "喂！洛 奇", "黑洛克", "魏洛磯", "黑 Low Key", "Hey, low key great",
      "喂<em>洛奇</em>", "喂**洛奇**", "嘿[洛奇]", "喂LoKi", "嘿！Ｌｏｋｉ！ stop", "喂" + " ".repeat(500) + "洛奇",
    ]) {
      expect(isWake(text), text).toBe(false);
    }
  });

  it("does not discard controls, invisible separators or joiners", () => {
    for (const hidden of ["\0", "\n", "\r", "\t", "\u00a0", "\u200b", "\u200c", "\u200d", "\u2028", "\u202e", "\u2060", "\ufeff", "\ufe0f"]) {
      for (const text of [hidden + "喂洛奇", "喂！" + hidden + "洛奇", "嘿洛" + hidden + "奇", "嘿洛奇" + hidden]) {
        expect(isWake(text)).toBe(false);
      }
    }
  });

  it("accepts a custom name only after a clear greeting and checks raw arrays too", () => {
    const custom = ["小奇", "Nova"];
    for (const text of ["嘿！小奇～", "喂小奇", "Hi, NOVA!", "餵 nova"]) {
      expect(isWake(text, custom), text).toBe(true);
      expect(isWake(text), text).toBe(false);
    }
    for (const text of ["小奇", "Nova", "黑小奇", "魏 Nova", "喂小奇開燈", "hey Nova, stop", "嘿喂小奇"]) {
      expect(isWake(text, custom), text).toBe(false);
    }
    expect(isWake("嘿打開音樂", ["打開音樂"])).toBe(false);
    expect(isWake("hey stop", ["stop"])).toBe(false);
    expect(isWake("喂小奇", ["小.*"])).toBe(false);
  });
});

describe("parseWakeAliases", () => {
  it("trims names, ignores empty entries and keeps the first spelling", () => {
    expect(parseWakeAliases("　小奇 ， Nova\r\n小奇, nova,\n 阿奇 ")).toEqual({ names: ["小奇", "Nova", "阿奇"], error: "" });
    expect(parseWakeAliases("  ,，\n")).toEqual({ names: [], error: "" });
    expect(parseWakeAliases("一二三四五六七八,abcdefghijklmnop")).toEqual({
      names: ["一二三四五六七八", "abcdefghijklmnop"], error: "",
    });
  });

  it("counts distinct names and rejects an oversized list as a whole", () => {
    const names = Array.from("甲乙丙丁戊己庚辛壬癸子丑", c => "小" + c);
    expect(parseWakeAliases([...names, "小甲"].join(","))).toEqual({ names, error: "" });
    const tooMany = [...names, "小寅"];
    expect(parseWakeAliases(tooMany.join("\n"))).toEqual({ names: [], error: expect.any(String) });
    expect(parseWakeAliases(tooMany.join("\n")).error).not.toBe("");
    expect(isWake("嘿小寅", tooMany)).toBe(false);
  });

  it("rejects invalid entries without saving a partial list", () => {
    for (const bad of [
      "奇", "A", "一二三四五六七八九", "abcdefghijklmnopq", "洛Key", "小 奇", "Az2", "小奇！", ".*", "(小奇|Nova)",
      "喂小奇", "嘿洛奇", "黑洛奇", "HeyNova", "hi nova", "幫我開燈", "小奇關機", "打开音乐", "停止", "STOP", "shutdown",
      "<b>Nova</b>", "小\u200d奇", "Nova\t", "\ufeff小奇", "小奇\rNova",
    ]) {
      const result = parseWakeAliases("阿奇," + bad);
      expect(result.names, bad).toEqual([]);
      expect(result.error, bad).not.toBe("");
    }
  });
});
