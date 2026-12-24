import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const platform = vi.hoisted(() => ({
  codexStatus: vi.fn(),
  codexSignIn: vi.fn(),
  applyModel: vi.fn(),
  listModels: vi.fn(),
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

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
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
