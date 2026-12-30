import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { HelperView, MemoryChange, ModelChange, Session, Settings } from "../../lib/platform";
import type { Conversation } from "../../protocol/Conversation";
import type { HostStatus } from "../../protocol/HostStatus";

const session: Session = { mode: "embedded", url: "", token: "", device_name: "pc", error: null };
const untouched = {
  mode: "embedded",
  model: { kind: "scripted", base_url: "", model: "", key_url: null },
  memory: { kind: "lexical", base_url: "", model: "", has_key: false },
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
  codexSignIn: vi.fn(),
  applyHearing: vi.fn(),
  applyMemory: vi.fn(),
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
  shell.applyHearing.mockImplementation(async (hearing: Settings["hearing"]) => {
    saved = { ...saved, hearing };
    return { ...session };
  });
  shell.applyMemory.mockImplementation(async ({ api_key, ...memory }: MemoryChange) => {
    saved = { ...saved, memory: { ...memory, has_key: api_key !== null } };
    return { ...session };
  });
  shell.setAvatar.mockImplementation(async (avatar: Settings["avatar"]) => avatar);
  shell.helperStatus.mockResolvedValue(waiting);
  useWelcome.setState({ isOpen: false, step: "meet", startedIn: null });
  useHelpers.setState({ voice: undefined, hearing: undefined, memory: undefined });
  useLoki.setState(
    { ...initial, session, link: "online", openId: "c1", loaded: true, conversations: [chat], status },
    true,
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const goOn = () => fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });
const showStep = async (step: "brain" | "memory" | "voice" | "character" | "ready") => {
  render(<App />);
  await screen.findByRole("heading", { name: "嗨，我是 Loki" });
  act(() => useWelcome.setState({ step }));
};
const settled = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)));

it("offers a local character-only opt-in when Windows has reduced motion", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  await showStep("character");
  await screen.findByText(/系統已減少動畫/);
  const toggle = screen.getByRole("switch", { name: "只開啟 Loki 角色動畫" });
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  press("下一步");
  await screen.findByText("住在桌面上");
  press("上一步");
  expect((await screen.findByRole("switch", { name: "只開啟 Loki 角色動畫" }))
    .getAttribute("aria-checked")).toBe("true");
});

it("keeps the character step quiet when animations are already on", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  await showStep("character");
  await screen.findByText("你想看到誰？");
  expect(screen.queryByText(/系統已減少動畫/)).toBeNull();
});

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
  expect(shell.listModels).toHaveBeenCalledWith("openai_compatible", "http://127.0.0.1:11434/v1", null);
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
  await screen.findByRole("heading", { name: "我會記得你說過的事" });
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
  await screen.findByRole("heading", { name: "我會記得你說過的事" });
  expect(shell.applyModel).not.toHaveBeenCalled();
});

it("remembers with a model that Ollama has already", async () => {
  await showStep("memory");
  // Nothing has to be chosen to go on.
  expect(await screen.findByRole("button", { name: /下載並安裝/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "就用這個" })).toBeNull();
  fireEvent.click(screen.getByRole("radio", { name: "Ollama" }));
  await waitFor(() => expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("nomic-embed-text"));
  expect(screen.queryByRole("option", { name: "qwen" })).toBeNull();
  press("就用這個");
  await screen.findByText("你說過的，我都想得起來");
  expect(shell.applyMemory).toHaveBeenCalledWith({
    kind: "openai_compatible",
    base_url: "http://127.0.0.1:11434/v1",
    model: "nomic-embed-text",
    api_key: null,
  });
  press("下一步");
  await screen.findByRole("heading", { name: "用說的也可以" });
});

it("takes the built-in memory into use once it has arrived", async () => {
  await showStep("memory");
  const install = await screen.findByRole("button", { name: /下載並安裝/ });
  shell.helperInstall.mockResolvedValue({ ...waiting, installing: true });
  shell.helperStatus.mockResolvedValue({ ...waiting, installed: true, bytes_here: 1_000 });
  fireEvent.click(install);
  await waitFor(() => expect(useLoki.getState().notice).toBe("記憶模型已裝好"));
  expect(shell.applyMemory).toHaveBeenCalledWith({ kind: "built_in", base_url: "", model: "", api_key: null });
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

const showVoice = () => {
  openWelcome();
  useWelcome.setState({ step: "voice" });
  render(<App />);
};
const listener = (name: string) => screen.findByRole("radio", { name });

it("lets ChatGPT listen while another model thinks", async () => {
  saved = { ...untouched, model: { ...untouched.model, kind: "openai_compatible", model: "qwen" } };
  shell.codexStatus.mockResolvedValue({ state: "signed_out" });
  shell.codexSignIn.mockResolvedValue({ state: "ready", models: ["a"] });
  showVoice();
  expect((await listener("內建")).getAttribute("aria-checked")).toBe("true");
  fireEvent.click(await listener("ChatGPT"));
  const use = await screen.findByRole<HTMLButtonElement>("button", { name: "用 ChatGPT 聽寫" });
  expect(use.disabled).toBe(true);
  fireEvent.click(await screen.findByRole("button", { name: "用 ChatGPT 登入" }));
  await waitFor(() => expect(use.disabled).toBe(false));
  // Signing in alone sends no recording anywhere.
  expect(shell.applyHearing).not.toHaveBeenCalled();
  fireEvent.click(use);
  await screen.findByRole("button", { name: "下一步" });
  expect(shell.applyHearing).toHaveBeenCalledWith({ kind: "codex", base_url: "" });
  expect(shell.applyModel).not.toHaveBeenCalled();
});

it("suggests ChatGPT for listening when it is what thinks, and can be passed over", async () => {
  saved = { ...untouched, model: { ...untouched.model, kind: "codex", model: "a" } };
  shell.codexStatus.mockResolvedValue({ state: "ready", models: ["a"] });
  showVoice();
  expect((await listener("ChatGPT")).getAttribute("aria-checked")).toBe("true");
  press("先跳過");
  await screen.findByRole("heading", { name: "你想看到誰？" });
  expect(shell.applyHearing).not.toHaveBeenCalled();
});

it("does not take a finished download into use when ChatGPT was chosen meanwhile", async () => {
  shell.codexStatus.mockResolvedValue({ state: "ready", models: ["a"] });
  await showStep("voice");
  const running = { ...waiting, installing: true };
  shell.helperInstall.mockResolvedValue(running);
  shell.helperStatus.mockResolvedValue(running);
  const [install] = await screen.findAllByRole("button", { name: /下載並安裝/ });
  fireEvent.click(install as HTMLElement);
  fireEvent.click(await listener("ChatGPT"));
  const use = await screen.findByRole<HTMLButtonElement>("button", { name: "用 ChatGPT 聽寫" });
  await waitFor(() => expect(use.disabled).toBe(false));
  fireEvent.click(use);
  await screen.findByRole("button", { name: "下一步" });
  shell.helperStatus.mockResolvedValue({ ...waiting, installed: true });
  await waitFor(() => expect(useLoki.getState().notice).toBe("聽寫已下載，可以在設定裡改用"), { timeout: 3_000 });
  expect(shell.applyHearing).toHaveBeenCalledTimes(1);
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
