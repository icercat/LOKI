import { MOST_BYTES, parseReport, type Report } from "./validate.ts";

// The few parts of the Workers runtime used here, so that nothing has to be
// installed to check or test this.
interface Statement {
  bind(...values: unknown[]): Statement;
  run(): Promise<unknown>;
}
export interface Env {
  DB: { prepare(query: string): Statement };
  LIMIT?: { limit(options: { key: string }): Promise<{ success: boolean }> };
}

const UPSERT = `
  INSERT INTO reports
    (id, day, version, os, arch, card, card_gb, model, voice, hearing, onboarding, counts)
  VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
  ON CONFLICT (id, day) DO UPDATE SET
    version = excluded.version, os = excluded.os, arch = excluded.arch,
    card = excluded.card, card_gb = excluded.card_gb, model = excluded.model,
    voice = excluded.voice, hearing = excluded.hearing,
    onboarding = excluded.onboarding, counts = excluded.counts`;
const FORGET = "DELETE FROM reports WHERE day < date('now', '-180 days')";

const answer = (status: number) => new Response(null, { status });

/** Stops reading at the limit, whatever the sender says the length is. */
async function bodyOf(request: Request): Promise<string | null> {
  if (Number(request.headers.get("content-length") ?? 0) > MOST_BYTES) return null;
  if (!request.body) return "";
  const reader = request.body.getReader();
  const decoder = new TextDecoder();
  let text = "";
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return text + decoder.decode();
    size += value.byteLength;
    if (size > MOST_BYTES) {
      await reader.cancel();
      return null;
    }
    text += decoder.decode(value, { stream: true });
  }
}

const save = (env: Env, { id, day, about, counts }: Report) => {
  const { onboarding, ...tallies } = counts;
  return env.DB.prepare(UPSERT)
    .bind(
      id,
      day,
      about.version,
      about.os,
      about.arch,
      about.graphics?.name ?? null,
      about.graphics?.memory_gb ?? null,
      about.model,
      about.voice,
      about.hearing,
      onboarding,
      JSON.stringify(tallies),
    )
    .run();
};

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (new URL(request.url).pathname !== "/") return answer(404);
    if (request.method !== "POST") return answer(405);
    // One limit for everybody: telling senders apart would take their address.
    if (env.LIMIT && !(await env.LIMIT.limit({ key: "all" })).success) return answer(429);
    const text = await bodyOf(request);
    if (text === null) return answer(413);
    const report = parseReport(text);
    if (!report) return answer(400);
    await save(env, report);
    return answer(204);
  },

  async scheduled(_event: unknown, env: Env): Promise<void> {
    await env.DB.prepare(FORGET).run();
  },
};
