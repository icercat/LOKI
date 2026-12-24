import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { RequestError } from "../lib/socket";
import type { ClientMessage } from "../protocol/ClientMessage";
import type { ServerMessage } from "../protocol/ServerMessage";

const request = vi.hoisted(() => vi.fn());
vi.mock("./store", async (original) => ({
  ...(await original<typeof import("./store")>()),
  request,
}));
const { attach, attachmentsOf, pastedFiles, removeAttachment, takeAttachments, useAttachments } =
  await import("./attachments");

type Part = Extract<ClientMessage, { type: "file.add" }>["data"];
const parts = (): Part[] => request.mock.calls.map(([message]) => message.data);
const list = () => attachmentsOf("c1")(useAttachments.getState());
const file = (bytes: number, name = "a.bin") =>
  new File([new Uint8Array(bytes).map((_, at) => at % 251)], name);
const bytesOf = (data: string) => Uint8Array.from(atob(data), (letter) => letter.charCodeAt(0));

beforeEach(() => {
  request.mockImplementation(async (): Promise<ServerMessage> => ({
    type: "file.added",
    data: { path: "/inbox/c1/a.bin" },
  }));
});
afterEach(() => {
  useAttachments.setState({}, true);
  vi.clearAllMocks();
});

it("sends a large file in parts that follow one another", async () => {
  const whole = file(1_800_000);
  await attach("c1", [whole]);
  expect(parts().map(({ path }) => path)).toEqual([null, "/inbox/c1/a.bin", "/inbox/c1/a.bin"]);
  expect(parts().every(({ data }) => data.length <= 1_000_000)).toBe(true);
  const arrived = parts().flatMap(({ data }) => [...bytesOf(data)]);
  expect(arrived.length).toBe(1_800_000);
  expect(arrived[1_799_999]).toBe(1_799_999 % 251);
  expect(list()).toMatchObject([{ sent: 1_800_000, path: "/inbox/c1/a.bin", problem: null }]);
});

it("sends an empty file too", async () => {
  await attach("c1", [file(0)]);
  expect(parts()).toHaveLength(1);
  expect(list()[0]?.path).toBe("/inbox/c1/a.bin");
});

it("does not begin with a file that is too large, and goes on with the next", async () => {
  await attach("c1", [file(20 * 1024 * 1024 + 1, "film.mp4"), file(3)]);
  expect(list().map(({ problem }) => problem)).toEqual(["超過 20 MB", null]);
  expect(parts()).toHaveLength(1);
});

it("says so in words when the host cannot be reached", async () => {
  request.mockRejectedValue(new RequestError("offline", "closed"));
  await attach("c1", [file(3)]);
  expect(list()).toMatchObject([{ path: null, problem: "連線中斷，請重新加入" }]);
});

it("stops sending what was removed", async () => {
  request.mockImplementationOnce(async () => {
    removeAttachment("c1", list()[0]?.id ?? "");
    return { type: "file.added", data: { path: "/inbox/c1/a.bin" } };
  });
  await attach("c1", [file(1_800_000)]);
  expect(request).toHaveBeenCalledTimes(1);
  expect(list()).toEqual([]);
});

it("gives the files back when the message was not sent", async () => {
  await attach("c1", [file(3)]);
  const taken = takeAttachments("c1");
  expect(taken.paths).toEqual(["/inbox/c1/a.bin"]);
  expect(list()).toEqual([]);
  taken.giveBack();
  expect(list()).toHaveLength(1);
});

it("takes a picture from the clipboard, but not the one that comes with copied text", () => {
  const clipboard = (types: string[], ...files: File[]) => ({ types, files }) as unknown as DataTransfer;
  const picture = new File(["x"], "image.png", { type: "image/png" });
  expect(pastedFiles(clipboard(["Files"], picture)).map(({ name }) => name)).toEqual(["貼上的圖片.png"]);
  expect(pastedFiles(clipboard(["text/plain", "text/html", "Files"], picture))).toEqual([]);
  expect(pastedFiles(clipboard(["text/plain"]))).toEqual([]);
});
