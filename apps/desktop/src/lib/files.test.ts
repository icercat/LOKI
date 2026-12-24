import { describe, expect, it } from "vitest";
import { folderOf, nameOf, splitFiles, titleWords, withFiles } from "./files";

const WINDOWS = "C:\\Users\\a b\\AppData\\Roaming\\loki\\inbox\\c1\\報價 (2).pdf";
const UNIX = "/home/a/.loki/inbox/c1/notes.md";

describe("files in a message", () => {
  it("come back out the way they went in", () => {
    const { words, files } = splitFiles(withFiles("比較\n這兩份", [WINDOWS, UNIX]));
    expect(words).toBe("比較\n這兩份");
    expect(files).toEqual([
      { path: WINDOWS, name: "報價 (2).pdf" },
      { path: UNIX, name: "notes.md" },
    ]);
  });

  it("get words of their own when nothing was written", () => {
    expect(withFiles("  ", [UNIX])).toBe(`看看這個檔案\n@${UNIX}`);
    expect(withFiles("只有字", [])).toBe("只有字");
  });

  it.each([
    "@小明 你好",
    "看 @/home/a/inbox/x.md",
    "@/home/a/outbox/x.md",
    "@/home/a/inbox/",
    `@${UNIX}\n後面還有話`,
  ])("leaves %j to the user", (text) => {
    expect(splitFiles(text)).toEqual({ words: text, files: [] });
  });

  it("may be all there is", () => {
    expect(splitFiles(`@${UNIX}`)).toEqual({ words: "", files: [{ path: UNIX, name: "notes.md" }] });
  });
});

it.each([
  [`看看這個檔案 @${UNIX}`, "看看這個檔案"],
  ["看看這個檔案 @C:\\Users\\some…", "看看這個檔案"],
  ["看看這個檔案 @/Users/some/Lib…", "看看這個檔案"],
  ["看看這個檔案 @\\\\nas\\some…", "看看這個檔案"],
  ["比較這兩份報價單的付款條件和交期 @C:…", "比較這兩份報價單的付款條件和交期"],
  ["比較這兩份報價單的付款條件和交期 @…", "比較這兩份報價單的付款條件和交期"],
  ["寫信給 @小明…", "寫信給 @小明…"],
  ["讀 @/etc/hosts", "讀 @/etc/hosts"],
])("the title %j reads %j", (title, words) => expect(titleWords(title)).toBe(words));

it("takes a path apart on every system", () => {
  expect([nameOf(WINDOWS), folderOf("D:\\notes\\週末.md")]).toEqual(["報價 (2).pdf", "D:\\notes"]);
  expect([nameOf("/a.md"), folderOf("/a.md"), folderOf("a.md")]).toEqual(["a.md", "/", ""]);
});
