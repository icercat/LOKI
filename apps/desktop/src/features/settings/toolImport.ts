export type Skill = { name: string; description: string; body: string; enabled: boolean };
export type RemoteTool = { name: string; description: string; parameters: Record<string, unknown> };
export type Mcp = { name: string; url: string; enabled: boolean; tools: RemoteTool[] };
export type Catalog = { skills: Skill[]; servers: Mcp[] };

type Fields = Record<string, unknown>;
const encoder = new TextEncoder();
const FILE_BYTES = 256 * 1024;
const FILE_LIMIT = "每個匯入檔案不得超過 256 KiB。";
const EMPTY = "找不到可匯入的技能或 MCP 伺服器。請選擇 SKILL.md、技能資料夾或 JSON 設定檔。";
const YAML_ERROR = "請檢查 SKILL.md 開頭的 YAML。請用兩行 --- 包住 name 和 description，並使用純文字、引號或多行文字。";
const HTTP_ONLY = "不支援 stdio、SSE、自訂傳輸、執行指令、標頭或環境變數。請改用 Streamable HTTP，填入本機 HTTP 或公開 HTTPS 網址。";
const URL_ERROR = "請填寫完整的公開 HTTPS 網址，或使用 localhost、127.0.0.1、[::1] 的 HTTP 網址。不可包含帳密、查詢參數或片段。";

function object(value: unknown, message = "請檢查 JSON 的技能與 MCP 伺服器設定格式。"): Fields {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(message);
  }
  return value as Fields;
}

function validName(value: unknown): string {
  if (typeof value !== "string" || !/^[a-z][a-z0-9_-]{0,23}$/.test(value)) {
    throw new Error("名稱限 1 至 24 個字元，須以小寫英文字母開頭，只能使用小寫英文字母、數字、底線或連字號。");
  }
  return value;
}

function skill({ name, description, body }: Fields): Skill {
  if (typeof description !== "string" || !description.trim() || [...description].length > 300 ||
      /[\p{Cc}\p{Cs}]/u.test(description)) {
    throw new Error("技能說明（description）須為 1 至 300 個字的單行文字，不可包含控制字元。");
  }
  if (typeof body !== "string" || !body.trim() || encoder.encode(body).length > 16_384) {
    throw new Error("技能的 Markdown 內容不可空白，且以 UTF-8 編碼後不得超過 16,384 位元組。");
  }
  if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\p{Cs}]/u.test(body)) {
    throw new Error("技能包含無效的文字或控制字元，請先修正原始檔案。");
  }
  return { name: validName(name), description, body, enabled: false };
}

function plainLine(line: string): string {
  const comment = line.search(/(?:^|\s)#/);
  return comment < 0 ? line : line.slice(0, comment).trimEnd();
}

// Read only string scalars. Never resolve YAML tags, references, or metadata.
function scalar(first: string, continuation: string[]): string {
  const value = first.trim();
  const lines = continuation.map(line => line.trim());
  if (/^[>|][-+]?(?:\s+#.*)?$/.test(value)) {
    // Loki's tool descriptions must fit on a single line.
    return lines.filter(Boolean).join(" ");
  }
  const more = lines.map(plainLine).filter(Boolean);
  if (more.length) {
    // A wrapped plain description is common in hand-edited skill files.
    const parts = [plainLine(value), ...more].filter(Boolean);
    if (parts.some(part => /^['"!&*{\[|>%]|^-\s|:\s/.test(part))) throw new Error(YAML_ERROR);
    return parts.join(" ");
  }
  const single = /^'((?:[^']|'')*)'(?:\s+#.*)?$/.exec(value);
  if (single) return single[1]!.replace(/''/g, "'");
  const double = /^("(?:[^"\\]|\\.)*")(?:\s+#.*)?$/.exec(value);
  if (double) {
    try { return JSON.parse(double[1]!); } catch { throw new Error(YAML_ERROR); }
  }
  if (/^['"!&*{\[|>%]|^-\s/.test(value)) throw new Error(YAML_ERROR);
  return plainLine(value);
}

function markdown(text: string): Skill {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const end = lines.findIndex((line, i) => i > 0 && /^---[ \t]*$/.test(line));
  if (lines[0]?.trimEnd() !== "---" || end < 0) throw new Error(YAML_ERROR);
  const fields: Fields = {};
  for (let i = 1; i < end;) {
    const line = lines[i++]!;
    if (!line.trim() || line.trimStart().startsWith("#")) continue;
    const match = /^([a-zA-Z][\w.-]*):(?:[ \t]+(.*))?$/.exec(line);
    if (!match) throw new Error(YAML_ERROR);
    const key = match[1]!;
    const start = i;
    while (i < end && (!lines[i] || /^[ \t]/.test(lines[i]!))) i++;
    if (/^(?:command(?:-.*)?|exec|args|env|headers|install)$/i.test(key)) {
      throw new Error("SKILL.md 只能匯入文字，請移除指令、安裝設定、標頭或環境變數。");
    }
    if (key !== "name" && key !== "description") continue;
    if (Object.hasOwn(fields, key)) throw new Error("SKILL.md 的 name 或 description 欄位重複。");
    fields[key] = scalar(match[2] ?? "", lines.slice(start, i));
  }
  // Skip blank edges without losing indentation in a Markdown code block.
  let start = end + 1;
  while (start < lines.length && !lines[start]!.trim()) start++;
  while (lines.length > start && !lines.at(-1)!.trim()) lines.pop();
  return skill({ ...fields, body: lines.slice(start).join("\n") });
}

// Static checks only. The connection layer must check resolved addresses at discovery time.
function publicHost(host: string): boolean {
  if (host.startsWith("[")) {
    const parts = host.slice(1, -1).split(":");
    const a = parseInt(parts[0]!, 16);
    const b = parseInt(parts[1] || "0", 16);
    return a >= 0x2000 && a < 0x4000 && a !== 0x2002 &&
      !(a === 0x2001 && (b < 0x200 || b === 0xdb8)) && !(a === 0x3fff && b < 0x1000);
  }
  if (/^\d+\.\d+\.\d+\.\d+$/.test(host)) {
    const [a = 0, b = 0, c = 0] = host.split(".").map(Number);
    return !(a === 0 || a === 10 || a === 127 || a >= 224 ||
      (a === 100 && b >= 64 && b < 128) || (a === 169 && b === 254) ||
      (a === 172 && b >= 16 && b < 32) ||
      (a === 192 && (b === 168 || (b === 0 && (c === 0 || c === 2)) || (b === 88 && c === 99))) ||
      (a === 198 && (b === 18 || b === 19 || (b === 51 && c === 100))) ||
      (a === 203 && b === 0 && c === 113));
  }
  return host.includes(".") && host.length <= 253 &&
    !/\.(?:localhost|local|localdomain|lan|home|internal|intranet|corp|onion|arpa)$/.test(host) &&
    host.split(".").every(part => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(part));
}

function endpoint(raw: unknown): string {
  if (typeof raw !== "string" || /[\s\\?#\p{Cc}\p{Cf}\p{Cs}]/u.test(raw)) throw new Error(URL_ERROR);
  if (encoder.encode(raw).length > 4096) throw new Error("MCP 網址不得超過 4,096 位元組。");
  const authority = /^https?:\/\/([^/]+)/i.exec(raw)?.[1];
  if (!authority || /[@%]|:$/.test(authority)) throw new Error(URL_ERROR);
  let url: URL;
  try { url = new URL(raw); } catch { throw new Error(URL_ERROR); }
  const host = url.hostname;
  // URL also normalizes shorthand, octal and integer IPs. Require an explicit local host.
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(host) &&
    authority.replace(/:\d+$/, "").toLowerCase() === host;
  if (url.port === "0" || (url.protocol === "http:" ? !local : !publicHost(host))) throw new Error(URL_ERROR);
  return raw;
}

const serverFields = new Set([
  "name", "url", "type", "transport", "enabled", "tools",
  "connectionTimeoutMs", "requestTimeoutMs", "toolFilter",
]);

function server(value: unknown, key?: string): Mcp {
  const fields = object(value, HTTP_ONLY);
  if (Object.keys(fields).some(key => !serverFields.has(key)) ||
      [fields.type, fields.transport].some(t => t !== undefined && t !== "http" && t !== "streamable-http")) {
    throw new Error(HTTP_ONLY);
  }
  const name = validName(key ?? fields.name);
  if (fields.name !== undefined && fields.name !== name) throw new Error("MCP 伺服器的名稱與設定鍵不一致。");
  return { name, url: endpoint(fields.url), enabled: false, tools: [] };
}

function jsonObject(text: string): Fields {
  let parsed: unknown;
  try { parsed = JSON.parse(text); } catch { throw new Error("JSON 格式錯誤，請檢查雙引號、括號和逗號。"); }
  // JSON.parse keeps only the last occurrence. Scan the validated string tokens
  // so even two differently escaped spellings of a server name cannot overwrite one another.
  const stack: Set<string>[] = [];
  for (const token of text.matchAll(/("(?:[^"\\]|\\.)*")(\s*:)?|[{}]/g)) {
    if (token[0] === "{") stack.push(new Set());
    else if (token[0] === "}") stack.pop();
    else if (token[2]) {
      const key: string = JSON.parse(token[1]!);
      const keys = stack.at(-1)!;
      if (keys.has(key)) throw new Error("JSON 內有重複的名稱或欄位，請先移除重複項目。");
      keys.add(key);
    }
  }
  return object(parsed);
}

function catalog(text: string): Catalog {
  const root = jsonObject(text);
  const servers: Mcp[] = [];
  const skills: Skill[] = [];
  const mcp: Fields = root.mcp === undefined ? {} : object(root.mcp);
  for (const config of [root, mcp]) {
    if (["command", "args", "env", "headers", "auth", "transport"].some(key => Object.hasOwn(config, key))) {
      throw new Error(HTTP_ONLY);
    }
  }
  for (const map of [root.mcpServers, mcp.servers]) {
    if (map === undefined) continue;
    for (const [name, value] of Object.entries(object(map))) servers.push(server(value, name));
  }
  if (Array.isArray(root.servers)) {
    for (const value of root.servers) servers.push(server(value));
  } else if (root.servers !== undefined) throw new Error("Loki 的 servers 須為陣列。");
  if (Array.isArray(root.skills)) {
    for (const value of root.skills) {
      const fields = object(value);
      if (Object.keys(fields).some(key => !["name", "description", "body", "enabled"].includes(key))) {
        throw new Error("Loki 技能只接受名稱、說明、Markdown 內容與啟用欄位。");
      }
      skills.push(skill(fields));
    }
  } else if (root.skills !== undefined && mcp.servers === undefined) throw new Error("Loki 的 skills 須為陣列。");
  return { skills, servers };
}

function checked(result: Catalog): Catalog {
  if (!result.skills.length && !result.servers.length) throw new Error(EMPTY);
  if (result.skills.length > 16) throw new Error("一次最多匯入 16 個技能。");
  if (result.servers.length > 8) throw new Error("一次最多匯入 8 個 MCP 伺服器。");
  const names = new Set<string>();
  for (const { name } of [...result.skills, ...result.servers]) {
    if (names.has(name)) throw new Error("名稱「" + name + "」重複，請先重新命名。");
    names.add(name);
  }
  return result;
}

const isSkill = (path: string) => /(?:^|[\\/])skill\.md$/i.test(path);

export function parseToolImport(text: string, filename = ""): Catalog {
  if (text.length > FILE_BYTES || encoder.encode(text).length > FILE_BYTES) throw new Error(FILE_LIMIT);
  const input = text.trimStart();
  if (isSkill(filename) || (!filename.toLowerCase().endsWith(".json") && input.startsWith("---"))) {
    return { skills: [markdown(input)], servers: [] };
  }
  return checked(catalog(input));
}

export async function readToolFiles(files: File[]): Promise<Catalog> {
  // Directory pickers include scripts, assets and package manifests. Never read them.
  const selected = files.filter(file => isSkill(file.name) ||
    (!file.webkitRelativePath && !/[\\/]/.test(file.name) && /\.json$/i.test(file.name)));
  if (!selected.length) throw new Error(EMPTY);
  if (selected.length > 24 || selected.filter(file => isSkill(file.name)).length > 16) {
    throw new Error("一次最多匯入 16 個技能和 8 個 MCP 伺服器。");
  }
  if (selected.some(file => file.size > FILE_BYTES)) throw new Error(FILE_LIMIT);
  const result: Catalog = { skills: [], servers: [] };
  for (const file of selected) {
    let text: string;
    try { text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer()); }
    catch { throw new Error("無法讀取檔案，請確認檔案可開啟且使用 UTF-8 編碼。"); }
    const imported = parseToolImport(text, file.name);
    result.skills.push(...imported.skills);
    result.servers.push(...imported.servers);
    checked(result);
  }
  return result;
}
