import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const platform = vi.hoisted(() => ({
  codexStatus: vi.fn(),
  codexSignIn: vi.fn(),
  applyModel: vi.fn(),
  listModels: vi.fn(),
  modelCapabilities: vi.fn(),
}));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...platform,
}));
const { ModelSection } = await import("./ModelSection");

const show = () => {
  render(
    <ModelSection
      saved={{ kind: "scripted", base_url: "", model: "", key_url: null }}
      onApplied={vi.fn()}
    />,
  );
  fireEvent.click(screen.getByRole("radio", { name: "ChatGPT" }));
};
const apply = () => screen.getByRole<HTMLButtonElement>("button", { name: "套用" });

const defaults = {
  openai_compatible: { context_tokens: 32768, max_output_tokens: 2048 },
  anthropic_compatible: { context_tokens: 32768, max_output_tokens: 8192 },
  codex: { context_tokens: 65536, max_output_tokens: 8192 },
};
const saved = { kind: "openai_compatible" as const, base_url: "http://127.0.0.1:11434/v1",
  model: "gemma", key_url: null, limits: defaults.openai_compatible, token_defaults: defaults };
const input = (label: RegExp) => screen.getByLabelText<HTMLInputElement>(label);

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("compares the running Ollama context to the form, validates and saves a custom output limit", async () => {
  platform.listModels.mockResolvedValue(["gemma"]);
  platform.modelCapabilities.mockResolvedValue({ gemma: { capabilities: [], vram: null, loaded_context: 16384 } });
  platform.applyModel.mockResolvedValue({});
  render(<ModelSection saved={saved} onApplied={vi.fn()} />);
  expect(input(/上下文長度/).value).toBe("32768");
  expect(input(/輸出上限/).value).toBe("2048");
  await screen.findByText(/超過 Ollama 目前的容量/);
  const output = input(/輸出上限/);
  for (const value of ["", "0", "-1", "1.5", "32768", "4294967296"]) {
    fireEvent.change(output, { target: { value } });
    expect(apply().disabled).toBe(true);
  }
  fireEvent.click(screen.getByText("恢復預設額度"));
  expect(output.value).toBe("2048");
  fireEvent.change(output, { target: { value: "4096" } });
  screen.getByText("28,672");
  fireEvent.change(input(/上下文長度/), { target: { value: "16384" } });
  expect(screen.queryByText(/超過 Ollama 目前的容量/)).toBeNull();
  fireEvent.click(apply());
  await waitFor(() => expect(platform.applyModel).toHaveBeenCalledWith(expect.objectContaining({
    model: "gemma", limits: { context_tokens: 16384, max_output_tokens: 4096 },
  })));
});

it("shows the fixed ChatGPT reservation and keeps budgets isolated across services", async () => {
  platform.codexStatus.mockResolvedValue({ state: "ready", models: ["a"] });
  render(<ModelSection saved={saved} onApplied={vi.fn()} />);
  fireEvent.change(input(/上下文長度/), { target: { value: "12000" } });
  fireEvent.click(screen.getByRole("radio", { name: "ChatGPT" }));
  await screen.findByText("已用 ChatGPT 帳號登入");
  expect(input(/固定預留/).readOnly).toBe(true);
  expect(input(/固定預留/).value).toBe("8192");
  expect(input(/上下文長度/).value).toBe("65536");
  fireEvent.change(input(/上下文長度/), { target: { value: "8192" } });
  expect(apply().disabled).toBe(true);
  fireEvent.click(screen.getByRole("radio", { name: "其他服務" }));
  fireEvent.click(screen.getByRole("radio", { name: "Anthropic 相容" }));
  expect(input(/輸出上限/).value).toBe("8192");
  expect(input(/上下文長度/).value).toBe("32768");
});

it("does not let a legacy host silently ignore a limit change", () => {
  render(<ModelSection saved={{ ...saved, limits: undefined, token_defaults: undefined }} onApplied={vi.fn()} />);
  screen.getByText(/請將主機更新至 0.3.23/);
  expect(screen.queryByLabelText(/上下文長度/)).toBeNull();
});

it("signs in, offers the models of the account and saves no address", async () => {
  platform.codexStatus.mockResolvedValue({ state: "signed_out" });
  platform.codexSignIn.mockResolvedValue({ state: "ready", models: ["a", "b"] });
  platform.applyModel.mockResolvedValue({});
  show();
  fireEvent.click(await screen.findByRole("button", { name: "用 ChatGPT 登入" }));
  fireEvent.change(await screen.findByRole("combobox"), { target: { value: "b" } });
  fireEvent.click(apply());
  await waitFor(() =>
    expect(platform.applyModel).toHaveBeenCalledWith({
      kind: "codex",
      base_url: "",
      model: "b",
      api_key: null,
    }),
  );
});

it("says how to get Codex, and looks again when asked", async () => {
  platform.codexStatus.mockResolvedValueOnce({ state: "no_program" });
  show();
  await screen.findByText(/chatgpt\.com\/codex\/install/);
  expect(apply().disabled).toBe(true);
  platform.codexStatus.mockResolvedValueOnce({ state: "ready", models: ["a"] });
  fireEvent.click(screen.getByRole("button", { name: "重新檢查" }));
  await screen.findByText("已用 ChatGPT 帳號登入");
});

it("keeps the way to sign in after a failure", async () => {
  platform.codexStatus.mockResolvedValue({ state: "signed_out" });
  platform.codexSignIn.mockRejectedValue("沒有登入成功");
  show();
  fireEvent.click(await screen.findByRole("button", { name: "用 ChatGPT 登入" }));
  await screen.findByRole("alert");
  await screen.findByRole("button", { name: "用 ChatGPT 登入" });
});

it("asks an Anthropic compatible service in its own way", async () => {
  platform.listModels.mockResolvedValue(["claude"]);
  platform.applyModel.mockResolvedValue({});
  show();
  fireEvent.click(screen.getByRole("radio", { name: "其他服務" }));
  fireEvent.click(screen.getByRole("radio", { name: "Anthropic 相容" }));
  const url = "https://api.anthropic.com";
  fireEvent.change(screen.getByPlaceholderText(url), { target: { value: url } });
  fireEvent.change(screen.getByPlaceholderText("不需要時留空"), { target: { value: "k" } });
  fireEvent.change(await screen.findByRole("combobox"), { target: { value: "claude" } });
  expect(platform.listModels).toHaveBeenLastCalledWith("anthropic_compatible", url, "k");
  fireEvent.click(apply());
  await waitFor(() =>
    expect(platform.applyModel).toHaveBeenCalledWith({
      kind: "anthropic_compatible",
      base_url: url,
      model: "claude",
      api_key: "k",
    }),
  );
});
