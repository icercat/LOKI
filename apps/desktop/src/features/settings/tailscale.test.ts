import { expect, it } from "vitest";
import { tailscaleTarget } from "./tailscale";

it.each([
  ["100.64.0.1", "ws://100.64.0.1:25654/v1/ws"],
  ["100.127.255.254:65535", "ws://100.127.255.254:65535/v1/ws"],
  ["fd7a:115c:a1e0::42", "ws://[fd7a:115c:a1e0::42]:25654/v1/ws"],
  ["[FD7A:115C:A1E0::42]:8080", "ws://[fd7a:115c:a1e0::42]:8080/v1/ws"],
  [" Node-2.Example.ts.net. ", "ws://node-2.example.ts.net:25654/v1/ws"],
  ["http://node.example.ts.net:80/", "ws://node.example.ts.net:80/v1/ws"],
  ["https://node.example.ts.net", "wss://node.example.ts.net/v1/ws"],
  ["wss://node.example.ts.net:8443/v1/ws", "wss://node.example.ts.net:8443/v1/ws"],
])("normalizes %s and can reopen the same endpoint", (input, expected) => {
  expect(tailscaleTarget(input)?.url).toBe(expected);
  expect(tailscaleTarget(expected)?.url).toBe(expected);
});

it("requires a Tailscale domain to disambiguate a single DNS label", () => {
  expect(tailscaleTarget("node")).toEqual({ short: true, url: null });
  expect(tailscaleTarget("node", " Tailnet-1.TS.NET. ")?.url).toBe("ws://node.tailnet-1.ts.net:25654/v1/ws");
  for (const suffix of ["local", "ts.net", "example.ts.net.invalid", "one.two.ts.net", "user@example.ts.net"]) {
    expect(tailscaleTarget("node", suffix)?.url).toBeNull();
  }
});

it.each([
  "", "localhost", "127.0.0.1", "::1", "[::1]:25654", "[fd7a:115c:a1ef::42]", "[fd7a:115c:a1e0:::2]",
  "100.63.255.255", "100.128.0.0", "100.64.256.1", "100.100.100.100", "100.115.92.1",
  "100.0100.1.1", "100.64.1", "0x64400001", "1681915905", "100.64.other.test",
  "node.local", "example.ts.net", "-node", "node-", "a".repeat(64), "node..ts.net",
  "node.example.ts.net.other", "node.example.ts.net:0", "node.example.ts.net:65536",
  "ftp://100.64.0.1", "ws://user:pass@100.64.0.1", "100.64.0.1/v1/ws?token=x",
  "100.64.0.1#fragment", "100.64.0.1/other", "100.64.0.1\\other", "100.64.0.1\n:1234",
])("rejects unrecognised or ambiguous destinations including %s", (input) => {
  expect(tailscaleTarget(input, "example.ts.net")).toBeNull();
});
