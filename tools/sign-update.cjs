// Release owner only. Sign the exact UTF-8 manifest bytes, never an installer path.
// The private key is protected by Windows DPAPI for the current account.
// It never appears in an argument, the checkout, release assets or logs.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const { execFileSync } = require("node:child_process");

const root = path.resolve(__dirname, "..");
const publicFile = path.join(root, "crates/helpers/src/update-key.pub");
const prefix = Buffer.from("302a300506032b6570032100", "hex"); // Ed25519 SubjectPublicKeyInfo
const version = JSON.parse(fs.readFileSync(path.join(root, "apps/desktop/package.json"), "utf8")).version;

function keyFile() {
  if (process.platform !== "win32") throw Error("Signing requires the Windows release account.");
  return path.join(process.env.LOCALAPPDATA, "icercat", "LokiReleaseKeys", "updates-v1.dpapi");
}

function protect(bytes, decrypt) {
  const operation = decrypt ? "Unprotect" : "Protect";
  const command = [
    "$ErrorActionPreference='Stop'",
    "Add-Type -AssemblyName System.Security",
    "$data=[Convert]::FromBase64String([Console]::ReadLine())",
    "$result=[Security.Cryptography.ProtectedData]::" + operation + "($data,$null,[Security.Cryptography.DataProtectionScope]::CurrentUser)",
    "[Console]::Write([Convert]::ToBase64String($result))",
  ].join("; ");
  const ps = path.join(process.env.SystemRoot, "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
  const result = execFileSync(ps, ["-NoProfile", "-NonInteractive", "-Command", command], {
    input: bytes.toString("base64") + "\n", windowsHide: true, timeout: 20000,
    stdio: ["pipe", "pipe", "pipe"],
  });
  return Buffer.from(result.toString("ascii"), "base64");
}

function init() {
  const file = keyFile();
  if (fs.existsSync(publicFile) || fs.existsSync(file)) throw Error("Refusing to replace an existing release key.");
  const pair = crypto.generateKeyPairSync("ed25519");
  const pub = pair.publicKey.export({ format: "der", type: "spki" });
  if (!pub.subarray(0, prefix.length).equals(prefix) || pub.length !== prefix.length + 32) throw Error("Unexpected public key format");
  const secret = pair.privateKey.export({ format: "der", type: "pkcs8" });
  const wrapped = protect(secret, false);
  const recovered = protect(wrapped, true);
  if (!recovered.equals(secret)) throw Error("Key storage verification failed");
  secret.fill(0);
  recovered.fill(0);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, wrapped, { flag: "wx" });
  fs.writeFileSync(publicFile, pub.subarray(prefix.length).toString("base64") + "\n", { flag: "wx" });
  console.log("Created Windows account-protected key and public verification key.");
}

function descriptor(file, name) {
  if (path.basename(file) !== name) throw Error("Wrong file name, expected " + name);
  const info = fs.lstatSync(file);
  if (!info.isFile() || !info.size || info.size > 256 * 1024 * 1024) throw Error("Invalid artifact");
  const bytes = fs.readFileSync(file);
  return { name, size: bytes.length, sha256: crypto.createHash("sha256").update(bytes).digest("hex") };
}

function run(mode, installer, zip, manifest) {
  if (mode === "init" && !installer) return init();
  if (!["sign","verify"].includes(mode) || !manifest) {
    throw Error("Usage: node tools/sign-update.cjs sign|verify INSTALLER SERVER_ZIP MANIFEST");
  }
  if (!/^0\.3\.(0|[1-9]\d*)(?:-(?:alpha|beta|rc)\.(?:0|[1-9]\d*))?$/.test(version)) throw Error("Unexpected release line");
  const meta = {
    schema: 1, project: "icercat/LOKI", line: "0.3",
    channel: version.includes("-") ? "preview" : "stable", version,
    desktop: descriptor(installer, "Loki_" + version + "_x64-setup.exe"),
    server: descriptor(zip, "Loki-Server_" + version + "_x64.zip"),
  };
  const pub = Buffer.from(fs.readFileSync(publicFile,"utf8").trim(), "base64");
  const key = crypto.createPublicKey({ key: Buffer.concat([prefix,pub]), format:"der", type:"spki" });
  const data = Buffer.from(JSON.stringify(meta));
  let envelope;
  if (mode === "sign") {
    const secret = protect(fs.readFileSync(keyFile()), true);
    const privateKey = crypto.createPrivateKey({key: secret, format:"der", type:"pkcs8"});
    secret.fill(0);
    envelope = { payload: data.toString("base64"), signature: crypto.sign(null, data, privateKey).toString("base64") };
  } else {
    envelope = JSON.parse(fs.readFileSync(manifest, "utf8"));
  }
  if (envelope.payload !== data.toString("base64") || !crypto.verify(null, data, key, Buffer.from(envelope.signature, "base64"))) {
    throw Error("Manifest, signature or artifacts do not match the release key");
  }
  if (mode === "sign") fs.writeFileSync(manifest, JSON.stringify(envelope) + "\n", {flag:"wx"});
  console.log("Verified Loki", version, meta.channel, meta.desktop.sha256, meta.server.sha256);
}

try { run(...process.argv.slice(2)); }
catch (error) { console.error(error.message); process.exitCode = 1; }
