import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { CommandSettings, Session, Settings } from "./lib/platform";
import type { TraceStep } from "./protocol/TraceStep";
import type { TurnView } from "./protocol/TurnView";
import { useLoki } from "./state/store";

const session: Session = {
  mode: "embedded",
  url: "",
  token: "",
  device_name: "mac",
  error: null,
};
const settings: Settings = {
  mode: "embedded",
  remote_url: "",
  model: { kind: "openai_compatible", base_url: "https://one.example/v1", model: "a", key_url: "https://one.example/v1" },
  memory: { kind: "lexical", base_url: "", model: "", has_key: false },
  voice: { kind: "off", base_url: "" },
  hearing: { kind: "off", base_url: "" },
  dream: { enabled: false, idle_minutes: 30 },
  commands: { enabled: false, folders: [], reviewer: "" },
  files: { folders: [], write: false },
  search: { kind: "exa", base_url: "", has_key: false },
  exam: null,
  avatar: { shown: false, size: 150, roams: false },
  watch: { enabled: false, every_minutes: 5, model: "", service: "", host: "" },
  sharing: false,
  addresses: [],
  data_dir: "/tmp",
  shortcut: "",
  shortcut_problem: null,
};

const shell = vi.hoisted(() => ({
  applyModel: vi.fn(),
  listModels: vi.fn(),
  loadSettings: vi.fn(),
  useRemoteHost: vi.fn(),
  findHosts: vi.fn(async () => []),
  onOpenConversation: vi.fn(async () => () => undefined),
  loadLastLook: vi.fn(async () => null),
  onLooked: vi.fn(async () => () => undefined),
  onWatchChanged: vi.fn(async () => () => undefined),
  setWatch: vi.fn(async (watch: Settings["watch"]) => watch),
  lookNow: vi.fn(),
  applyCommands: vi.fn(),
  setDreaming: vi.fn(),
  pickFolder: vi.fn(),
}));
vi.mock("./lib/platform", async (original) => ({
  ...(await original<typeof import("./lib/platform")>()),
  ...shell,
  isDesktop: true,
}));

const { App } = await import("./App");
const initial = useLoki.getState();

const turn = (over: Partial<TurnView>): TurnView => ({
  id: "t1",
  conversation_id: "c1",
  position: 0,
  attempt: 1,
  status: "completed",
  user_text: "你好",
  reply_text: "嗨",
  device: "mac",
  error: null,
  usage: { prompt_tokens: 5, output_tokens: 3 },
  pending: null,
  created_at: 1_000,
  finished_at: 2_500,
  ...over,
});
const failed = turn({
  id: "t0",
  status: "failed",
  reply_text: "說到一",
  usage: null,
  error: { kind: "interrupted", stage: "stream", detail: "closed" },
});

beforeEach(() => {
  HTMLElement.prototype.scrollTo = vi.fn() as typeof HTMLElement.prototype.scrollTo;
  shell.loadSettings.mockResolvedValue(settings);
  shell.listModels.mockResolvedValue(["a", "b"]);
  shell.applyModel.mockResolvedValue({ ...session, error: "stopped by the test" });
  useLoki.setState({ ...initial, session, link: "online", openId: "c1", loaded: true }, true);
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("marks only the newest answer as now", () => {
  useLoki.setState({ turns: [turn({}), turn({ id: "t2", position: 1 })] });
  const { container } = render(<App />);
  expect(container.querySelectorAll(".rail-now")).toHaveLength(1);
  expect(container.querySelector(".moment:last-child .rail-now")).toBeTruthy();
});

it("keeps a failed attempt as a branch beside the answer that replaced it", () => {
  useLoki.setState({ turns: [failed, turn({ attempt: 2 })] });
  render(<App />);
  expect(screen.getByRole("button", { name: "第 1 次失敗，查看過程" })).toBeTruthy();
  expect(screen.getByText("1.50 秒 · 3 tokens")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "重試" })).toBeNull();
});

it("offers a retry when the newest attempt failed, and shows no now", () => {
  useLoki.setState({ turns: [failed] });
  const { container } = render(<App />);
  expect(screen.getByRole("alert").textContent).toContain("回覆中途斷線");
  expect(screen.getByRole("button", { name: "重試" })).toBeTruthy();
  expect(container.querySelector(".rail-now")).toBeNull();
});

it("does not load pictures or run markup a model writes", () => {
  useLoki.setState({
    turns: [turn({ reply_text: "![x](https://spy.example/p.png) <script>1</script> **粗**" })],
  });
  const { container } = render(<App />);
  expect(container.querySelector(".reply img, .reply script")).toBeNull();
  expect(screen.getByText("粗").tagName).toBe("STRONG");
});

it("shows what was sent to the model", () => {
  const step = (seq: number, elapsed_ms: number, detail: object) =>
    ({ turn_id: "t1", seq, elapsed_ms, detail }) as TraceStep;
  useLoki.setState({
    turns: [turn({})],
    inspecting: "t1",
    traces: {
      t1: [
        step(1, 0, { kind: "received", device: "mac" }),
        step(2, 1, {
          kind: "model_called",
          model: "a",
          endpoint: "https://one.example/v1",
          body: { model: "a", messages: [{ role: "user", content: "逐字的提示" }] },
        }),
      ],
    },
  });
  render(<App />);
  const sheet = screen.getByRole("complementary", { name: "過程" });
  expect(within(sheet).getByText("逐字的提示")).toBeTruthy();
  expect(within(sheet).getByText("等待模型")).toBeTruthy();
});

it("does not send while a Chinese word is being composed", () => {
  render(<App />);
  const field = screen.getByLabelText("訊息");
  fireEvent.change(field, { target: { value: "ㄋㄧ" } });
  fireEvent.keyDown(field, { key: "Enter", keyCode: 229 });
  expect((field as HTMLTextAreaElement).value).toBe("ㄋㄧ");
});

it("never carries a stored key to a new address", async () => {
  useLoki.setState({ settingsOpen: true });
  render(<App />);
  const address = await screen.findByLabelText("網址");
  expect(screen.getByLabelText("API 金鑰").getAttribute("placeholder")).toBe("已儲存");
  fireEvent.change(address, { target: { value: "https://two.example/v1" } });
  expect(screen.getByLabelText("API 金鑰").getAttribute("placeholder")).toBe("不需要時留空");
  await waitFor(() => expect(shell.listModels).toHaveBeenCalledWith("openai_compatible", "https://two.example/v1", null));
  const apply = screen.getByRole("button", { name: "套用" });
  await waitFor(() => expect((apply as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(apply);
  await waitFor(() =>
    expect(shell.applyModel).toHaveBeenCalledWith(
      expect.objectContaining({ base_url: "https://two.example/v1", api_key: null }),
    ),
  );
});

it("connects to another host, and stays put when the token cannot be stored", async () => {
  useLoki.setState({ settingsOpen: true });
  shell.useRemoteHost.mockRejectedValue("無法把權杖存進系統的鑰匙圈");
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "主機與裝置" }));
  fireEvent.click(screen.getByRole("radio", { name: "另一台主機" }));
  fireEvent.change(screen.getByLabelText("位址"), { target: { value: "192.168.1.5" } });
  fireEvent.change(screen.getByLabelText("權杖"), { target: { value: " loki_x " } });
  fireEvent.click(screen.getByRole("button", { name: "連線" }));
  expect((await screen.findByText("無法把權杖存進系統的鑰匙圈")).getAttribute("role")).toBe("alert");
  expect(shell.useRemoteHost).toHaveBeenCalledWith("ws://192.168.1.5:25656/v1/ws", "loki_x");
  expect(useLoki.getState().session?.mode).toBe("embedded");
});

it("lets sharing be turned off when the host could not start", async () => {
  shell.loadSettings.mockResolvedValue({ ...settings, sharing: true });
  useLoki.setState({ session: { ...session, error: "連接埠 25654 已被其他程式使用" }, settingsOpen: true });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "主機與裝置" }));
  const toggle = screen.getByRole("switch", { name: "允許區網連線" });
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  expect(screen.queryByLabelText("裝置名稱")).toBeNull();
});

it("forgets a typed key when the address changes", async () => {
  useLoki.setState({ settingsOpen: true });
  render(<App />);
  const key = (await screen.findByLabelText("API 金鑰")) as HTMLInputElement;
  fireEvent.change(key, { target: { value: "sk-a" } });
  fireEvent.change(screen.getByLabelText("網址"), { target: { value: "https://two.example/v1" } });
  expect(key.value).toBe("");
});

it("explains a host that could not start", () => {
  useLoki.setState({ session: { ...session, error: "連接埠 25654 已被其他程式使用" } });
  render(<App />);
  expect(screen.getByRole("alert").textContent).toContain("連接埠 25654 已被其他程式使用");
  expect(screen.getByRole("button", { name: "再試一次" })).toBeTruthy();
});

it("asks before a tool runs and sends the answer once", async () => {
  const pending = {
    call_id: "k",
    name: "read_web_page",
    arguments: { url: "https://a.example" },
    risk: null,
    doubt: null,
    may_last: false,
  };
  useLoki.setState({ turns: [turn({ status: "awaiting_approval", reply_text: "", pending })] });
  render(<App />);
  const card = screen.getByRole("group", { name: "讀取這個網頁？" });
  expect(within(card).getByText("https://a.example")).toBeTruthy();
  const allow = within(card).getByRole("button", { name: "允許" }) as HTMLButtonElement;
  fireEvent.click(allow);
  expect(allow.disabled).toBe(true);
  // Without a connection the answer is lost, so it can be given again.
  await waitFor(() => expect(allow.disabled).toBe(false));
});

it("shows what a glance at the screen sent and what came of it", async () => {
  shell.lookNow.mockResolvedValue({
    at: 0,
    took_ms: 900,
    picture: "data:image/jpeg;base64,AA==",
    outcome: { kind: "said", text: "測試沒過喔" },
  });
  useLoki.setState({ settingsOpen: true });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "看螢幕" }));
  expect(screen.getByText(/截圖會傳給 one.example 上的 a/)).toBeTruthy();
  fireEvent.click(screen.getByRole("switch", { name: /定時看螢幕/ }));
  await screen.findByText(/桌面角色隱藏時不會看螢幕/);
  expect(shell.setWatch).toHaveBeenCalledWith({
    enabled: true, every_minutes: 5, model: "", service: "https://one.example/v1", host: "",
  });
  fireEvent.click(screen.getByRole("button", { name: "現在看一次" }));
  await screen.findByText("測試沒過喔");
  expect(screen.getByAltText("傳給模型的截圖")).toBeTruthy();
});

const command = {
  call_id: "k",
  name: "run_command",
  arguments: { reason: "找出最大的檔案", command: "ls -laS\n| head", folder: "/code" },
  risk: null,
  doubt: null,
  may_last: true,
};
const owner = { host_name: "mac", device_name: "mac", owner: true, can_configure: false };

it("shows why and exactly what before a command runs", () => {
  const pending = { ...command, risk: "deletes" as const, doubt: "會刪除檔案", may_last: false };
  useLoki.setState({ welcome: owner, turns: [turn({ status: "awaiting_approval", pending })] });
  const { container } = render(<App />);
  const card = screen.getByRole("group", { name: "執行指令：找出最大的檔案" });
  expect(container.querySelector(".ask-command")?.textContent).toBe("ls -laS\n| head");
  for (const text of ["/code", "可能刪除或覆蓋檔案", "會刪除檔案"]) {
    expect(within(card).getByText(text)).toBeTruthy();
  }
  expect(within(card).queryByRole("button", { name: "允許 15 分鐘" })).toBeNull();
});

it("offers 15 minutes only in the host's own app", () => {
  useLoki.setState({ turns: [turn({ status: "awaiting_approval", pending: command })] });
  render(<App />);
  expect(screen.getByRole("button", { name: "允許一次" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "允許 15 分鐘" })).toBeNull();
  act(() => useLoki.setState({ welcome: owner }));
  expect(screen.getByRole("button", { name: "允許 15 分鐘" })).toBeTruthy();
});

it("shows how long commands still run, and that it can be taken back", () => {
  useLoki.setState({ turns: [turn({})], trustedUntil: Date.now() + 11.5 * 60_000 });
  render(<App />);
  const trust = screen.getByRole("group", { name: "不必再問的事" });
  expect(trust.textContent).toContain("剩 12 分鐘");
  expect(within(trust).getByRole("button", { name: "收回" })).toBeTruthy();
  act(() => useLoki.setState({ trustedUntil: Date.now() - 1 }));
  expect(screen.queryByRole("group", { name: "不必再問的事" })).toBeNull();
});

it("shows a command the reviewer stopped, to copy", () => {
  const { risk, doubt, may_last, ...call } = command;
  const step = (seq: number, detail: object) =>
    ({ turn_id: "t1", seq, elapsed_ms: seq, detail }) as TraceStep;
  useLoki.setState({
    turns: [turn({})],
    traces: {
      t1: [
        step(0, { kind: "tool_requested", call, needs_approval: true }),
        step(1, { kind: "tool_finished", call_id: "k", outcome: "blocked", output: "會洩漏金鑰" }),
      ],
    },
  });
  render(<App />);
  const card = screen.getByRole("group", { name: "審查沒有通過" });
  expect(within(card).getByText("會洩漏金鑰")).toBeTruthy();
  expect(within(card).getByRole("button", { name: "複製指令" })).toBeTruthy();
});

it("adds a folder for commands, and says when there is none", async () => {
  let saved: CommandSettings = { enabled: true, folders: [], reviewer: "" };
  shell.loadSettings.mockImplementation(async () => ({ ...settings, commands: saved }));
  shell.pickFolder.mockResolvedValue("/code");
  shell.applyCommands.mockImplementation(async (change: CommandSettings) => {
    saved = change;
    return { ...session, error: "stopped by the test" };
  });
  useLoki.setState({ settingsOpen: true });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "執行指令" }));
  expect(screen.getByText("還沒有資料夾，加入後才能執行指令")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "加入資料夾" }));
  await screen.findByText("/code");
  expect(shell.applyCommands).toHaveBeenCalledWith({ enabled: true, folders: ["/code"], reviewer: "" });
});

it("lists screen and ordinary chats together and remembers which days are folded", () => {
  const today = Date.now();
  const item = (id: string, title: string, time: number) => ({
    id, title, created_at: time, updated_at: time,
  });
  useLoki.setState({
    conversations: [
      item("remarks-1", "主動搭話", today),
      item("c1", "一般聊天", today),
      item("c2", "主動搭話", today - 86400000),
    ],
    openId: "remarks-1",
  });
  const first = render(<App />);
  const group = () => screen.getByRole("button", { name: "今天" });
  const chats = () => within(screen.getByRole("region", { name: "今天" }));
  const screenChat = () => chats().getByRole("button", { name: /看螢幕.*主動搭話/ });
  try {
    expect(screenChat().getAttribute("aria-current")).toBe("true");
    expect(chats().getByRole("button", { name: "一般聊天" })).toBeTruthy();
    expect(chats().getAllByRole("img", { name: "看螢幕" })).toHaveLength(1);
    expect(screen.getByRole("heading", { name: /看螢幕.*主動搭話/ })).toBeTruthy();
    fireEvent.click(group());
    expect(group().getAttribute("aria-expanded")).toBe("false");
    expect(chats().queryByRole("list")).toBeNull();
    const yesterday = within(screen.getByRole("region", { name: "昨天" }));
    expect(yesterday.getByRole("button", { name: "主動搭話" })).toBeTruthy();
    expect(yesterday.queryByRole("img")).toBeNull();
    expect(useLoki.getState().openId).toBe("remarks-1");
    first.unmount();
    render(<App />);
    expect(group().getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(group());
    expect(screenChat()).toBeTruthy();
  } finally {
    localStorage.removeItem("loki.sidebar.collapsed-days");
  }
});
