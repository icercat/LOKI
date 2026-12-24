import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { MemorySettings, Settings } from "../../lib/platform";

const shell = vi.hoisted(() => ({
  listModels: vi.fn(),
  applyMemory: vi.fn(),
  helperStatus: vi.fn(),
}));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...shell,
}));

const { MemorySection } = await import("./MemorySection");
const { useHelpers } = await import("../../state/helpers");

const helper = { offered: true, installed: false, installing: false, bytes: 1, bytes_here: 0, vram_mb: 0, problem: null };
const lexical: MemorySettings = { kind: "lexical", base_url: "", model: "", has_key: false };
const show = (memory: MemorySettings) =>
  render(<MemorySection values={{ memory } as Settings} canManage={false} onApplied={vi.fn()} />);
const pick = (name: string) => fireEvent.click(screen.getByRole("radio", { name }));

beforeEach(() => {
  useHelpers.setState({ memory: undefined });
  shell.helperStatus.mockResolvedValue(helper);
  shell.applyMemory.mockResolvedValue({});
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("prefers the model that knows Chinese among those Ollama has", async () => {
  shell.listModels.mockResolvedValue(["qwen", "nomic-embed-text", "snowflake-arctic-embed2:latest"]);
  show(lexical);
  pick("Ollama");
  const models = await screen.findByRole<HTMLSelectElement>("combobox");
  await waitFor(() => expect(models.value).toBe("snowflake-arctic-embed2:latest"));
  expect(models.options).toHaveLength(2);
});

it("says what to run when Ollama has no such model, and looks again", async () => {
  shell.listModels.mockResolvedValue(["qwen"]);
  show(lexical);
  pick("Ollama");
  await screen.findByText("ollama pull snowflake-arctic-embed2");
  shell.listModels.mockResolvedValue(["bge-m3"]);
  fireEvent.click(screen.getByRole("button", { name: "再找一次" }));
  expect((await screen.findByRole<HTMLSelectElement>("combobox")).options).toHaveLength(1);
});

it("sends a key only when one was typed, and never to another address", async () => {
  shell.listModels.mockRejectedValue("refused");
  show({ kind: "openai_compatible", base_url: "https://one.example/v1", model: "m", has_key: true });
  expect(screen.getByLabelText<HTMLInputElement>("API 金鑰").placeholder).toBe("已儲存");
  fireEvent.change(screen.getByLabelText("API 金鑰"), { target: { value: "secret" } });
  fireEvent.change(screen.getByLabelText("網址"), { target: { value: "https://two.example/v1" } });
  expect(screen.getByLabelText<HTMLInputElement>("API 金鑰").placeholder).toBe("不需要時留空");
  fireEvent.click(screen.getByRole("button", { name: "套用" }));
  await waitFor(() => expect(shell.applyMemory).toHaveBeenCalled());
  expect(shell.applyMemory.mock.calls[0]?.[0]).toMatchObject({ base_url: "https://two.example/v1", api_key: null });
});

it("offers the built-in one only when it is here", async () => {
  show(lexical);
  pick("內建");
  await screen.findByRole("button", { name: /下載並安裝/ });
  expect(screen.queryByRole("button", { name: "套用" })).toBeNull();
  shell.helperStatus.mockResolvedValue({ ...helper, installed: true });
  useHelpers.setState({ memory: { ...helper, installed: true } });
  fireEvent.click(await screen.findByRole("button", { name: "套用" }));
  await waitFor(() =>
    expect(shell.applyMemory).toHaveBeenCalledWith({ kind: "built_in", base_url: "", model: "", api_key: null }),
  );
});
