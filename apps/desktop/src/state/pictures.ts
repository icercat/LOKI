import { RequestError } from "../lib/socket";
import type { Picture } from "../genui/pictures";
import { request, whenOnline } from "./store";

/** The host may have to fetch it from a slow site first. */
const TIMEOUT_MS = 30_000;
/** As many as the host fetches at a time; more would only wait there. */
const AT_ONCE = 6;
const RETRY_MS = [1_000, 4_000];
/** What passes by itself. Anything else is the host's last word. */
const PASSING = ["busy", "offline", "timeout"];
/** Data URLs are heavy; the host keeps what it made, so more can be had again. */
const MOST = 48;

const known = new Map<string, Promise<Picture>>();
let asking = 0;
const queue: (() => void)[] = [];

/** Runs `work` once fewer than `AT_ONCE` others are running. */
async function inTurn<T>(work: () => Promise<T>): Promise<T> {
  // The one that ends hands its place on, so the count stays.
  if (asking >= AT_ONCE) await new Promise<void>((resolve) => queue.push(resolve));
  else asking += 1;
  try {
    return await work();
  } finally {
    const next = queue.shift();
    if (next) next();
    else asking -= 1;
  }
}

async function ask(turn_id: string, src: string, large: boolean): Promise<Picture> {
  const answer = await request({ type: "picture.get", data: { turn_id, src, large } }, TIMEOUT_MS);
  if (answer.type !== "picture") throw new Error("not a picture");
  const { media_type, data, width, height } = answer.data;
  if (!/^image\/(jpeg|png|webp)$/.test(media_type) || width < 1 || height < 1) {
    throw new Error("not a picture that can be shown");
  }
  return { url: `data:${media_type};base64,${data}`, width, height };
}

async function askAgain(turn_id: string, src: string, large: boolean): Promise<Picture> {
  for (const wait of RETRY_MS) {
    try {
      return await inTurn(() => ask(turn_id, src, large));
    } catch (error) {
      if (!(error instanceof RequestError) || !PASSING.includes(error.code)) throw error;
      await new Promise((resolve) => setTimeout(resolve, wait));
      await whenOnline();
    }
  }
  return inTurn(() => ask(turn_id, src, large));
}

/** A picture named in the reply of `turn_id`, through the host. */
export function fetchPicture(turn_id: string, src: string, large: boolean): Promise<Picture> {
  const key = JSON.stringify([turn_id, src, large]);
  const found = known.get(key);
  // Put back last, so that what is still in use is dropped last.
  known.delete(key);
  const wanted = found ?? askAgain(turn_id, src, large);
  known.set(key, wanted);
  if (!found) {
    wanted.catch((error: unknown) => {
      // Most sites were never read. The host looks far back to find that out,
      // and for a reply that stands the answer stays the same.
      const isFinal = error instanceof RequestError && error.code === "no_picture";
      if (!(src.startsWith("icon:") && isFinal)) known.delete(key);
    });
  }
  const [oldest] = known.keys();
  if (known.size > MOST && oldest !== undefined) known.delete(oldest);
  return wanted;
}
