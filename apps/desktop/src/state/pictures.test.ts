import { afterEach, beforeEach, expect, it, vi } from "vitest";

const request = vi.fn();
vi.mock("./store", () => ({
  request: (...question: unknown[]) => request(...question),
  whenOnline: () => Promise.resolve(),
}));

const PICTURE = {
  type: "picture",
  data: { media_type: "image/jpeg", data: "AAAA", width: 4, height: 3 },
};
let RequestError: typeof import("../lib/socket").RequestError;
let fetchPicture: typeof import("./pictures").fetchPicture;

beforeEach(async () => {
  vi.resetModules();
  vi.useFakeTimers();
  request.mockReset();
  ({ RequestError } = await import("../lib/socket"));
  ({ fetchPicture } = await import("./pictures"));
});
afterEach(() => void vi.useRealTimers());

it("asks for a picture once, however often it is shown", async () => {
  request.mockResolvedValue(PICTURE);
  const [one, other] = await Promise.all([fetchPicture("t", "web:1", false), fetchPicture("t", "web:1", false)]);
  expect(one).toEqual({ url: "data:image/jpeg;base64,AAAA", width: 4, height: 3 });
  expect(other).toBe(one);
  expect(request).toHaveBeenCalledTimes(1);
});

it("asks again when the link was lost, but not when the host says no", async () => {
  request.mockRejectedValueOnce(new RequestError("offline", "")).mockResolvedValueOnce(PICTURE);
  const wanted = fetchPicture("t", "web:1", false);
  await vi.advanceTimersByTimeAsync(1_000);
  await expect(wanted).resolves.toMatchObject({ width: 4 });

  request.mockReset().mockRejectedValue(new RequestError("no_picture", ""));
  await expect(fetchPicture("t", "web:2", false)).rejects.toThrow();
  expect(request).toHaveBeenCalledTimes(1);
});

it("remembers which sites have no icon to show", async () => {
  request.mockRejectedValue(new RequestError("no_picture", ""));
  for (let time = 0; time < 2; time += 1) {
    await expect(fetchPicture("t", "icon:example.com", false)).rejects.toThrow();
  }
  expect(request).toHaveBeenCalledTimes(1);
  await expect(fetchPicture("later", "icon:example.com", false)).rejects.toThrow();
  expect(request).toHaveBeenCalledTimes(2);
});

it("asks for a few at a time", async () => {
  const answers: ((value: unknown) => void)[] = [];
  request.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const all = Array.from({ length: 20 }, (_, at) => fetchPicture("t", `web:${at}`, false));
  await vi.advanceTimersByTimeAsync(0);
  expect(request).toHaveBeenCalledTimes(6);
  for (let at = 0; at < 20; at += 1) {
    answers[at]?.(PICTURE);
    await vi.advanceTimersByTimeAsync(0);
    expect(request.mock.calls.length - at - 1).toBeLessThanOrEqual(6);
  }
  await expect(Promise.all(all)).resolves.toHaveLength(20);
});

it("shows nothing that is not a picture", async () => {
  request.mockResolvedValue({ ...PICTURE, data: { ...PICTURE.data, media_type: "image/svg+xml" } });
  await expect(fetchPicture("t", "web:1", false)).rejects.toThrow();
});
