import { act, cleanup, createEvent, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { TurnView } from "../../protocol/TurnView";

const store = vi.hoisted(() => ({ request: vi.fn(), sendMessage: vi.fn(), stopTurn: vi.fn() }));
vi.mock("../../state/store", async (original) => ({
  ...(await original<typeof import("../../state/store")>()),
  ...store,
}));
const { saveDraft, useLoki } = await import("../../state/store");
const { useAttachments } = await import("../../state/attachments");
const { Composer } = await import("./Composer");
const { Said } = await import("./Said");
const initial = useLoki.getState();

const PATH = "C:\\loki\\inbox\\c1\\報價.pdf";
const file = (name = "報價.pdf") => new File(["hello"], name);
const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "訊息" });
const sendKey = () => screen.getByRole<HTMLButtonElement>("button", { name: "送出" });
const type = (value: string) => fireEvent.change(field(), { target: { value } });
const choose = (files: File[]) =>
  act(async () => {
    fireEvent.change(screen.getByLabelText("選擇檔案"), { target: { files } });
  });
const arrive = () =>
  store.request.mockResolvedValue({ type: "file.added", data: { path: PATH } });

beforeEach(() => {
  useLoki.setState({ link: "online", openId: "c1", loaded: true });
  store.sendMessage.mockResolvedValue(true);
});
afterEach(() => {
  cleanup();
  saveDraft("c1", "");
  useAttachments.setState({}, true);
  useLoki.setState(initial, true);
  vi.clearAllMocks();
});

it("sends a file with a last line of its own", async () => {
  arrive();
  render(<Composer conversationId="c1" />);
  await choose([file()]);
  type("總價多少");
  fireEvent.click(sendKey());
  await waitFor(() => expect(store.sendMessage).toHaveBeenCalledWith(`總價多少\n@${PATH}`));
  expect(screen.queryByText("報價.pdf")).toBeNull();
  expect(field().value).toBe("");
});

it("waits for a file, and does not send one that failed", async () => {
  store.request.mockReturnValueOnce(new Promise(() => undefined));
  render(<Composer conversationId="c1" />);
  await choose([file()]);
  type("總價多少");
  expect(sendKey().disabled).toBe(true);
  expect(sendKey().title).toBe("檔案傳送中");
  expect(screen.getByRole("meter")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "移除檔案：報價.pdf" }));
  expect(sendKey().disabled).toBe(false);

  store.request.mockRejectedValueOnce(new Error("no"));
  await choose([file("壞掉.pdf")]);
  expect(screen.getByRole("alert")).toBeTruthy();
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(store.sendMessage).not.toHaveBeenCalled();
});

it("gives words and files back when the message did not go out", async () => {
  arrive();
  store.sendMessage.mockResolvedValue(false);
  render(<Composer conversationId="c1" />);
  await choose([file()]);
  type("總價多少");
  fireEvent.click(sendKey());
  await waitFor(() => expect(field().value).toBe("總價多少"));
  expect(screen.getByText("報價.pdf")).toBeTruthy();
});

it("takes a pasted file and leaves pasted words alone", async () => {
  arrive();
  render(<Composer conversationId="c1" />);
  const paste = async (clipboardData: object) => {
    const event = createEvent.paste(field(), { clipboardData });
    await act(async () => {
      fireEvent(field(), event);
    });
    return event.defaultPrevented;
  };
  expect(await paste({ files: [], types: ["text/plain"], getData: () => "字" })).toBe(false);
  expect(await paste({ files: [file()], types: ["Files"], getData: () => "" })).toBe(true);
  expect(screen.getByText("報價.pdf")).toBeTruthy();
});

it("keeps the stop key in reach while something is added", async () => {
  const running = { id: "t1", status: "running_tool" } as TurnView;
  useLoki.setState({ turns: [running] });
  render(<Composer conversationId="c1" />);
  expect(field().placeholder).toBe("補充或改方向");
  type("只要免費的");
  fireEvent.click(screen.getByRole("button", { name: "停止" }));
  expect(store.stopTurn).toHaveBeenCalledWith("t1");
  fireEvent.click(sendKey());
  await waitFor(() => expect(store.sendMessage).toHaveBeenCalledWith("只要免費的"));
});

it("shows files in a message by name", () => {
  const { container } = render(<Said text={`總價多少\n@${PATH}`} />);
  expect(container.querySelector("p")?.textContent).toBe("總價多少");
  expect(screen.getByRole("list", { name: "附上的檔案" }).textContent).toBe("報價.pdf");
  expect(container.textContent).not.toContain("inbox");
});
