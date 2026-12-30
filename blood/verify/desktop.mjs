// Isolated Windows GUI smoke test. Never inherit a host address or token.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const app = resolve(process.argv[2] ?? "out/Loki-Blood.exe");
const root = await mkdtemp(join(tmpdir(), "loki-blood-ui-"));
const env = {
  SystemRoot: process.env.SystemRoot, WINDIR: process.env.WINDIR,
  USERPROFILE: root, HOME: root, TEMP: root, TMP: root, LOCALAPPDATA: root, APPDATA: root,
  LOKI_BLOOD_HOME: join(root, "host"), LOKI_BLOOD_MODEL: "local-smoke", LOKI_BLOOD_PORT: "1",
};

async function portNumber() {
  const reservation = createServer();
  reservation.listen(0, "127.0.0.1");
  await once(reservation, "listening");
  const port = reservation.address().port;
  await new Promise(done => reservation.close(done));
  return port;
}

function start(args, fields = {}) {
  const child = spawn(app, args, {
    env: { ...env, ...fields }, cwd: root, windowsHide: true, stdio: ["ignore", "ignore", "pipe"],
  });
  let log = "";
  child.stderr.on("data", data => { log = (log + data.toString()).slice(-512); });
  const closed = once(child, "close");
  return {
    child, closed, log: () => log,
    async stop() {
      if (child.exitCode === null && child.signalCode === null) child.kill();
      await closed;
    },
  };
}

async function windowTest(label, fields, expected) {
  const t = start(["--smoke"], fields);
  const timer = setTimeout(() => t.child.kill(), 12000);
  try {
    const [code, signal] = await t.closed;
    assert.equal(signal, null, label + " timed out");
    assert.equal(code, expected, label + " " + t.log());
    assert.equal((await readdir(root)).some(file => /\.csv$/i.test(file)), false,
      "a graphics counter wrote a CSV into the working directory");
    console.log(label + " OK");
  } finally {
    clearTimeout(timer);
    await t.stop();
  }
}

try {
  await windowTest("embedded desktop", {}, 0);
  const port = await portNumber();
  const token = "local-only-compatibility-fixture";
  const service = start(["--serve", String(port)], { LOKI_BLOOD_TOKEN: token });
  try {
    let ready = false;
    for (let attempt = 0; attempt < 20; attempt++) {
      await wait(120);
      if (service.child.exitCode !== null) break;
      try {
        const reply = await fetch("http://127.0.0.1:" + port + "/health", {
          redirect: "error", signal: AbortSignal.timeout(500), headers: { Connection: "close" },
        });
        ready = reply.ok && (await reply.text()).trim() === "ok";
        if (ready) break;
      } catch { /* listener starting */ }
    }
    assert.ok(ready, "host readiness " + service.log());
    const paired = {
      LOKI_BLOOD_URL: "ws://127.0.0.1:" + port + "/v1/ws",
      LOKI_BLOOD_HOME: join(root, "client"),
      LOKI_BLOOD_TOKEN: token,
    };
    await windowTest("unpaired desktop refused", { ...paired, LOKI_BLOOD_TOKEN: "invalid-fixture" }, 4);
    await windowTest("paired desktop after rejection", paired, 0);
  } finally {
    await service.stop();
  }
} finally {
  await rm(root, { recursive: true, force: true, maxRetries: 3 });
}
