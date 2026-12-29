import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { BUILTIN_TOOLS } from "../../lib/builtinTools";
import type { Catalog, RemoteTool } from "./toolImport";
import { ToolsSection } from "./ToolsSection";

const call = vi.hoisted(() => vi.fn());
const state = vi.hoisted(() => ({
  session: { mode: "remote", url: "wss://example.invalid" },
  welcome: { host_name: "工作室", can_configure: true },
}));
vi.mock("./HostForms", () => ({ serverCall: call }));
vi.mock("../../state/store", () => ({
  useLoki: (select: (value: typeof state) => unknown) => select(state),
}));

const empty: Catalog = { skills: [], servers: [] };
const skill = { name: "notes", description: "整理會議記錄", body: "先列出決議。", enabled: false };
const endpoint = "https://mcp.example.com/mcp";
const server = { name: "docs", url: endpoint, enabled: false, tools: [] };
const tool = (name: string): RemoteTool => ({ name, description: "查詢文件", parameters: { type: "object" } });
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const toggle = (name: string) => screen.getByRole<HTMLButtonElement>("switch", { name });
const check = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name });
const hasDraft = () => document.querySelector(".tools-content")?.getAttribute("data-update-dirty");
const fill = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });

async function open(catalog: Catalog = empty, available = true) {
  call.mockResolvedValueOnce({ catalog, available, revision: "first" });
  render(<ToolsSection />);
  await screen.findByRole("button", { name: "新增技能" });
  expect(call.mock.calls).toEqual([["tools_read"]]);
}

async function save(catalog: Catalog) {
  call.mockResolvedValueOnce({ catalog, available: true, revision: "second" });
  fireEvent.click(button("儲存到主機"));
  await screen.findByText("已儲存到「工作室」。");
  expect(call.mock.calls.at(-1)).toStrictEqual(["tools_save", { previous: "first", catalog }]);
}

beforeEach(() => {
  state.session.mode = "remote";
  state.welcome.can_configure = true;
  vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new Error("Unexpected network request")));
});
afterEach(() => {
  cleanup();
  call.mockReset();
  vi.unstubAllGlobals();
});

it("shows the full read-only catalog without requesting private settings on a remote device", () => {
  state.welcome.can_configure = false;
  render(<ToolsSection />);
  const catalog = screen.getByRole("region", { name: "內建工具" });
  const list = within(catalog);
  expect(catalog.querySelector("details")?.open).toBe(true);
  for (const { name, label, description } of BUILTIN_TOOLS) {
    expect(list.getByText(name).tagName).toBe("CODE");
    expect(list.getByText(label)).toBeTruthy();
    expect(list.getByText(description)).toBeTruthy();
  }
  expect(screen.getByText(/需要主機的設定權限/)).toBeTruthy();
  expect(document.querySelector("button, input, textarea, select")).toBeNull();
  expect(call).not.toHaveBeenCalled();
  expect(fetch).not.toHaveBeenCalled();
});

it("keeps built-ins separate from even a same-named skill on the embedded host", async () => {
  state.session.mode = "embedded";
  state.welcome.can_configure = false;
  await open({ skills: [{ ...skill, name: "read_file" }], servers: [] });
  const catalog = screen.getByRole("region", { name: "內建工具" });
  fireEvent.click(within(catalog).getByText(/用途與識別碼/));
  expect(catalog.querySelector("button, input, textarea, select")).toBeNull();
  expect(button("儲存到主機").disabled).toBe(true);
  fireEvent.click(button("移除技能 read_file"));
  await save(empty);
  expect(within(catalog).getByText("read_file")).toBeTruthy();
});

it("keeps built-ins available while custom settings load and after a read failure", async () => {
  call.mockRejectedValueOnce({ code: "offline" });
  render(<ToolsSection />);
  expect(screen.getByText("current_time")).toBeTruthy();
  expect((await screen.findByRole("alert")).textContent).toContain("未連線");
  expect(screen.getByText("run_command")).toBeTruthy();
  expect(call.mock.calls).toEqual([["tools_read"]]);
});

it("validates manually entered skill names, descriptions and UTF-8 bytes before saving", async () => {
  await open();
  expect(hasDraft()).toBe("false");
  fireEvent.click(button("新增技能"));
  expect(hasDraft()).toBe("true");
  fill("技能名稱", "Bad name");
  expect(screen.getByText(/名稱須以小寫/)).toBeTruthy();
  fill("技能名稱", skill.name);
  fill("技能說明", "字".repeat(301));
  expect(screen.getByText(/技能說明須為/)).toBeTruthy();
  fill("技能說明", skill.description);
  fill("技能內容（Markdown）", "字".repeat(5462));
  expect(screen.getByText(/超過 16 KiB/)).toBeTruthy();
  expect(button("儲存到主機").disabled).toBe(true);
  fill("技能內容（Markdown）", skill.body);
  fireEvent.click(toggle("啟用技能 notes"));
  expect(call).toHaveBeenCalledOnce();
  await save({ skills: [{ ...skill, enabled: true }], servers: [] });
  expect(hasDraft()).toBe("false");
});

it("edits, disables and removes entries using the latest saved revision", async () => {
  await open({ skills: [{ ...skill, enabled: true }], servers: [server] });
  fireEvent.click(button("編輯技能 notes"));
  fill("技能說明", "摘要");
  fireEvent.click(toggle("啟用技能 notes"));
  fireEvent.click(button("移除伺服器 docs"));
  await save({ skills: [{ ...skill, description: "摘要" }], servers: [] });
  fireEvent.click(button("移除技能 notes"));
  call.mockResolvedValueOnce({ catalog: empty, revision: "third", available: true });
  fireEvent.click(button("儲存到主機"));
  await waitFor(() => expect(call).toHaveBeenLastCalledWith("tools_save", { previous: "second", catalog: empty }));
});

it("reviews a folder and a JSON file locally, with all imports disabled and Markdown inert", async () => {
  const body = "![image](https://example.invalid/secret.png)\n<img src='https://example.invalid/pixel'>";
  const md = new File(["---\nname: notes\ndescription: 整理會議記錄\n---\n" + body], "SKILL.md");
  Object.defineProperty(md, "webkitRelativePath", { value: "notes/SKILL.md" });
  const json = new File([JSON.stringify({ mcpServers: { docs: { url: endpoint, enabled: true } } })], "mcp.json");
  await open();
  fireEvent.change(screen.getByLabelText("匯入技能資料夾"), { target: { files: [md] } });
  await screen.findByRole("switch", { name: "啟用技能 notes" });
  expect(screen.getByLabelText<HTMLTextAreaElement>("技能內容（Markdown）").value).toBe(body);
  expect(document.querySelector("img")).toBeNull();
  fireEvent.change(screen.getByLabelText("匯入檔案"), { target: { files: [json] } });
  await screen.findByRole("switch", { name: "啟用伺服器 docs" });
  expect(toggle("啟用技能 notes").getAttribute("aria-checked")).toBe("false");
  expect(toggle("啟用伺服器 docs").getAttribute("aria-checked")).toBe("false");
  expect(call).toHaveBeenCalledOnce();
  expect(fetch).not.toHaveBeenCalled();
  await save({ skills: [{ ...skill, body }], servers: [server] });
});

it("rejects malformed or duplicate imports without replacing the current draft", async () => {
  await open({ skills: [skill], servers: [] });
  fireEvent.click(button("貼上 MCP JSON"));
  fill("MCP JSON 設定", "{");
  fireEvent.click(button("匯入到草稿"));
  expect((await screen.findByRole("alert")).textContent).toContain("JSON");
  fill("MCP JSON 設定", JSON.stringify({ mcp: { servers: { notes: { url: endpoint }, docs: { url: endpoint } } } }));
  fireEvent.click(button("匯入到草稿"));
  expect(screen.getByRole("alert").textContent).toContain("同名");
  expect(screen.queryByRole("switch", { name: "啟用伺服器 docs" })).toBeNull();
  expect(button("儲存到主機").disabled).toBe(true);
  fill("MCP JSON 設定", JSON.stringify({ mcp: { servers: { docs: { url: endpoint } } } }));
  fireEvent.click(button("匯入到草稿"));
  expect(toggle("啟用伺服器 docs").getAttribute("aria-checked")).toBe("false");
  expect(call).toHaveBeenCalledOnce();
  await save({ skills: [skill], servers: [server] });
});

it("contacts only an explicitly chosen endpoint and saves only selected schemas", async () => {
  await open();
  fireEvent.click(button("新增伺服器"));
  fill("伺服器名稱", "docs");
  for (const url of ["http://example.com/mcp", "https://user:pass@example.com", "https://192.168.0.1/mcp", endpoint + "?key=secret"]) {
    fill("MCP 網址", url);
    expect(button("探索工具").disabled).toBe(true);
    expect(button("儲存到主機").disabled).toBe(true);
  }
  fill("MCP 網址", "http://127.0.0.1:8100/mcp");
  expect(call).toHaveBeenCalledOnce();
  call.mockResolvedValueOnce([tool("old")]);
  fireEvent.click(button("探索工具"));
  await screen.findByRole("checkbox", { name: "old" });
  expect(call).toHaveBeenLastCalledWith("tools_discover", { url: "http://127.0.0.1:8100/mcp" });
  fireEvent.click(check("old"));
  fireEvent.click(toggle("啟用伺服器 docs"));
  fill("MCP 網址", endpoint);
  expect(screen.queryByRole("checkbox")).toBeNull();
  expect(toggle("啟用伺服器 docs").getAttribute("aria-checked")).toBe("false");
  expect(call).toHaveBeenCalledTimes(2);
  call.mockResolvedValueOnce([tool("find"), tool("skip")]);
  fireEvent.click(button("探索工具"));
  await screen.findByRole("checkbox", { name: "find" });
  expect(check("find").checked).toBe(false);
  fireEvent.click(check("find"));
  fireEvent.click(toggle("啟用伺服器 docs"));
  await save({ skills: [], servers: [{ ...server, enabled: true, tools: [tool("find")] }] });
});

it("limits selected tools across servers, including inactive ones", async () => {
  const tools = Array.from({ length: 15 }, (_, i) => tool("task" + i));
  await open({ skills: [], servers: [{ ...server, name: "other", tools }, server] });
  fireEvent.click(button("編輯伺服器 docs"));
  call.mockResolvedValueOnce([tool("first"), tool("second")]);
  fireEvent.click(button("探索工具"));
  await screen.findByRole("checkbox", { name: "first" });
  fireEvent.click(check("first"));
  expect(check("second").disabled).toBe(true);
  fireEvent.click(check("first"));
  expect(check("second").disabled).toBe(false);
});

it("enforces the skill and server caps and shows when the host forbids tools", async () => {
  const skills = Array.from({ length: 16 }, (_, i) => ({ ...skill, name: "skill" + i }));
  const servers = Array.from({ length: 8 }, (_, i) => ({ ...server, name: "server" + i }));
  await open({ skills, servers }, false);
  expect(screen.getByText(/主機尚未開放工具/)).toBeTruthy();
  expect(button("新增技能").disabled).toBe(true);
  expect(button("新增伺服器").disabled).toBe(true);
  fireEvent.click(button("編輯伺服器 server0"));
  expect(button("探索工具").disabled).toBe(true);
  expect(toggle("啟用技能 skill0").disabled).toBe(true);
});

it("keeps changes for review when saving conflicts with a newer revision", async () => {
  await open({ skills: [skill], servers: [] });
  fireEvent.click(toggle("啟用技能 notes"));
  call.mockRejectedValueOnce(new Error("清單已變更，請重新讀取"));
  fireEvent.click(button("儲存到主機"));
  expect((await screen.findByRole("alert")).textContent).toContain("清單已變更");
  expect(hasDraft()).toBe("true");
  expect(toggle("啟用技能 notes").getAttribute("aria-checked")).toBe("true");
  expect(call).toHaveBeenCalledTimes(2);
});
