// Real desktop executable, one command per process. No personal settings,
// provider credentials, account, audio, video, LAN, update or tool execution.
import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";

const exe = realpathSync(resolve(process.argv[2] ?? "out/Loki-Blood.exe"));
const version = readFileSync(new URL("../package.blood", import.meta.url), "utf8")
  .match(/^\s*version:\s*"([^"]+)"/m)[1];
const base = realpathSync(tmpdir());
const dir = mkdtempSync(join(base, "blood-cli-"));
const profile = join(dir, "profiles", "blood");
const env = {
  SystemRoot: process.env.SystemRoot, WINDIR: process.env.WINDIR, HOME: dir, USERPROFILE: dir,
  APPDATA: dir, LOCALAPPDATA: dir, TEMP: dir, TMP: dir, LOKI_BLOOD_HOME: profile,
  LOKI_BLOOD_SEED: "off", LOKI_BLOOD_PORT: "1",
};

function cli(argv, success = true) {
  const proc = spawnSync(exe, argv, {
    cwd: dir, env, windowsHide: true, timeout: 20000, encoding: "utf8", input: "",
  });
  if (proc.error) throw proc.error;
  assert.notEqual(proc.status, null);
  assert.equal(proc.status === 0, success, argv.slice(0, 2).join(" ") + " " + proc.stderr.slice(0, 256));
  return proc.stdout.trim();
}
const json = (...argv) => JSON.parse(cli(argv));
try {
  assert.equal(cli(["--version"]), "Loki Blood " + version + " (base 0.3.24)");
  assert.deepEqual(json("status", "--versions"), {client: version, server: version});
  cli(["settings", "context", "16384", "1024"]);
  assert.match(cli(["settings", "context"]), /16384/);
  cli(["settings", "context", "1024", "2048"], false);
  assert.match(cli(["settings", "context"]), /16384/);
  console.log("PASS CLI desktop/host versions and persistent context limits");

  const image = join(dirname(exe), "themes", "classic", "sheet-complete.png");
  const builtins = json("theme", "list").items;
  assert.equal(builtins.length, 2);
  assert.equal(builtins[1].attribution, "thanks for the tokens from SUKO");
  cli(["theme", "remove", "loki"], false);
  cli(["theme", "use", "loki-classic"]);
  assert.equal(json("theme", "list").items[1].selected, true);
  const added = json("theme", "import", "測試外觀", image);
  cli(["theme", "use", added.id]);
  assert.equal(json("theme", "list").items.find(t => t.selected).name, "測試外觀");
  cli(["theme", "use", "loki"]);
  cli(["theme", "remove", added.id]);
  assert.equal(json("theme", "list").items.length, 2);
  assert.equal(json("pet", "status").state, "idle");
  assert.ok(cli(["pet", "draw", "synthetic"]).includes("synthetic"));
  console.log("PASS isolated theme import, selection, built-in protection and prompt export");

  const notes = join(dir, "sample.txt");
  writeFileSync(notes, "測試筆記\n另一則筆記\n");
  assert.equal(json("memory", "import", notes, "--dry-run").count, 2);
  assert.equal(json("memory", "list").items.length, 0);
  assert.equal(json("memory", "import", notes).added, 2);
  assert.equal(json("memory", "list").items.length, 2);
  const skill = join(dir, "SKILL.md");
  writeFileSync(skill, "---\nname: local\ndescription: Offline test\n---\nSynthetic text.");
  assert.equal(json("tools", "import", skill).added, 1);
  assert.equal(json("tools", "list").catalog.skills[0].enabled, false);
  assert.equal(json("helper", "memory", "status").installed, false);
  assert.equal(json("codex", "status").state, "failed");
  console.log("PASS CLI preview, note import and inactive tools, assistants and Codex");

  cli(["update", "channel", "stable"], false);
  cli(["update", "rapid", "on"]);
  const settings = json("update", "diagnostics");
  assert.equal(settings.channel, "blood");
  assert.equal(settings.interval_ms, 600000);
  assert.equal(settings.can_install, false);
  cli(["update", "prepare"], false);
  const marker = join(profile, "user-file.keep");
  writeFileSync(marker, "not owned");
  const manifest = json("uninstall", "manifest");
  assert.match(manifest.revision, /^[a-f0-9]{64}$/);
  assert.ok(manifest.entries.some(e => e.kind === "updates" && e.files === 1 && !e.blocked));
  assert.ok(manifest.entries.some(e => e.kind === "local" && e.files >= 1 && !e.blocked));
  assert.ok(manifest.entries.every(e => e.path !== marker));
  assert.equal(json("uninstall", "finish", "keep").proceed, true);
  assert.equal(readFileSync(marker, "utf8"), "not owned");
  assert.equal(json("memory", "list").items.length, 2);
  console.log("PASS isolated update channel and non-destructive uninstall review");
} finally {
  const actual = realpathSync(dir);
  if (actual === dir && dirname(actual) === base && basename(actual).startsWith("blood-cli-")) {
    rmSync(actual, {recursive: true, maxRetries: 3});
  }
}
