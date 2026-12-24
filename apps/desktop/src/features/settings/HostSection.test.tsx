import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Settings } from "../../lib/platform";

const platform = vi.hoisted(() => ({
  findHosts: vi.fn(),
  useEmbeddedHost: vi.fn(),
  useRemoteHost: vi.fn(),
}));
vi.mock("../../lib/platform", async (original) => ({
  ...(await original<typeof import("../../lib/platform")>()),
  ...platform,
  isDesktop: true,
}));
const { HostSection } = await import("./HostSection");

const HOSTS = [
  { name: "書房", address: "192.168.1.5:25654" },
  { name: "nas", address: "192.168.1.12:25654" },
];
const onChanged = vi.fn();
const own = { mode: "embedded", remote_url: "" } as Settings;
const again = () => screen.getByRole("button", { name: "重新尋找" });
const address = () => screen.getByLabelText<HTMLInputElement>("位址");
const openRemote = () => {
  render(<HostSection values={own} onChanged={onChanged} />);
  expect(platform.findHosts).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("radio", { name: "另一台主機" }));
};

beforeEach(() => {
  platform.findHosts.mockResolvedValue(HOSTS);
  platform.useRemoteHost.mockResolvedValue({ mode: "remote" });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("looks for hosts by itself, and a picked one only needs its token", async () => {
  openRemote();
  expect(screen.getByRole("status").textContent).toBe("尋找中…");
  const host = await screen.findByRole("button", { name: /書房/ });
  expect(platform.findHosts).toHaveBeenCalledTimes(1);
  expect(host.getAttribute("aria-pressed")).toBe("false");

  fireEvent.click(host);
  expect(address().value).toBe("192.168.1.5:25654");
  expect(host.getAttribute("aria-pressed")).toBe("true");
  const token = screen.getByLabelText("權杖");
  expect(document.activeElement).toBe(token);

  fireEvent.change(token, { target: { value: "loki_x" } });
  fireEvent.click(screen.getByRole("button", { name: "連線" }));
  await waitFor(() => expect(onChanged).toHaveBeenCalled());
  expect(platform.useRemoteHost).toHaveBeenCalledWith("ws://192.168.1.5:25654/v1/ws", "loki_x");
});

it("says what to check when there is none, and looks again", async () => {
  platform.findHosts.mockResolvedValueOnce([]);
  openRemote();
  await screen.findByText(/沒有找到主機/);
  fireEvent.change(address(), { target: { value: "10.0.0.2" } });

  fireEvent.click(again());
  expect(screen.getByRole("status").textContent).toBe("尋找中…");
  // Once at a time is enough.
  fireEvent.click(again());
  await screen.findByRole("button", { name: /nas/ });
  expect(platform.findHosts).toHaveBeenCalledTimes(2);
  expect(address().value).toBe("10.0.0.2");
});

it("still takes a typed address when looking fails", async () => {
  platform.findHosts.mockRejectedValue("目前無法尋找主機");
  openRemote();
  await screen.findByText("目前無法尋找主機");
  fireEvent.change(address(), { target: { value: "10.0.0.2" } });
  fireEvent.change(screen.getByLabelText("權杖"), { target: { value: "t" } });
  fireEvent.click(screen.getByRole("button", { name: "連線" }));
  await waitFor(() =>
    expect(platform.useRemoteHost).toHaveBeenCalledWith("ws://10.0.0.2:25654/v1/ws", "t"),
  );
});
