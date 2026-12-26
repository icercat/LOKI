import { beforeEach, expect, it, vi } from "vitest";
import type { LookErrand } from "../lib/platform";
import { RequestError } from "../lib/socket";

const answerLook = vi.hoisted(() => vi.fn(async () => undefined));
const onLookErrand = vi.hoisted(() => vi.fn());
const request = vi.hoisted(() => vi.fn());
const session = vi.hoisted(() => ({ url: "ws://one/v1/ws" }));
vi.mock("../lib/platform", () => ({ isDesktop: true, answerLook, onLookErrand }));
vi.mock("./store", () => ({ request, useLoki: { getState: () => ({ session }) } }));

const { followErrands } = await import("./errands");
const errand: LookErrand = {
  id: "e1",
  url: "ws://one/v1/ws",
  picture: "abc",
  said: ["嗨"],
  model: "",
  service: "http://127.0.0.1:11434/v1",
};
let send: (errand: LookErrand) => void;

beforeEach(async () => {
  vi.clearAllMocks();
  await followErrands();
  send = onLookErrand.mock.calls[0]?.[0];
});

it("brings back what the host's model said", async () => {
  request.mockResolvedValue({ type: "settings.form", data: { value: { remark: "測試沒過喔" } } });
  send(errand);
  await vi.waitFor(() => expect(answerLook).toHaveBeenCalledWith("e1", { remark: "測試沒過喔" }, null));
  const { id: _, url: __, ...value } = errand;
  expect(request.mock.calls[0]?.[0]).toEqual({ type: "settings.form", data: { action: "look", value } });
});

it("never sends a picture to another host", async () => {
  send({ ...errand, url: "ws://two/v1/ws" });
  await vi.waitFor(() => expect(answerLook).toHaveBeenCalledWith("e1", null, "已改為連接其他主機"));
  expect(request).not.toHaveBeenCalled();
});

it("says why nobody could look", async () => {
  request.mockRejectedValue(new RequestError("forbidden", "settings access required"));
  send(errand);
  await vi.waitFor(() =>
    expect(answerLook).toHaveBeenCalledWith("e1", null, "這台裝置沒有伺服器的管理權限"),
  );
});

it("propagates the reason a host decided to stay quiet", async () => {
  const report = { remark: null, decision: "below_threshold", score: 3, threshold: 7, characters: 14 };
  request.mockResolvedValue({ type: "settings.form", data: { value: report } });
  send(errand);
  await vi.waitFor(() => expect(answerLook).toHaveBeenCalledWith("e1", report, null));
});

it("marks direct requests with a null service even when the user prefers fewer remarks", async () => {
  request.mockResolvedValue({ type: "settings.form", data: { value: { remark: null } } });
  send({ ...errand, service: null, lively: false });
  await vi.waitFor(() => expect(answerLook).toHaveBeenCalledWith("e1", { remark: null }, null));
  expect(request.mock.calls[0]?.[0].data.value.service).toBeNull();
});
