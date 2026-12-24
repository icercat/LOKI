import type { Picture } from "../genui/pictures";
import { request } from "./store";

/** The host may have to fetch it from a slow site first. */
const TIMEOUT_MS = 30_000;
/** Data URLs are heavy; the host keeps what it made, so more can be had again. */
const MOST = 48;

const known = new Map<string, Promise<Picture>>();

async function ask(turn_id: string, src: string, large: boolean): Promise<Picture> {
  const answer = await request({ type: "picture.get", data: { turn_id, src, large } }, TIMEOUT_MS);
  if (answer.type !== "picture") throw new Error("not a picture");
  const { media_type, data, width, height } = answer.data;
  if (!/^image\/(jpeg|png|webp)$/.test(media_type) || width < 1 || height < 1) {
    throw new Error("not a picture that can be shown");
  }
  return { url: `data:${media_type};base64,${data}`, width, height };
}

/** A picture named in the reply of `turn_id`, through the host. */
export function fetchPicture(turn_id: string, src: string, large: boolean): Promise<Picture> {
  const key = JSON.stringify([turn_id, src, large]);
  const found = known.get(key);
  if (found) return found;
  const wanted = ask(turn_id, src, large);
  known.set(key, wanted);
  // One that failed can be asked for again.
  wanted.catch(() => known.delete(key));
  const [oldest] = known.keys();
  if (known.size > MOST && oldest !== undefined) known.delete(oldest);
  return wanted;
}
