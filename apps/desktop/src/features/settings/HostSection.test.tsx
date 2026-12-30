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
vi.mock("../../state/store", async (original) => ({
  ...(await original<typeof import("../../state/store")>()),
  connect: vi.fn(),
  openSettings: vi.fn(),
}));
const { connect, openSettings, useLoki } = await import("../../state/store");
const initial = useLoki.getState();
const { HostSection } = await import("./HostSection");

const HOSTS = [
  { name: "書房", address: "192.168.1.5:25655" },
  { name: "nas", address: "192.168.1.12:25655" },
];
const onChanged = vi.fn();
const own = { mode: "embedded", remote_url: "" } as Settings;
const again = () => screen.getByRole("button", { name: "重新尋找" });
const address = () => screen.getByLabelText<HTMLInputElement>("位址");
const token = () => screen.getByLabelText<HTMLInputElement>("權杖");
const submit = () => screen.getByRole<HTMLButtonElement>("button", { name: "連線" });
const choose = (name: string) => fireEvent.click(screen.getByRole("radio", { name }));
const enter = (input: HTMLElement, value: string) => fireEvent.change(input, { target: { value } });
const openTailscale = () => {
  render(<HostSection values={own} onChanged={onChanged} />);
  expect(screen.getByRole("radio", { name: "這台電腦" }).getAttribute("aria-checked")).toBe("true");
  choose("Tailscale");
};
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
  useLoki.setState(initial, true);
  vi.clearAllMocks();
});

it("looks for hosts by itself, and a picked one only needs its token", async () => {
  openRemote();
  expect(screen.getByRole("status").textContent).toBe("尋找中…");
  const host = await screen.findByRole("button", { name: /書房/ });
  expect(platform.findHosts).toHaveBeenCalledTimes(1);
  expect(host.getAttribute("aria-pressed")).toBe("false");

  fireEvent.click(host);
  expect(address().value).toBe("192.168.1.5:25655");
  expect(host.getAttribute("aria-pressed")).toBe("true");
  const token = screen.getByLabelText("權杖");
  expect(document.activeElement).toBe(token);

  fireEvent.change(token, { target: { value: "loki_x" } });
  fireEvent.click(screen.getByRole("button", { name: "連線" }));
  await waitFor(() => expect(onChanged).toHaveBeenCalled());
  expect(platform.useRemoteHost).toHaveBeenCalledWith("ws://192.168.1.5:25655/v1/ws", "loki_x");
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
    expect(platform.useRemoteHost).toHaveBeenCalledWith("ws://10.0.0.2:25655/v1/ws", "t"),
  );
});

it("uses the existing pairing flow for a manually checked Tailscale address without discovery", async () => {
  openTailscale();
  expect(screen.queryByText("附近的主機")).toBeNull();
  expect(screen.getByText(/安裝.*Tailscale/)).toBeTruthy();
  expect(screen.getByText(/核對.*位址.*重新輸入.*權杖/)).toBeTruthy();
  enter(address(), " 100.86.12.34:31415 ");
  expect(submit().disabled).toBe(true);
  enter(token(), " fresh ");
  expect(platform.useRemoteHost).not.toHaveBeenCalled();
  fireEvent.click(submit());
  await waitFor(() => expect(onChanged).toHaveBeenCalledWith({ mode: "remote" }));
  expect(platform.useRemoteHost).toHaveBeenCalledExactlyOnceWith("ws://100.86.12.34:31415/v1/ws", "fresh");
  expect(openSettings).toHaveBeenCalledWith(false);
  expect(platform.findHosts).not.toHaveBeenCalled();
  expect(platform.useEmbeddedHost).not.toHaveBeenCalled();
  expect(token().value).toBe("");
});

it("keeps a saved MagicDNS endpoint manual and never falls back after a failed connection", async () => {
  const url = "wss://node.example.ts.net/v1/ws";
  platform.useRemoteHost.mockRejectedValueOnce("連線失敗");
  render(<HostSection values={{ ...own, mode: "remote", remote_url: url }} onChanged={onChanged} />);
  expect(screen.getByRole("radio", { name: "Tailscale" }).getAttribute("aria-checked")).toBe("true");
  expect(address().value).toBe(url);
  expect(token().value).toBe("");
  enter(token(), "fresh");
  fireEvent.click(submit());
  expect((await screen.findByRole("alert")).textContent).toContain("連線失敗");
  expect(platform.useRemoteHost).toHaveBeenCalledExactlyOnceWith(url, "fresh");
  expect(openSettings).not.toHaveBeenCalled();
  expect(token().value).toBe("");
  expect(platform.findHosts).not.toHaveBeenCalled();
  expect(platform.useEmbeddedHost).not.toHaveBeenCalled();
  expect(onChanged).not.toHaveBeenCalled();
});

it("qualifies a short name before sending credentials and forgets them if the tailnet changes", async () => {
  openTailscale();
  enter(address(), "Node-2:8088");
  expect(token().disabled).toBe(true);
  expect(submit().disabled).toBe(true);
  const domain = screen.getByLabelText("MagicDNS 網域");
  enter(domain, "example.local");
  fireEvent.submit(submit().form!);
  expect(platform.useRemoteHost).not.toHaveBeenCalled();
  enter(domain, "previous.ts.net");
  enter(token(), "previous");
  enter(domain, "example.ts.net");
  expect(token().value).toBe("");
  expect(screen.getByText(/node-2\.example\.ts\.net:8088/)).toBeTruthy();
  enter(token(), "fresh");
  fireEvent.click(submit());
  await waitFor(() => expect(platform.useRemoteHost).toHaveBeenCalledExactlyOnceWith(
    "ws://node-2.example.ts.net:8088/v1/ws", "fresh",
  ));
  expect(platform.findHosts).not.toHaveBeenCalled();
});

it("accepts a short name in the saved MagicDNS domain without reusing the old token", async () => {
  const remote_url = "ws://node.example.ts.net:25655/v1/ws";
  render(<HostSection values={{ ...own, mode: "remote", remote_url }} onChanged={onChanged} />);
  enter(token(), "previous");
  enter(address(), "node-2");
  expect(screen.getByLabelText<HTMLInputElement>("MagicDNS 網域").value).toBe("example.ts.net");
  expect(token().value).toBe("");
  enter(token(), "fresh");
  fireEvent.click(submit());
  await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
  expect(platform.useRemoteHost).toHaveBeenCalledExactlyOnceWith("ws://node-2.example.ts.net:25655/v1/ws", "fresh");
  expect(platform.findHosts).not.toHaveBeenCalled();
});

it("never sends a Tailscale token to an ordinary LAN or unrecognised address, even on form submit", () => {
  openTailscale();
  for (const value of ["192.168.1.8", "nas.local", "ws://node.example.ts.net@server.test", "bad.ts.net.attacker.test"]) {
    enter(address(), value);
    enter(token(), "unused");
    fireEvent.submit(submit().form!);
  }
  expect(platform.useRemoteHost).not.toHaveBeenCalled();
  expect(platform.findHosts).not.toHaveBeenCalled();
  expect(onChanged).not.toHaveBeenCalled();
});

it("keeps legacy LAN settings separate and clears credentials on every change of target", async () => {
  const saved = { ...own, mode: "remote" as const, remote_url: "ws://nas:25655/v1/ws" };
  render(<HostSection values={saved} onChanged={onChanged} />);
  const found = await screen.findByRole("button", { name: /書房/ });
  expect(address().value).toBe(saved.remote_url);
  enter(token(), "previous");
  fireEvent.click(found);
  expect(token().value).toBe("");
  enter(token(), "lan");
  choose("Tailscale");
  expect(address().value).toBe("");
  expect(token().value).toBe("");
  enter(address(), "100.86.12.34");
  enter(token(), "old");
  enter(address(), "100.86.12.35");
  expect(token().value).toBe("");
  fireEvent.submit(submit().form!);
  enter(token(), "tailscale");
  choose("另一台主機");
  await screen.findByRole("button", { name: /書房/ });
  expect(address().value).not.toContain("100.86.");
  expect(token().value).toBe("");
  expect(platform.useRemoteHost).not.toHaveBeenCalled();
  expect(onChanged).not.toHaveBeenCalled();
});

it("starts a new session when the old host granted management access", async () => {
  const remote_url = "ws://100.86.12.34:25655/v1/ws";
  useLoki.setState({
    session: { mode: "remote", url: remote_url, token: "previous", device_name: "test", error: null },
    welcome: { host_name: "test", device_name: "test", owner: false, can_configure: true },
  });
  const next = { mode: "remote", url: "ws://node.example.ts.net:25655/v1/ws", token: "fresh" };
  platform.useRemoteHost.mockResolvedValueOnce(next);
  render(<HostSection values={{ ...own, mode: "remote", remote_url }} onChanged={onChanged} />);
  expect(token().value).toBe("");
  enter(address(), "node.example.ts.net");
  enter(token(), "fresh");
  fireEvent.click(submit());
  await waitFor(() => expect(connect).toHaveBeenCalledExactlyOnceWith(next));
  expect(platform.useRemoteHost).toHaveBeenCalledExactlyOnceWith(next.url, "fresh");
  expect(platform.findHosts).not.toHaveBeenCalled();
});

it("drops a draft after an external host change, and keeps the embedded mode available", async () => {
  const remote = { ...own, mode: "remote" as const, remote_url: "ws://100.86.12.34:25655/v1/ws" };
  const { rerender } = render(<HostSection values={remote} onChanged={onChanged} />);
  enter(token(), "previous");
  const updated = { ...remote, remote_url: "ws://node.example.ts.net:25655/v1/ws" };
  rerender(<HostSection values={updated} onChanged={onChanged} />);
  expect(address().value).toBe(updated.remote_url);
  expect(token().value).toBe("");
  enter(token(), "unused");
  platform.useEmbeddedHost.mockResolvedValueOnce({ mode: "embedded" });
  choose("這台電腦");
  await waitFor(() => expect(onChanged).toHaveBeenCalledExactlyOnceWith({ mode: "embedded" }));
  expect(screen.queryByLabelText("權杖")).toBeNull();
  choose("Tailscale");
  expect(token().value).toBe("");
  expect(platform.useRemoteHost).not.toHaveBeenCalled();
  expect(platform.findHosts).not.toHaveBeenCalled();
});

it("does not switch modes or submit twice while pairing is being saved", async () => {
  let finish!: () => void;
  platform.useRemoteHost.mockReturnValueOnce(new Promise(resolve => {
    finish = () => resolve({ mode: "remote" });
  }));
  openTailscale();
  enter(address(), "100.86.12.34");
  enter(token(), "fresh");
  fireEvent.click(submit());
  expect(submit().disabled).toBe(true);
  fireEvent.submit(submit().form!);
  choose("另一台主機");
  expect(platform.findHosts).not.toHaveBeenCalled();
  expect(platform.useRemoteHost).toHaveBeenCalledTimes(1);
  finish();
  await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
});
