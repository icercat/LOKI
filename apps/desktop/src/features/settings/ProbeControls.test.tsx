import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ProbeControls } from "./ProbeControls";
import type { Lookup } from "./useModels";

afterEach(cleanup);

it("runs only one model at a time and skips unreadable files", async () => {
  let finish = () => {};
  const probe = vi.fn(async (_name: string, _embedding: boolean) => {});
  probe.mockImplementationOnce(() => new Promise<void>((resolve) => { finish = resolve; }));
  const lookup: Lookup = {
    state: "found", models: ["model", "missing", "vectors"], probe,
    info: {
      vectors: { capabilities: ["embedding"], vram: null },
      missing: { capabilities: [], vram: null, error: 404 },
    },
  };
  render(<ProbeControls lookup={lookup} model="model" names={lookup.models} />);
  expect(probe).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("依序實測 2 個模型"));
  expect(probe.mock.calls).toEqual([["model", false]]);
  finish();
  await waitFor(() => expect(probe.mock.calls).toEqual([["model", false], ["vectors", true]]));
});

it("does not continue after switching hosts", async () => {
  let finish = () => {};
  const probe = vi.fn(() => new Promise<void>((resolve) => { finish = resolve; }));
  const lookup: Lookup = { state: "found", models: ["one", "two"], scope: "first", probe };
  const { rerender } = render(<ProbeControls lookup={lookup} model="one" names={lookup.models} />);
  fireEvent.click(screen.getByText("依序實測 2 個模型"));
  rerender(<ProbeControls lookup={{ ...lookup, scope: "second" }} model="one" names={lookup.models} />);
  finish();
  await Promise.resolve();
  await Promise.resolve();
  expect(probe).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("status")).toBeNull();
});
