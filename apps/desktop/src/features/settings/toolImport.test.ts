import { afterEach, describe, expect, it, vi } from "vitest";
import { parseToolImport, readToolFiles } from "./toolImport";

const markdown = (name = "hello-world", body = "# Hello") =>
  "---\nname: " + name + "\ndescription: 示範技能\n---\n" + body;
const skill = { name: "hello-world", description: "示範技能", body: "# Hello", enabled: false };
const docs = { name: "docs", url: "https://mcp.example.com/mcp", enabled: false, tools: [] };
const parse = (value: unknown) => parseToolImport(JSON.stringify(value));
const fromServer = (fields: Record<string, unknown>) => parse({ mcpServers: { docs: fields } });
const file = (name: string, text: string, path = "") => {
  const result = new File([text], name);
  Object.defineProperty(result, "webkitRelativePath", { value: path });
  return result;
};

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("SKILL.md", () => {
  it("keeps Markdown as data and ignores nested OpenClaw metadata", () => {
    const body = "# 示範\n\n{baseDir}/scripts/example.sh\n\n---\n\n第二段";
    const text = [
      "\ufeff---", "name: 'hello-world' # 備註", "description: \"說明：A # B\"",
      "metadata:", "  openclaw:", "    name: ignored", "    requires:", "      bins: [node]",
      "    install: [{kind: brew}]", "user-invocable: true", "---", "", body, "",
    ].join("\n").replaceAll("\n", "\r\n");
    expect(parseToolImport(text, "example/SKILL.md")).toEqual({
      skills: [{ ...skill, description: "說明：A # B", body }], servers: [],
    });
  });

  it.each([
    ["單行說明 # note", "單行說明"],
    ["'It''s a test'", "It's a test"],
    ['"A \\"quoted\\" phrase"', 'A "quoted" phrase'],
    ["第一行\n  第二行 # 註解", "第一行 第二行"],
    [">-\n  第一行\n  第二行", "第一行 第二行"],
    ["|\n  第一行\n  第二行", "第一行 第二行"],
  ])("reads supported string scalars %s", (input, expected) => {
    const text = markdown().replace("示範技能", input);
    expect(parseToolImport(text).skills[0]?.description).toBe(expected);
  });

  it("fails clearly on malformed or ambiguous frontmatter", () => {
    for (const text of [
      "# Missing", "---\nname: missing\ndescription: test", "---\nname: a\n---\nbody",
      "---\ndescription: test\n---\nbody", markdown().replace("name:", "name: x\nname:"),
      markdown().replace("示範技能", "!custom test"), markdown().replace("示範技能", "*ref"),
      markdown().replace("示範技能", '"unterminated'), markdown().replace("示範技能", "[a, b]"),
      markdown().replace("description:", "command-dispatch: tool\ndescription:"), markdown().replace("示範技能", "# 只有註解"),
      markdown("valid", "  \n"), markdown("valid", "\0"),
    ]) {
      expect(() => parseToolImport(text, "SKILL.md")).toThrow(/[\u4e00-\u9fff]/);
    }
  });

  it("preserves valid names and rejects invalid ones without renaming", () => {
    const name = "a_0-" + "a".repeat(20);
    expect(parseToolImport(markdown(name)).skills[0]?.name).toBe(name);
    for (const invalid of ["A", "9abc", "_tag", "abc!", "with space", "測試", name + "x", "ab\u200bc"]) {
      expect(() => parseToolImport(markdown(invalid))).toThrow(/名稱/);
      expect(() => parse({ mcpServers: { [invalid]: { url: docs.url } } })).toThrow(/名稱/);
    }
  });

  it("leaves indented Markdown intact and only reads top-level name and description", () => {
    const body = "    marked as code\n\n    second paragraph";
    const text = markdown("hello-world", body).replace("description:", "metadata: {openclaw: {always: true}}\ndescription:");
    expect(parseToolImport(text).skills[0]?.body).toBe(body);
    expect(() => parseToolImport(markdown().replace("description:", "metadata:\n  description:"))).toThrow(/說明/);
    expect(() => parse({ skills: [{ ...skill, description: "two\nlines" }] })).toThrow(/單行/);
  });

  it("measures description characters and body bytes independently", () => {
    const description = "😀".repeat(300);
    const body = "字".repeat(5_461) + "!";
    expect(parse({ skills: [{ ...skill, description, body }] }).skills[0]).toEqual({ ...skill, description, body });
    expect(() => parse({ skills: [{ ...skill, description: description + "字" }] })).toThrow(/300/);
    expect(() => parseToolImport(markdown("valid", body + "x"))).toThrow(/16,384/);
    expect(() => parse({ skills: [{ ...skill, description: " " }] })).toThrow(/說明/);
    expect(() => parse({ skills: [{ ...skill, body: true }] })).toThrow(/內容/);
  });
});

describe("MCP and Loki catalogs", () => {
  it("accepts the Claude and OpenClaw maps and never discovers or enables on import", () => {
    const network = vi.fn();
    vi.stubGlobal("fetch", network);
    vi.stubGlobal("WebSocket", network);
    const expected = { servers: [docs], skills: [] };
    expect(fromServer({ type: "http", url: docs.url })).toEqual(expected);
    expect(parse({ mcp: { servers: { docs: {
      transport: "streamable-http", url: docs.url, enabled: true, requestTimeoutMs: 15_000,
      toolFilter: { include: ["read"] },
    } } } })).toEqual(expected);
    expect(parse({
      skills: [{ ...skill, enabled: true }],
      servers: [{ ...docs, enabled: true, tools: [{ name: "old", description: "old", parameters: { old: true } }] }],
    })).toEqual({ skills: [skill], servers: [docs] });
    expect(network).not.toHaveBeenCalled();
  });

  it("accepts explicit loopback HTTP and public HTTPS addresses", () => {
    for (const url of [
      "http://localhost:3000/mcp", "http://127.0.0.1/mcp", "http://LOCALHOST:8080", "http://[::1]:9090/mcp",
      docs.url, "https://8.8.8.8:8443/mcp", "https://[2606:4700:4700::1111]/mcp",
    ]) {
      expect(fromServer({ url }).servers).toEqual([{ ...docs, url }]);
    }
  });

  it("rejects credentials, query strings, fragments and non-public destinations", () => {
    for (const url of [
      "/mcp", "//example.com/mcp", "https:example.com", "http://example.com", "http://localhost.example.com",
      "http://127.0.0.2", "http://127.1", "http://2130706433", "http://0177.0.0.1", "http://127.0.0.1:0",
      "http://127.example.com", "http://[::]", "https://localhost", "https://127.0.0.1", "https://10.1.1.1",
      "https://172.16.0.1", "https://192.168.1.2", "https://169.254.169.254", "https://100.64.1.1",
      "https://[fc00::1]", "https://[fe80::1]", "https://[::ffff:127.0.0.1]", "https://[2001:db8::1]",
      "https://router.local", "https://internal", "https://printer.lan", "https://0x7f000001",
      "https://name:secret@example.com", "https://@example.com", docs.url + "?key=secret",
      docs.url + "?", docs.url + "#", docs.url + "#secret", "https://ex\nample.com", "https://example.com\\mcp",
      "file:///tmp/mcp", "ws://localhost:3000", "javascript:void(0)", "not a URL",
    ]) {
      expect(() => fromServer({ url }), url).toThrow(/HTTP/);
    }
    expect(() => fromServer({ url: docs.url + "字".repeat(1_400) })).toThrow(/4,096/);
  });

  it("rejects executable, authenticated or unsupported transports with a safe HTTP alternative", () => {
    for (const fields of [
      { command: "node", args: ["script.js"] }, { type: "stdio" }, { transport: "sse" },
      { type: "http", transport: "custom" }, { headers: { Authorization: "private-token" } },
      { env: { TOKEN: "private-token" } }, { cwd: "workspace" }, { auth: "private-token" },
    ]) {
      expect(() => fromServer({ url: docs.url, ...fields })).toThrow(/Streamable HTTP/);
      expect(() => parse({ servers: [{ ...docs, ...fields }] })).toThrow(/Streamable HTTP/);
    }
    expect(() => fromServer({ command: "private-token" })).toThrow(/HTTP/);
    expect(() => parse({ mcpServers: { docs: "node test.js" } })).toThrow(/HTTP/);
    expect(() => parse({ mcp: { servers: { docs }, headers: {} } })).toThrow(/HTTP/);
    expect(() => parse({ env: { TOKEN: "private-token" }, servers: [docs] })).toThrow(/HTTP/);
    expect(() => fromServer({ headers: { authorization: "private-token" } })).not.toThrow(/private-token/);
  });

  it("rejects repeated names, including duplicate escaped keys that JSON.parse would hide", () => {
    expect(() => parse({ skills: [skill, skill] })).toThrow(/重複/);
    expect(() => parse({ skills: [{ ...skill, name: docs.name }], servers: [docs] })).toThrow(/重複/);
    expect(() => parse({ servers: [docs, docs] })).toThrow(/重複/);
    const duplicate = '{"mcpServers":{"docs":{"url":"https://a.example"},"\\u0064ocs":{"url":"https://b.example"}}}';
    expect(() => parseToolImport(duplicate)).toThrow(/重複/);
    expect(() => parseToolImport('{"mcpServers": {"__proto__":{"url":"https://a.example"}}}')).toThrow(/名稱/);
    expect(parse({ skills: [{ ...skill, body: '{"x": 1, "x": 2}' }] }).skills).toHaveLength(1);
  });

  it("enforces catalog limits and reports invalid JSON in Traditional Chinese", () => {
    const skills = Array.from({ length: 16 }, (_, i) => ({ ...skill, name: "s" + i }));
    const servers = Array.from({ length: 8 }, (_, i) => ({ ...docs, name: "m" + i }));
    expect(parse({ skills, servers })).toEqual({ skills, servers });
    expect(() => parse({ skills: [...skills, skill] })).toThrow(/16/);
    expect(() => parse({ servers: [...servers, docs] })).toThrow(/8/);
    for (const bad of ["{", "null", "[]", "{}", '{"servers":{}}', '{"mcpServers":[]}']) {
      expect(() => parseToolImport(bad)).toThrow(/[\u4e00-\u9fff]/);
    }
  });
});

describe("readToolFiles", () => {
  it("reads only SKILL.md in folders, plus individually selected JSON files", async () => {
    const script = file("postinstall.js", "ignored", "skills/one/postinstall.js");
    const manifest = file("package.json", "{}", "skills/one/package.json");
    const ignored = [script, manifest].map(f => vi.spyOn(f, "arrayBuffer"));
    const result = await readToolFiles([
      script, file("SKILL.md", markdown(), "skills/one/SKILL.md"), manifest,
      file("skill.md", markdown("two"), "skills/two/skill.md"),
      file("claude.json", JSON.stringify({ mcpServers: { docs: { url: docs.url } } })),
    ]);
    expect(result).toEqual({ skills: [skill, { ...skill, name: "two" }], servers: [docs] });
    for (const read of ignored) expect(read).not.toHaveBeenCalled();
    await expect(readToolFiles([script, manifest])).rejects.toThrow(/SKILL.md/);
  });

  it("fails the whole batch on duplicate names, excess entries or invalid UTF-8", async () => {
    const one = file("SKILL.md", markdown());
    await expect(readToolFiles([one, one])).rejects.toThrow(/重複/);
    const many = Array.from({ length: 17 }, (_, i) => file("SKILL.md", markdown("s" + i)));
    await expect(readToolFiles(many)).rejects.toThrow(/16/);
    const servers = Array.from({ length: 9 }, (_, i) => file(i + ".json", JSON.stringify({
      mcpServers: { ["m" + i]: { url: docs.url } },
    })));
    await expect(readToolFiles(servers)).rejects.toThrow(/8/);
    const bad = new File([new Uint8Array([0xff])], "SKILL.md");
    await expect(readToolFiles([one, bad])).rejects.toThrow(/UTF-8/);
  });

  it("checks file size before reading and counts UTF-8 bytes for pasted text", async () => {
    const huge = file("SKILL.md", "x".repeat(256 * 1024 + 1));
    const read = vi.spyOn(huge, "arrayBuffer");
    await expect(readToolFiles([huge])).rejects.toThrow(/256/);
    expect(read).not.toHaveBeenCalled();
    expect(() => parseToolImport("字".repeat(90_000))).toThrow(/256/);
  });
});
