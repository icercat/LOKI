import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { HelperView, ModelChange, Session, Settings } from "../../lib/platform";
import type { Conversation } from "../../protocol/Conversation";
import type { HostStatus } from "../../protocol/HostStatus";

const session: Session = { mode: "embedded", url: "", token: "", device_name: "pc", error: null };
const untouched = {
  mode: "embedded",
  model: { kind: "scripted", base_url: "", model: "", key_url: null },
  voice: { kind: "off", base_url: "" },
  hearing: { kind: "off", base_url: "" },
  avatar: { shown: false, size: 150, roams: true },
  shortcut: "Control+Alt+KeyL",
  shortcut_problem: null,
} as unknown as Settings;
const waiting: HelperView = {
  offered: true,
  installed: false,
  installing: false,
  bytes: 1_000,
  bytes_here: 0,
  vram_mb: 0,
  problem: null,
};
const chat: Conversation = { id: "c1", title: "", created_at: 0, updated_at: 0 };
const status = { model_slot: "openai_compatible", model: "qwen", model_state: "ready" } as HostStatus;

const shell = vi.hoisted(() => ({
  loadSettings: vi.fn(),
  listModels: vi.fn(),
  applyModel: vi.fn(),
  setAvatar: vi.fn(),
  helperStatus: vi.fn(),
  helperInstall: vi.fn(),
  codexStatus: vi.fn(),
  applyHearing: vi.fn(),
  onOpenConversation: vi.fn(async () => () => undefined),
}));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...shell,
  isDesktop: true,
}));
vi.mock("../../state/store", async (original) => ({
  ...(await original<typeof import("../../state/store")>()),
  connect: vi.fn((next: Session) => useLoki.setState({ session: next })),
}));

const { useLoki } = await import("../../state/store");
const { useWelcome, openWelcome } = await import("../../state/welcome");
const { useHelpers } = await import("../../state/helpers");
const { App } = await import("../../App");
const initial = useLoki.getState();

let saved: Settings;
beforeEach(() => {
  localStorage.clear();
  HTMLElement.prototype.scrollTo = vi.fn() as typeof HTMLElement.prototype.scrollTo;
  saved = untouched;
  shell.loadSettings.mockImplementation(async () => saved);
  shell.listModels.mockResolvedValue(["nomic-embed-text", "qwen", "gemma"]);
  shell.applyModel.mockImplementation(async ({ kind, base_url, model }: ModelChange) => {
    saved = { ...saved, model: { kind, base_url, model, key_url: null } };
    return { ...session };
  });
  shell.setAvatar.mockImplementation(async (avatar: Settings["avatar"]) => avatar);
  shell.helperStatus.mockResolvedValue(waiting);
  useWelcome.setState({ isOpen: false, step: "meet", startedIn: null });
  useHelpers.setState({ voice: undefined, hearing: undefined });
  useLoki.setState(
    { ...initial, session, link: "online", openId: "c1", loaded: true, conversations: [chat], status },
    true,
  );
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const goOn = () => fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });
const showStep = async (step: "brain" | "voice" | "character" | "ready") => {
  render(<App />);
  await screen.findByRole("heading", { name: "嗨，我是 Loki" });
  act(() => useWelcome.setState({ step }));
};
const settled = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)));

it("opens by itself when nobody has used the app yet", async () => {
  render(<App />);
  const heading = await screen.findByRole("heading", { name: "嗨，我是 Loki" });
  expect(document.activeElement).toBe(heading);
});

it.each([
  ["something was said", () => useLoki.setState({ conversations: [{ ...chat, title: "你好" }] })],
  ["a model was chosen", () => void (saved = { ...untouched, model: { ...untouched.model, kind: "codex" } })],
  ["it was finished before", () => localStorage.setItem("loki.welcomed", "1")],
  ["another host is used", () => useLoki.setState({ session: { ...session, mode: "remote" } })],
])("stays away when %s", async (_, prepare) => {
  prepare();
  render(<App />);
  await settled();
  expect(screen.queryByRole("heading", { name: "嗨，我是 Loki" })).toBeNull();
  expect(screen.getByText("想聊什麼")).toBeTruthy();
});

it("finds Ollama, picks a model that can chat and says that it works", async () => {
  await showStep("brain");
  await screen.findByText("找到 Ollama 了");
  expect(shell.listModels).toHaveBeenCalledWith("http://127.0.0.1:11434/v1", null);
  await waitFor(() => expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("qwen"));
  press("接上");
  await screen.findByText("接好了，我可以思考了");
  expect(shell.applyModel).toHaveBeenCalledWith({
    kind: "openai_compatible",
    base_url: "http://127.0.0.1:11434/v1",
    model: "qwen",
    api_key: null,
  });
  press("下一步");
  await screen.findByRole("heading", { name: "用說的也可以" });
});

it("does not claim that a model works when the host cannot reach it", async () => {
  useLoki.setState({ status: { ...status, model_state: "unreachable" } });
  await showStep("brain");
  await screen.findByText("找到 Ollama 了");
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "接上" }).disabled).toBe(false));
  press("接上");
  await screen.findByRole("button", { name: "下一步" });
  expect(screen.queryByText("接好了，我可以思考了")).toBeNull();
});

it("looks for Ollama again, and can be passed over without it", async () => {
  shell.listModels.mockRejectedValue("refused");
  await showStep("brain");
  await screen.findByText("沒有找到 Ollama");
  shell.listModels.mockResolvedValue(["qwen"]);
  press("再找一次");
  await screen.findByText("找到 Ollama 了");
  press("先跳過");
  await screen.findByRole("heading", { name: "用說的也可以" });
  expect(shell.applyModel).not.toHaveBeenCalled();
});

it("goes on while a download runs", async () => {
  const running = { ...waiting, installing: true, bytes_here: 100 };
  await showStep("voice");
  const [install] = await screen.findAllByRole("button", { name: /下載並安裝/ });
  shell.helperInstall.mockResolvedValue(running);
  shell.helperStatus.mockResolvedValue(running);
  fireEvent.click(install as HTMLElement);
  await screen.findByText("我會繼續下載，先往下走吧");
  goOn();
  await screen.findByRole("heading", { name: "你想看到誰？" });
  shell.helperStatus.mockResolvedValue({ ...waiting, problem: "stopped" });
  await settled();
});

it("lets ChatGPT listen when it is what thinks", async () => {
  saved = { ...untouched, model: { ...untouched.model, kind: "codex", model: "a" } };
  shell.applyHearing.mockResolvedValue(session);
  openWelcome();
  useWelcome.setState({ step: "voice" });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "用 ChatGPT 聽寫" }));
  await waitFor(() => expect(shell.applyHearing).toHaveBeenCalledWith({ kind: "codex", base_url: "" }));
});

it("ends in the empty conversation with something to ask, and never comes back unasked", async () => {
  await showStep("ready");
  fireEvent.click(await screen.findByRole("switch", { name: "住在桌面上" }));
  await screen.findByText("我會在桌面上陪你");
  press("開始聊天");
  await screen.findByRole("button", { name: "你能幫我做什麼？" });
  expect(localStorage.getItem("loki.welcomed")).toBe("1");
  cleanup();
  render(<App />);
  await settled();
  expect(screen.queryByRole("heading", { name: "嗨，我是 Loki" })).toBeNull();
});

it("leaves out what belongs to another host", async () => {
  useLoki.setState({ session: { ...session, mode: "remote" } });
  render(<App />);
  act(openWelcome);
  await screen.findByRole("heading", { name: "嗨，我是 Loki" });
  goOn();
  await screen.findByRole("heading", { name: "你想看到誰？" });
  press("上一步");
  await screen.findByRole("heading", { name: "嗨，我是 Loki" });
});
