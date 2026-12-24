import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ModelSettings } from "../../lib/platform";

const platform = vi.hoisted(() => ({ listModels: vi.fn(), codexStatus: vi.fn() }));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...platform,
}));

const { ReviewerField } = await import("./ReviewerField");

const ollama: ModelSettings = {
  kind: "openai_compatible",
  base_url: "http://127.0.0.1:11434/v1",
  model: "chat",
  key_url: null,
};
const save = vi.fn();
const show = (reviewer: string, chat = ollama) =>
  render(
    <ReviewerField chat={chat} reviewer={reviewer} isDisabled={false} onEdit={vi.fn()} onSave={save} />,
  );
const options = () =>
  [...screen.getByRole<HTMLSelectElement>("combobox").options].map(({ value }) => value);

beforeEach(() => {
  platform.listModels.mockResolvedValue(["chat", "small", "bge-m3"]);
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("offers the chat model and what the service has, and saves a choice at once", async () => {
  show("");
  await waitFor(() => expect(options()).toEqual(["", "chat", "small"]));
  expect(screen.queryByText(/占用更多顯示記憶體/)).toBeNull();
  fireEvent.change(screen.getByRole("combobox"), { target: { value: "small" } });
  expect(save).toHaveBeenCalledWith("small");
});

it("keeps a model the service does not list, and says that it takes room", async () => {
  show("gone");
  await waitFor(() => expect(options()).toEqual(["", "gone", "chat", "small"]));
  expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("gone");
  expect(screen.getByText(/占用更多顯示記憶體/)).toBeTruthy();
});

it("lists what the ChatGPT account may use", async () => {
  platform.codexStatus.mockResolvedValue({ state: "ready", models: ["gpt-a"] });
  show("", { kind: "codex", base_url: "", model: "gpt-b", key_url: null });
  await waitFor(() => expect(options()).toEqual(["", "gpt-a"]));
  expect(platform.listModels).not.toHaveBeenCalled();
});

it("takes a name by hand when there is no list", async () => {
  platform.listModels.mockRejectedValue("refused");
  show("small");
  const field = await screen.findByRole<HTMLInputElement>("textbox");
  fireEvent.blur(field);
  expect(save).toHaveBeenCalledWith("small");
});
