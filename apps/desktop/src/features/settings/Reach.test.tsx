import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const platform = vi.hoisted(() => ({
  applyFiles: vi.fn(),
  applySearch: vi.fn(),
  pickFolder: vi.fn(),
  loadSettings: vi.fn(),
}));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...platform,
}));
const { FileSection } = await import("./FileSection");
const { SearchSection } = await import("./SearchSection");

const onApplied = vi.fn();
const apply = () => screen.getByRole<HTMLButtonElement>("button", { name: "套用" });
const choose = (name: string) => fireEvent.click(screen.getByRole("radio", { name }));

beforeEach(() => {
  platform.applyFiles.mockResolvedValue({ mode: "embedded" });
  platform.applySearch.mockResolvedValue({ mode: "embedded" });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("adds and removes folders, and lets files be changed", async () => {
  platform.pickFolder.mockResolvedValue("/b");
  render(<FileSection saved={{ folders: ["/a"], write: false }} onApplied={onApplied} />);
  fireEvent.click(screen.getByRole("button", { name: "加入資料夾" }));
  await waitFor(() => expect(onApplied).toHaveBeenCalledTimes(1));
  expect(platform.applyFiles).toHaveBeenLastCalledWith({ folders: ["/a", "/b"], write: false });
  fireEvent.click(screen.getByRole("button", { name: "移除資料夾：/a" }));
  await waitFor(() => expect(onApplied).toHaveBeenCalledTimes(2));
  expect(platform.applyFiles).toHaveBeenLastCalledWith({ folders: [], write: false });
  fireEvent.click(screen.getByRole("switch", { name: "可以修改檔案" }));
  await waitFor(() => expect(onApplied).toHaveBeenCalledTimes(3));
  expect(platform.applyFiles).toHaveBeenLastCalledWith({ folders: ["/a"], write: true });
});

it("changes nothing when no new folder is chosen", async () => {
  render(<FileSection saved={{ folders: ["/a"], write: true }} onApplied={onApplied} />);
  const add = screen.getByRole<HTMLButtonElement>("button", { name: "加入資料夾" });
  for (const picked of [null, "/a"]) {
    platform.pickFolder.mockResolvedValueOnce(picked);
    fireEvent.click(add);
    await waitFor(() => expect(add.disabled).toBe(false));
  }
  expect(platform.pickFolder).toHaveBeenCalledTimes(2);
  expect(platform.applyFiles).not.toHaveBeenCalled();
});

it("says who gets to see a search, and asks only for what the service needs", async () => {
  render(
    <SearchSection saved={{ kind: "exa", base_url: "", has_key: false }} onApplied={onApplied} />,
  );
  expect(screen.getByText(/傳給 Exa/)).toBeTruthy();
  // A key only raises the limit here.
  expect(screen.getByLabelText<HTMLInputElement>("API 金鑰").placeholder).toBe("可以不填");
  expect(apply().disabled).toBe(false);

  choose("SearXNG");
  expect(apply().disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("網址"), { target: { value: " http://nas:8080 " } });
  fireEvent.click(apply());
  await waitFor(() => expect(onApplied).toHaveBeenCalled());
  const searxng = { kind: "searxng", base_url: "http://nas:8080", api_key: null };
  expect(platform.applySearch).toHaveBeenLastCalledWith(searxng);

  choose("Tavily");
  expect(apply().disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("API 金鑰"), { target: { value: "key" } });
  fireEvent.click(apply());
  await waitFor(() => expect(onApplied).toHaveBeenCalledTimes(2));
  const tavily = { kind: "tavily", base_url: "", api_key: "key" };
  expect(platform.applySearch).toHaveBeenLastCalledWith(tavily);
});

it("keeps a stored key with its own service", () => {
  render(
    <SearchSection saved={{ kind: "brave", base_url: "", has_key: true }} onApplied={onApplied} />,
  );
  expect(screen.getByLabelText<HTMLInputElement>("API 金鑰").placeholder).toBe("已儲存");
  expect(apply().disabled).toBe(false);
  choose("Tavily");
  expect(screen.getByLabelText<HTMLInputElement>("API 金鑰").placeholder).toBe("");
  expect(apply().disabled).toBe(true);
});
