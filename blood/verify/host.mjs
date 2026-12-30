// node blood/verify/host.mjs <path-to-Blood-exe>
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const model = "mock-loki";
const device = "測試端 🦊";
const memory = "霜橋車站的集合顏色是翡翠綠 M41。";
const knowledge = "霜橋車站的月台編號是 K73。";
const page = { query: "", offset: 0 };
const limit = 256 * 1024;

async function bounded(promise, label, ms = 10_000) {
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(label + " timed out after " + ms + " ms")), ms);
  });
  try {
    return await Promise.race([promise, timeout]);
  } finally {
    clearTimeout(timer);
  }
}

// Arm exactly one completion per new turn. A retry, read or denied operation
// reaching the model fails the test even if the host swallows the HTTP error.
let expected;
let modelError;
let calls = 0;

async function completion(req) {
  assert.equal(req.method, "POST");
  assert.equal(req.url, "/v1/chat/completions");
  assert.equal(req.headers.host, "127.0.0.1:" + server.address().port);
  const credential = /auth|api[-_]?key|cookie|token|credential|secret|password/i;
  assert.ok(!Object.keys(req.headers).some(key => credential.test(key)), "credential header sent to the model");
  const plan = expected;
  assert.ok(plan, "unexpected model call");
  expected = undefined;

  const chunks = [];
  let bytes = 0;
  for await (const chunk of req) {
    bytes += chunk.length;
    assert.ok(bytes <= limit, "oversized model request");
    chunks.push(chunk);
  }
  const body = JSON.parse(Buffer.concat(chunks).toString("utf8"));
  // An allowlist also excludes tools, function calls and credentials in JSON.
  assert.ok(Object.keys(body).every(key => ["model", "messages", "stream", "max_tokens"].includes(key)),
    "unexpected field in model request");
  assert.equal(body.model, model);
  assert.equal(body.stream, false);
  assert.ok(Number.isSafeInteger(body.max_tokens) && body.max_tokens > 0);
  const messages = body.messages;
  for (const message of messages) {
    assert.deepEqual(Object.keys(message).sort(), ["content", "role"]);
    assert.equal(typeof message.content, "string");
  }
  assert.equal(messages[0].role, "system");
  assert.ok(messages[0].content.trim());
  assert.deepEqual(messages.at(-1), { role: "user", content: plan.text });
  const history = messages.slice(1, -1);
  if (plan.references.length) {
    const context = history.pop();
    assert.equal(context?.role, "user", "missing untrusted reference message");
    for (const fact of plan.references) {
      assert.ok(context.content.includes(fact), "reference missing from model input: " + fact);
      assert.ok(!messages[0].content.includes(fact), "reference promoted to system instructions");
    }
  }
  assert.deepEqual(history, plan.turns.filter(t => t.status === "completed").flatMap(t => [
    { role: "user", content: t.user_text },
    { role: "assistant", content: t.reply_text },
  ]), "model history must contain only this conversation's successful exchanges");
  calls++;
  return {
    id: "mock-" + calls, object: "chat.completion", created: 1, model,
    choices: [{ index: 0, finish_reason: plan.finish, message: { role: "assistant", content: plan.reply } }],
  };
}

const server = createServer({ headersTimeout: 5000, requestTimeout: 5000 }, async (req, res) => {
  try {
    const result = await completion(req);
    res.setHeader("Content-Type", "application/json");
    res.end(JSON.stringify(result));
  } catch (error) {
    modelError ??= error;
    res.writeHead(400).end();
  }
});

async function session(exe, root, home, run) {
  // Keep cwd and OS profile constant to detect an ignored LOKI_BLOOD_HOME.
  // Do not inherit provider keys, proxy settings, or the user's Loki configuration.
  const env = {
    HOME: root, USERPROFILE: root, APPDATA: root, LOCALAPPDATA: root,
    TEMP: root, TMP: root, TMPDIR: root,
    LOKI_BLOOD_SEED: "off", LOKI_BLOOD_HOME: home, LOKI_BLOOD_MODEL: model, LOKI_BLOOD_PORT: String(server.address().port),
  };
  if (process.platform === "win32") {
    env.SystemRoot = process.env.SystemRoot;
    env.WINDIR = process.env.WINDIR;
  }
  const child = spawn(exe, ["--stdio"], { cwd: root, env, windowsHide: true, stdio: "pipe" });
  let pending, failure, closed = false;
  let buffer = "", stderr = "";
  let serial = 0;
  function fail(error) {
    failure ??= error;
    pending?.reject(failure);
  }
  const stopped = new Promise(done => child.once("close", (code, signal) => {
    closed = true;
    if (code !== 0 || pending || !child.stdin.writableEnded) {
      fail(new Error("unexpected host exit " + (signal ?? code)));
    }
    done();
  }));
  for (const stream of [child, child.stdin, child.stdout, child.stderr]) stream.on("error", fail);
  child.stderr.setEncoding("utf8").on("data", chunk => { stderr = (stderr + chunk).slice(-1000); });
  child.stdout.setEncoding("utf8").on("data", chunk => {
    if (!pending) return fail(new Error("unsolicited stdout from host"));
    buffer += chunk;
    if (buffer.length > limit) return fail(new Error("oversized host response"));
    const newline = buffer.indexOf("\n");
    if (newline < 0) return;
    if (newline !== buffer.length - 1) return fail(new Error("multiple responses to one request"));
    pending.resolve(buffer);
    pending = undefined;
    buffer = "";
  });

  async function request(type, data, response = type) {
    if (failure || modelError) throw failure ?? modelError;
    assert.ok(!pending, "stdio requests must be sequential");
    const request_id = "verify-" + ++serial;
    const label = request_id + " " + type + (data?.action ? " " + data.action : "");
    pending = Promise.withResolvers();
    const { promise } = pending;
    child.stdin.write(JSON.stringify({ v: 1, request_id, type, data }) + "\n");
    const line = await bounded(promise, label);
    if (failure || modelError) throw failure ?? modelError;
    const reply = JSON.parse(line);
    assert.equal(reply.v, 1, label + " protocol version");
    assert.equal(reply.request_id, request_id, label + " response ID");
    assert.equal(reply.type, response, label + " returned " + reply.type + " " + (reply.data?.code ?? ""));
    return reply.data;
  }

  try {
    const denied = await request("conversation.list", undefined, "error");
    assert.equal(denied.code, "unauthorized");
    const welcome = await request("hello", { token: "", device_name: device }, "welcome");
    assert.equal(welcome.device_name, device);
    assert.equal(welcome.owner, true);
    await run(request);
    child.stdin.end();
    await bounded(stopped, "host shutdown", 3000);
    if (failure || modelError) throw failure ?? modelError;
  } catch (error) {
    if (stderr) console.error(stderr);
    throw modelError ?? error;
  } finally {
    if (!closed) {
      child.kill("SIGKILL");
      await bounded(stopped, "host termination", 3000);
    }
  }
}

async function create(request) {
  const { conversation } = await request("conversation.create", undefined, "conversation.changed");
  assert.ok(conversation.id.length > 0);
  assert.equal(conversation.title, "");
  return { id: conversation.id, turns: [] };
}

async function chat(request, room, text, { finish = "stop", references = [] } = {}) {
  const position = room.turns.length;
  const turn_id = "turn-" + (calls + 1);
  const reply = finish === "length" ? "TRUNCATED-PARTIAL" : "回覆「" + turn_id + "」\n🌙";
  const before = calls;
  expected = { text, reply, finish, references, turns: room.turns };
  const { turn } = await request("turn.start", { turn_id, conversation_id: room.id, text }, "turn.status");
  assert.equal(calls, before + 1, turn_id + " must make one model call");
  assert.equal(turn.id, turn_id);
  assert.equal(turn.conversation_id, room.id);
  assert.equal(turn.position, position);
  assert.equal(turn.attempt, 1);
  assert.equal(turn.device, device);
  assert.equal(turn.user_text, text);
  if (finish === "length") {
    assert.equal(turn.status, "failed");
    assert.equal(turn.error.stage, "model");
    assert.ok(turn.error.detail.length > 0);
    assert.equal(turn.reply_text, "");
  } else {
    assert.equal(turn.status, "completed", turn.error?.detail);
    assert.equal(turn.reply_text, reply);
    assert.equal(turn.error ?? null, null);
  }
  room.turns.push(turn);
}

async function retry(request, room) {
  const first = room.turns[0];
  const before = calls;
  const data = { turn_id: first.id, conversation_id: room.id, text: first.user_text };
  const { turn } = await request("turn.start", data, "turn.status");
  assert.deepEqual(turn, first, "duplicate turn changed the original result");
  assert.equal(calls, before, "duplicate turn contacted the model");
}

async function verifyRoom(request, room) {
  const snapshot = await request("conversation.open", { id: room.id }, "conversation.snapshot");
  assert.equal(snapshot.conversation.id, room.id);
  assert.equal(snapshot.conversation.title, room.turns[0].user_text.split("\n")[0]);
  assert.deepEqual(snapshot.turns, room.turns);
  assert.deepEqual((await request("conversation.list")).items, [snapshot.conversation]);
}

async function form(request, action, value) {
  return (await request("settings.form", { action, value })).value;
}

async function verifyNotes(request, populated) {
  const memories = await request("memory.list");
  const library = await form(request, "knowledge_list", page);
  assert.deepEqual(memories.items.map(item => item.text), populated ? [memory] : []);
  assert.deepEqual(library.items.map(item => item.text), populated ? [knowledge] : []);
  assert.equal(library.total, populated ? 1 : 0);
}

async function exercise(exe, root) {
  const home = await mkdtemp(join(root, "home-"));
  const other = await mkdtemp(join(root, "other-"));
  const launch = (profile, run) => session(exe, root, profile, run);
  let room, removed;
  await launch(home, async request => {
    assert.deepEqual((await request("conversation.list")).items, []);
    await verifyNotes(request, false);
    room = await create(request);
    await chat(request, room, '雪狐 🦊 "霧"\\北\n第二行 café');
    await retry(request, room);
    await verifyRoom(request, room);

    for (let i = 1; i <= 9; i++) await chat(request, room, "第 " + i + " 次追問");
    await chat(request, room, "模擬輸出截斷", { finish: "length" });
    await chat(request, room, "截斷後繼續對話");
    await verifyRoom(request, room);

    const approval = { turn_id: room.turns[0].id, call_id: "mock-call", allow: true };
    assert.equal((await request("turn.approve", approval, "error")).code, "unsupported");
    const tools = await form(request, "tools_read", null);
    assert.match(tools.revision, /^[a-f0-9]{64}$/);
    assert.deepEqual(tools.catalog, {skills: [], servers: []});
    assert.equal(tools.available, false);
    assert.equal((await request("settings.form", { action: "tools_save", value: {
      previous: "0".repeat(64), catalog: tools.catalog
    } }, "error")).code, "invalid_tools");
    const imported = await form(request, "tools_import", {format: "skill",
      source: "---\nname: sample\ndescription: Offline test\n---\nSynthetic description."});
    assert.equal(imported.added, 1);
    const updated = await form(request, "tools_read", null);
    assert.notEqual(updated.revision, tools.revision);
    assert.equal(updated.catalog.skills[0].enabled, false);
    assert.deepEqual(await form(request, "memory_import", [memory]), { added: 1, skipped: 0 });
    assert.deepEqual(await form(request, "knowledge_import", [knowledge]), { added: 1, skipped: 0 });
    await verifyNotes(request, true);

    // A second conversation gets relevant notes but no history from the first.
    removed = await create(request);
    assert.notEqual(removed.id, room.id);
    await chat(request, removed, "霜橋車站的集合顏色和月台編號是什麼？", { references: [memory, knowledge] });
    await request("conversation.delete", { id: removed.id }, "ok");
    await verifyRoom(request, room);
  });

  await launch(other, async request => {
    assert.deepEqual((await request("conversation.list")).items, []);
    assert.equal((await request("conversation.open", { id: room.id }, "error")).code, "not_found");
    await verifyNotes(request, false);
  });
  await launch(home, async request => {
    assert.equal((await request("conversation.open", { id: removed.id }, "error")).code, "not_found");
    await retry(request, room);
    await verifyRoom(request, room);
    await verifyNotes(request, true);
  });
}

async function main() {
  if (process.argv.length !== 3 || !process.argv[2]) {
    throw new Error("Usage: node blood/verify/host.mjs <path-to-Blood-exe>");
  }
  const exe = resolve(process.argv[2]);
  const root = await mkdtemp(join(tmpdir(), "loki-blood-host-"));
  try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening", { signal: AbortSignal.timeout(5000) });
    await exercise(exe, root);
  } finally {
    try {
      const stopped = new Promise(done => server.close(done));
      server.closeAllConnections();
      await bounded(stopped, "mock server shutdown", 3000);
    } finally {
      await rm(root, { recursive: true, force: true, maxRetries: 3 });
    }
  }
  if (modelError) throw modelError;
  console.log("Blood host V1 passed (" + calls + " mock completions, 3 launches)");
}

try {
  await main();
} catch (error) {
  console.error((error.stack ?? String(error)).slice(0, 2000));
  process.exitCode = 1;
}
