import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Settings } from "../../lib/platform";
import { useLoki } from "../../state/store";
import { KnowledgeSection } from "./KnowledgeSection";
import { MemorySection } from "./MemorySection";

const api = vi.hoisted(() => ({ call: vi.fn(), list: vi.fn(), request: vi.fn(), pick: vi.fn() }));
vi.mock("./HostForms", async original => ({
  ...await original<typeof import("./HostForms")>(), serverCall: api.call,
}));
vi.mock("../../lib/platform", async original => ({
  ...await original<typeof import("../../lib/platform")>(), isDesktop: true, pickNotes: api.pick,
}));
vi.mock("../../state/store", async original => ({
  ...await original<typeof import("../../state/store")>(), request: api.request,
}));

const session = { mode: "embedded" as const, url: "ws://localhost:25654", token: "", device_name: "", error: null };
const owner = { host_name: "測試主機", device_name: "本機", owner: true, can_configure: false };
const admin = { ...owner, owner: false, can_configure: true, device_id: "paired" };
const entry = (id: string) => ({ id, text: `筆記 ${id}`, source: "manual", created_at: 1 });
const result = (id: string) => ({ total: 1, items: [entry(id)] });
const empty = { total: 0, items: [] };
const memory = (items: { id: string; text: string; created_at: number }[], source = "lexical") => ({
  type: "memory.list", data: { items, changes: [], can_dream: false, exchanges: 0, source },
});
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const type = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const open = (kind: "off" | "lexical", canManage = true) => render(
  <MemorySection canManage={canManage} onApplied={vi.fn()}
    values={{ memory: { kind }, dream: { enabled: false, idle_minutes: 30 } } as Settings} />,
);

beforeEach(() => {
  useLoki.setState({ session, link: "online", welcome: owner });
  api.request.mockResolvedValue(memory([], ""));
  api.list.mockResolvedValue(empty);
  api.call.mockImplementation(async (action, value) => {
    if (action === "knowledge_list") return api.list(value);
    if (action === "knowledge_import" || action === "game_knowledge") return { added: 1, skipped: 2 };
    if (action === "knowledge_remove") return { removed: true };
    if (action === "knowledge_move") return { moved: true };
    throw new Error("unexpected form");
  });
});

afterEach(() => {
  cleanup();
  useLoki.setState(useLoki.getInitialState(), true);
  vi.resetAllMocks();
});

it("keeps knowledge available with personal memory disabled and never imports bundled notes on mount", async () => {
  open("off");
  await screen.findByText("知識庫目前沒有資料。");
  expect(screen.queryByText("從檔案匯入個人記憶")).toBeNull();
  expect(screen.getByText(/預先安裝內建遊戲筆記/)).toBeTruthy();
  expect(api.call).toHaveBeenCalledExactlyOnceWith("knowledge_list", { query: "", offset: 0 });
  type("新增知識", "   ");
  expect(button("新增到知識庫").disabled).toBe(true);
  type("新增知識", "字".repeat(501));
  expect(button("新增到知識庫").disabled).toBe(true);
  const text = "🐾".repeat(500);
  type("新增知識", ` ${text} `);
  fireEvent.click(button("新增到知識庫"));
  await screen.findByText("已新增 1 則知識。");
  expect(api.call).toHaveBeenCalledWith("knowledge_import", [text]);
  expect(api.list).toHaveBeenCalledTimes(2);
  expect(screen.getByLabelText<HTMLTextAreaElement>("新增知識").value).toBe("");
});

it("lists and imports knowledge even if the personal memory request is still pending", async () => {
  api.request.mockReturnValue(new Promise(() => {}));
  api.pick.mockResolvedValue(["新資料", "另一則"]);
  open("off");
  fireEvent.click(await screen.findByRole("button", { name: "選擇知識庫檔案並預覽" }));
  fireEvent.click(await screen.findByLabelText("另一則"));
  fireEvent.click(button("匯入 1 則到知識庫"));
  await waitFor(() => expect(api.list).toHaveBeenCalledTimes(2));
  expect(api.call).toHaveBeenCalledWith("knowledge_import", ["新資料"]);
  expect(api.call.mock.calls.some(([action]) => action === "memory_import")).toBe(false);
});

it.each([
  ["星穹鐵道主線", "hsr"], ["星穹鐵道角色外觀", "hsr-portraits"], ["原神主線", "genshin"],
  ["星穹鐵道抽卡筆記", "hsr-draws"], ["原神抽卡筆記", "genshin-draws"],
])("imports %s only into the knowledge library as the remote administrator", async (name, id) => {
  useLoki.setState({ session: { ...session, mode: "remote" }, welcome: admin });
  open("off");
  const library = within(screen.getByRole("region", { name: "知識庫" }));
  fireEvent.click(await library.findByRole("button", { name: `匯入${name}` }));
  await library.findByText(`${name}已新增 1 則知識，略過 2 則重複內容。`);
  expect(api.call).toHaveBeenCalledWith("game_knowledge", id);
  expect(api.call.mock.calls.map(([action]) => action)).toEqual(["knowledge_list", "game_knowledge", "knowledge_list"]);
});

it("searches 50 rows at a time, confirms a single delete and recovers from an empty last page", async () => {
  const first = { total: 51, items: Array.from({ length: 50 }, (_, i) => entry(String(i))) };
  api.list.mockResolvedValueOnce(empty).mockResolvedValueOnce(first)
    .mockResolvedValueOnce({ total: 51, items: [entry("last")] })
    .mockResolvedValueOnce({ total: 50, items: [] })
    .mockResolvedValueOnce({ ...first, total: 50 });
  render(<KnowledgeSection />);
  await screen.findByText("知識庫目前沒有資料。");
  type("搜尋知識庫", "  主線 ");
  fireEvent.click(button("搜尋"));
  await screen.findByText("1–50，共 51 則");
  expect(api.list).toHaveBeenLastCalledWith({ query: "主線", offset: 0 });
  fireEvent.click(button("下一頁"));
  await screen.findByText("筆記 last");
  expect(api.list).toHaveBeenLastCalledWith({ query: "主線", offset: 50 });
  expect(button("下一頁").disabled).toBe(true);
  fireEvent.click(button("刪除知識：筆記 last"));
  fireEvent.click(button("取消"));
  expect(api.call).not.toHaveBeenCalledWith("knowledge_remove", "last");
  fireEvent.click(button("刪除知識：筆記 last"));
  fireEvent.click(button("確認刪除"));
  await screen.findByText("1–50，共 50 則");
  expect(api.call).toHaveBeenCalledWith("knowledge_remove", "last");
  expect(api.list).toHaveBeenLastCalledWith({ query: "主線", offset: 0 });
  fireEvent.click(button("清除搜尋"));
  await screen.findByText("知識庫目前沒有資料。");
  expect(api.list).toHaveBeenLastCalledWith({ query: "", offset: 0 });
});

it("ignores an older search reply and clears drafts when the pairing changes", async () => {
  render(<KnowledgeSection />);
  await screen.findByText("知識庫目前沒有資料。");
  let finish!: (page: ReturnType<typeof result>) => void;
  api.list.mockReturnValueOnce(new Promise(resolve => { finish = resolve; })).mockResolvedValueOnce(result("B"));
  for (const value of ["A", "B"]) {
    type("搜尋知識庫", value);
    fireEvent.click(button("搜尋"));
  }
  await screen.findByText("筆記 B");
  await act(async () => finish(result("A")));
  expect(screen.queryByText("筆記 A")).toBeNull();
  type("新增知識", "上一台主機的草稿");
  act(() => useLoki.setState({ session: { ...session } }));
  await screen.findByText("知識庫目前沒有資料。");
  expect(screen.getByLabelText<HTMLTextAreaElement>("新增知識").value).toBe("");
  expect(api.list).toHaveBeenLastCalledWith({ query: "", offset: 0 });
});

it("moves only the selected personal id and refreshes both independent lists", async () => {
  api.request.mockResolvedValueOnce(memory([{ id: "m1", text: "待轉入", created_at: 0 }]))
    .mockResolvedValueOnce(memory([]));
  api.list.mockResolvedValueOnce(empty).mockResolvedValueOnce(result("moved"));
  open("lexical");
  await screen.findByText("知識庫目前沒有資料。");
  expect(screen.getByText("從檔案匯入個人記憶")).toBeTruthy();
  fireEvent.click(button("轉入知識庫：待轉入"));
  expect(api.call).toHaveBeenCalledTimes(1);
  fireEvent.click(button("確認轉入"));
  await screen.findByText("筆記 moved");
  expect(screen.queryByText("待轉入")).toBeNull();
  expect(api.call).toHaveBeenCalledWith("knowledge_move", "m1");
  expect(api.request.mock.calls.map(([message]) => message.type)).toEqual(["memory.list", "memory.list"]);
  expect(api.list).toHaveBeenCalledTimes(2);
});

it("cancels a move without writing and does not claim a missing memory was moved", async () => {
  api.request.mockResolvedValue(memory([{ id: "m1", text: "仍在記憶", created_at: 0 }]));
  open("lexical");
  await screen.findByText("知識庫目前沒有資料。");
  fireEvent.click(button("轉入知識庫：仍在記憶"));
  fireEvent.click(button("取消"));
  expect(api.call).toHaveBeenCalledTimes(1);
  api.call.mockResolvedValueOnce({ moved: false });
  fireEvent.click(button("轉入知識庫：仍在記憶"));
  fireEvent.click(button("確認轉入"));
  await screen.findByText(/未轉入知識庫/);
  expect(api.list).toHaveBeenCalledOnce();
  expect(api.request).toHaveBeenLastCalledWith({ type: "memory.list" });
  expect(screen.getByText("仍在記憶")).toBeTruthy();
});

it("discards a pending file choice on revocation and never submits it after access returns", async () => {
  useLoki.setState({ session: { ...session, mode: "remote" }, welcome: admin });
  let finish!: (notes: string[]) => void;
  api.pick.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  render(<KnowledgeSection />);
  fireEvent.click(await screen.findByRole("button", { name: "選擇知識庫檔案並預覽" }));
  act(() => useLoki.setState({ welcome: { ...admin, can_configure: false } }));
  expect(screen.queryByRole("button", { name: "新增到知識庫" })).toBeNull();
  await act(async () => finish(["不要傳送"]));
  act(() => useLoki.setState({ welcome: { ...admin } }));
  await screen.findByText("知識庫目前沒有資料。");
  expect(screen.queryByText("不要傳送")).toBeNull();
  expect(api.call.mock.calls.map(([action]) => action)).toEqual(["knowledge_list", "knowledge_list"]);
});

it("never replaces an unsupported knowledge action with personal import or removal", async () => {
  api.request.mockResolvedValue(memory([{ id: "m1", text: "待轉入", created_at: 0 }]));
  api.list.mockRejectedValueOnce(new Error("unsupported"));
  open("lexical");
  await screen.findByText(/0\.3\.20/);
  expect(screen.queryByText("新增到知識庫")).toBeNull();
  fireEvent.click(button("轉入知識庫：待轉入"));
  api.call.mockRejectedValueOnce(new Error("unsupported"));
  fireEvent.click(button("確認轉入"));
  await waitFor(() => expect(screen.getAllByText(/0\.3\.20/)).toHaveLength(2));
  expect(api.call.mock.calls.map(([action]) => action)).toEqual(["knowledge_list", "knowledge_move"]);
  expect(api.request).toHaveBeenCalledExactlyOnceWith({ type: "memory.list" });
  expect(screen.getByText("待轉入")).toBeTruthy();
});

it("does not expose or request knowledge on an ordinary paired device", () => {
  useLoki.setState({ session: { ...session, mode: "remote" }, welcome: { ...admin, can_configure: false } });
  open("off", false);
  expect(screen.queryByRole("heading", { name: "知識庫" })).toBeNull();
  expect(api.call).not.toHaveBeenCalled();
  expect(api.request).not.toHaveBeenCalled();
});
