// Files on their way to the host. They go one part at a time over the same
// connection as everything else, so a phone can send them too.
import { create } from "zustand";
import { explainFileProblem } from "../lib/explain";
import { RequestError } from "../lib/socket";
import { toBase64 } from "../lib/wav";
import { directOmni, request, useLoki } from "./store";

const MAX_BYTES = 20 * 1024 * 1024;
const OMNI_IMAGE_BYTES = 2 * 1024 * 1024;
/** The host takes 1 MB at a time. This is that much even as Base64. */
const PART_BYTES = 720 * 1024;
const PART_TIMEOUT_MS = 60_000;

export interface Attachment {
  id: string;
  name: string;
  size: number;
  sent: number;
  /** Where the host keeps it, once all of it is there. */
  path: string | null;
  /** Explicit selection only. Never put this in the host inbox or a draft. */
  image?: string;
  imageFile?: boolean;
  problem: string | null;
}

type Shelf = Readonly<Record<string, readonly Attachment[]>>;

/** By conversation, so each keeps its own until its message is sent. */
export const useAttachments = create<Shelf>(() => ({}));

const NONE: readonly Attachment[] = [];
export const attachmentsOf = (conversationId: string) => (shelf: Shelf) =>
  shelf[conversationId] ?? NONE;

const listOf = (conversationId: string) => attachmentsOf(conversationId)(useAttachments.getState());
const keep = (conversationId: string, list: readonly Attachment[]) =>
  useAttachments.setState({ [conversationId]: list });

const change = (conversationId: string, id: string, values: Partial<Attachment>) =>
  keep(
    conversationId,
    listOf(conversationId).map((item) => (item.id === id ? { ...item, ...values } : item)),
  );

export const removeAttachment = (conversationId: string, id: string) =>
  keep(conversationId, listOf(conversationId).filter((item) => item.id !== id));

/** Hands them to a message. They come back when it could not be sent. */
export function takeAttachments(conversationId: string) {
  const taken = listOf(conversationId);
  const session = useLoki.getState().session;
  keep(conversationId, NONE);
  return {
    paths: taken.flatMap(({ path }) => path ?? []),
    image: taken.find(item => item.image)?.image,
    giveBack: () => {
      if (session === useLoki.getState().session) keep(conversationId, [...taken, ...listOf(conversationId)]);
    },
  };
}

async function sendPart(data: string, name: string, conversation_id: string, path: string | null) {
  const message = { type: "file.add" as const, data: { conversation_id, name, data, path } };
  const answer = await request(message, PART_TIMEOUT_MS);
  if (answer.type !== "file.added") throw new RequestError("unavailable", "no path came back");
  return answer.data.path;
}

async function upload(conversationId: string, id: string, file: File): Promise<void> {
  const isWanted = () => listOf(conversationId).some((item) => item.id === id);
  let path: string | null = null;
  let sent = 0;
  // An empty file is one empty part.
  do {
    const part = file.slice(sent, sent + PART_BYTES);
    const bytes = await part.arrayBuffer().catch(() => null);
    if (!isWanted()) return;
    if (!bytes) return change(conversationId, id, { problem: "讀不到這個檔案" });
    path = await sendPart(toBase64(new Uint8Array(bytes)), file.name, conversationId, path);
    sent += bytes.byteLength;
    change(conversationId, id, { sent });
  } while (sent < file.size);
  change(conversationId, id, { path });
}

async function prepareImage(conversationId: string, id: string, file: File) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const starts = (signature: number[]) => signature.every((value, index) => bytes[index] === value);
  if (!starts([0xff, 0xd8, 0xff]) && !starts([137, 80, 78, 71, 13, 10, 26, 10])) {
    return change(conversationId, id, { problem: "Omni 只接受 JPEG 或 PNG" });
  }
  change(conversationId, id, { sent: file.size, image: toBase64(bytes) });
}

// A selection for one host must never become an upload to another.
useLoki.subscribe((state, before) => {
  if (state.session !== before.session) useAttachments.setState({}, true);
});

export async function attach(conversationId: string, files: readonly File[]): Promise<void> {
  const direct = directOmni();
  let hasImage = listOf(conversationId).some(item => item.imageFile);
  const added = files.map(file => {
    const imageFile = file.type.startsWith("image/") || /\.(png|jpe?g|gif|webp|heic|bmp|avif|svg)$/i.test(file.name);
    const local = direct && imageFile;
    const problem = local
      ? hasImage ? "Omni 每次只能附一張圖" : file.size > OMNI_IMAGE_BYTES ? "Omni 圖片上限為 2 MiB" : null
      : file.size > MAX_BYTES ? "超過 20 MB" : null;
    if (local && !problem) hasImage = true;
    return { file, local, item: {
      id: crypto.randomUUID(),
      name: file.name,
      size: file.size,
      sent: 0,
      path: null,
      imageFile,
      problem,
    } };
  });
  keep(conversationId, [...listOf(conversationId), ...added.map(({ item }) => item)]);
  for (const { file, item, local } of added) {
    if (item.problem) continue;
    try {
      if (local) await prepareImage(conversationId, item.id, file);
      else await upload(conversationId, item.id, file);
    } catch (error) {
      const code = error instanceof RequestError ? error.code : "";
      change(conversationId, item.id, { problem: explainFileProblem(code) });
    }
  }
}

/** A name for what has none of its own: a picture out of the clipboard. */
const PASTED = "貼上的圖片";
const isNameless = ({ name, type }: File) => type.startsWith("image/") && /^image\.\w+$/.test(name);

/** What the clipboard holds besides text. Office programs add a picture of
 *  the text they copy, which nobody means. */
export function pastedFiles(clipboard: DataTransfer): File[] {
  const isText = clipboard.types.includes("text/html") && clipboard.types.includes("text/plain");
  if (isText) return [];
  return Array.from(clipboard.files, (file) =>
    isNameless(file)
      ? new File([file], file.name.replace("image", PASTED), { type: file.type })
      : file,
  );
}
