import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { DatabaseSync } from "node:sqlite";
import worker, { type Env } from "../src/index.ts";
import { parseReport } from "../src/validate.ts";

const read = (name: string) => readFileSync(new URL(name, import.meta.url), "utf8");
// The app's own tests make sure that it writes exactly this.
const FULL = read("./report.json");
const NOW = Date.parse("2026-12-25T08:00:00Z");

/** The full report with one place changed. */
function changed(path: string, value: unknown): string {
  const report = JSON.parse(FULL);
  const names = path.split(".");
  const last = names.pop() as string;
  let place = report;
  for (const name of names) place = place[name];
  if (value === undefined) delete place[last];
  else place[last] = value;
  return JSON.stringify(report);
}

/** D1 is SQLite, so the real statements run against the real schema. */
function database() {
  const db = new DatabaseSync(":memory:");
  db.exec(read("../schema.sql"));
  const prepare = (query: string) => {
    let bound: never[] = [];
    const statement = {
      bind: (...values: unknown[]) => {
        bound = values as never[];
        return statement;
      },
      run: async () => db.prepare(query).run(...bound),
    };
    return statement;
  };
  return { db, env: { DB: { prepare } } as Env };
}

const post = (body: string) =>
  new Request("https://receiver.example/", { method: "POST", body, headers: { "user-agent": "secret" } });
const today = () => new Date().toISOString().slice(0, 10);

test("takes what the app writes", () => {
  assert.deepEqual(parseReport(FULL, NOW), JSON.parse(FULL));
  assert.ok(parseReport(changed("about.graphics", null), NOW));
  assert.ok(parseReport(changed("counts.features", {}), NOW));
  assert.ok(parseReport(changed("counts.onboarding", null), NOW));
});

const REFUSED: [string, unknown][] = [
  ["note", "hello"],
  ["about.host_name", "suko-pc"],
  ["about.graphics.driver", "1"],
  ["counts.features.hello", 1],
  ["counts.features.__proto__x", 1],
  ["counts.features.chat", "hello"],
  ["counts.features.chat", -1],
  ["counts.features.chat", 1.5],
  ["counts.features.chat", 1e9],
  ["counts.errors", []],
  ["counts.errors", undefined],
  ["counts.onboarding", 10],
  ["about.os", "C:\\Users"],
  ["about.model", "qwen3.8:27b"],
  ["about.version", "0.3.0 hello"],
  ["about.graphics.name", "名字"],
  ["about.graphics.name", "x".repeat(65)],
  ["id", "suko"],
  ["format", 2],
  ["day", "2026-02-30"],
  ["day", "2027-12-24"],
  ["day", "2025-12-24"],
];
for (const [path, value] of REFUSED) {
  test(`refuses ${path} = ${JSON.stringify(value)?.slice(0, 40)}`, () => {
    assert.equal(parseReport(changed(path, value), NOW), null);
  });
}

test("refuses what is not a report at all", () => {
  for (const text of ["", "{", "null", "[]", '"hello"', "1"]) assert.equal(parseReport(text, NOW), null);
});

test("keeps one row for each id and day", async () => {
  const { db, env } = database();
  const first = changed("day", today());
  assert.equal((await worker.fetch(post(first), env)).status, 204);
  assert.equal((await worker.fetch(post(first), env)).status, 204);
  const rows = db.prepare("SELECT * FROM reports").all();
  assert.equal(rows.length, 1);
  assert.ok(!JSON.stringify(rows).includes("secret"));
  assert.equal(JSON.parse(String(rows[0]?.counts)).features.chat, 1);
});

test("refuses other requests, long bodies and too many of them", async () => {
  const { db, env } = database();
  const status = async (request: Request, using = env) => (await worker.fetch(request, using)).status;
  assert.equal(await status(new Request("https://receiver.example/")), 405);
  assert.equal(await status(new Request("https://receiver.example/x")), 404);
  assert.equal(await status(post("x".repeat(5000))), 413);
  assert.equal(await status(post("hello")), 400);
  const busy = { ...env, LIMIT: { limit: async () => ({ success: false }) } };
  assert.equal(await status(post(changed("day", today())), busy), 429);
  assert.equal(db.prepare("SELECT * FROM reports").all().length, 0);
});

test("forgets after 180 days", async () => {
  const { db, env } = database();
  const add = db.prepare(
    "INSERT INTO reports VALUES (?, date('now', ?), '', '', '', NULL, NULL, '', '', '', NULL, '{}')",
  );
  add.run("old", "-181 days");
  add.run("new", "-179 days");
  await worker.scheduled(null, env);
  assert.deepEqual(db.prepare("SELECT id FROM reports").all().map(({ id }) => id), ["new"]);
});
