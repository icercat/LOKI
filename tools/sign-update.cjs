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
const maxPackage = 256 * 1024 * 1024;
const maxEnvelope = 32 * 1024;
const maxPayload = 16 * 1024;
const manifestName = "loki-update.json";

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

function readFile(file, name, limit) {
  if (path.basename(file) !== name) throw Error("Wrong file name, expected " + name);
  const info = fs.lstatSync(file);
  if (!info.isFile() || !info.size || info.size > limit) throw Error("Invalid file or size: " + name);
  const bytes = fs.readFileSync(file);
  if (bytes.length !== info.size) throw Error("File changed while reading " + name);
  return bytes;
}

// Inspect the same in-memory bytes that will be hashed. Never run the installer.
function range(bytes, start, size) {
  if (start < 0 || size < 0 || start + size > bytes.length) throw Error("Invalid artifact bounds");
  return bytes.subarray(start, start + size);
}

// VS_VERSION_INFO and its children are length-prefixed and DWORD-aligned.
function versionBlock(bytes) {
  const block = range(bytes, 0, bytes.readUInt16LE(0));
  const align = n => Math.ceil(n / 4) * 4;
  let end = 6;
  while (block.readUInt16LE(end) !== 0) end += 2;
  const key = block.toString("utf16le", 6, end);
  const start = align(end + 2);
  const length = block.readUInt16LE(2) * (block.readUInt16LE(4) === 1 ? 2 : 1);
  const value = range(block, start, length);
  function* children() {
    for (let pos = align(start + length); pos < block.length;) {
      const child = versionBlock(block.subarray(pos));
      yield child;
      pos += align(child.size);
    }
  }
  return { key, value, children, size: block.length };
}

function checkVersion(resource, name) {
  const info = versionBlock(resource);
  if (info.key !== "VS_VERSION_INFO" || info.value.readUInt32LE(0) !== 0xfeef04bd) {
    throw Error("Invalid version resource: " + name);
  }
  for (const offset of [8, 16]) {
    const parts = [2, 0, 6, 4].map(i => info.value.readUInt16LE(offset + i));
    if (parts.slice(0, 3).join(".") !== version.split("-")[0] || (!version.includes("-") && parts[3])) {
      throw Error("Wrong binary version in " + name + ", expected " + version);
    }
  }
  let tables = 0;
  for (const group of info.children()) {
    if (group.key !== "StringFileInfo") continue;
    for (const table of group.children()) {
      tables++;
      const seen = new Set();
      for (const field of table.children()) {
        const text = field.value.toString("utf16le").replace(/\0$/, "");
        if (field.key === "ProductVersion" || field.key === "FileVersion") {
          if (text !== version) {
            throw Error(name + " has unexpected " + field.key + ", expected " + version);
          }
        }
        if (field.key === "ProductName" && text !== "Loki Omni") throw Error("Wrong installer product");
        seen.add(field.key);
      }
      if (!["ProductName", "ProductVersion", "FileVersion"].every(key => seen.has(key))) {
        throw Error("Incomplete NSIS version information");
      }
    }
  }
  if (!tables) throw Error("Missing NSIS version strings");
}

function checkExe(bytes, name) {
  const pe = bytes.readUInt32LE(60);
  const opt = pe + 24;
  const is64 = bytes.readUInt16LE(opt) === 0x20b;
  const machine = bytes.readUInt16LE(pe + 4);
  // The x64 desktop uses a 32-bit NSIS stub.
  if (bytes.readUInt16LE(0) !== 0x5a4d || bytes.readUInt32LE(pe) !== 0x4550 ||
      (bytes.readUInt16LE(pe + 22) & 0x2002) !== 2 || bytes.readUInt16LE(opt + 68) !== 2 ||
      !(is64 ? machine === 0x8664 : machine === 0x14c && bytes.readUInt16LE(opt) === 0x10b)) {
    throw Error("Wrong Windows executable type: " + name);
  }
  const table = opt + bytes.readUInt16LE(pe + 20);
  const count = bytes.readUInt16LE(pe + 6);
  const resources = opt + (is64 ? 112 : 96) + 16;
  if (!count || count > 96 || resources + 8 > table) throw Error("Invalid PE headers: " + name);
  let end = 0;
  const sections = [];
  for (let i = 0; i < count; i++) {
    const s = table + i * 40;
    const raw = bytes.readUInt32LE(s + 20);
    const size = bytes.readUInt32LE(s + 16);
    sections.push({ rva: bytes.readUInt32LE(s + 12), data: range(bytes, raw, size) });
    end = Math.max(end, raw + size);
  }
  const header = range(bytes, end, 28);
  if (header.readUInt32LE(4) !== 0xdeadbeef || header.toString("latin1", 8, 20) !== "NullsoftInst" ||
      header.readUInt32LE(24) !== bytes.length - end) throw Error("Invalid or incomplete NSIS installer");
  function atRva(rva, size) {
    const section = sections.find(s => rva >= s.rva && rva - s.rva + size <= s.data.length);
    if (!section) throw Error("Invalid PE resource address: " + name);
    return range(section.data, rva - section.rva, size);
  }
  const address = bytes.readUInt32LE(resources);
  const size = bytes.readUInt32LE(resources + 4);
  const tree = atRva(address, size);
  function entries(pos, directory) {
    const n = tree.readUInt16LE(pos + 12) + tree.readUInt16LE(pos + 14);
    if (n > 1024) throw Error("Oversized resource directory");
    return Array.from({ length: n }, (_, i) => {
      const p = pos + 16 + 8 * i;
      const target = tree.readUInt32LE(p + 4);
      if (Boolean(target >>> 31) !== directory) throw Error("Invalid resource directory");
      return { id: tree.readUInt32LE(p), offset: target & 0x7fffffff };
    });
  }
  const versions = entries(0, true).filter(e => e.id === 16); // RT_VERSION
  if (versions.length !== 1) throw Error("Expected a Windows version resource: " + name);
  const ids = entries(versions[0].offset, true);
  if (ids.length !== 1) throw Error("Ambiguous version resource: " + name);
  const languages = entries(ids[0].offset, false);
  if (!languages.length) throw Error("Missing version data: " + name);
  for (const { offset } of languages) {
    checkVersion(atRva(tree.readUInt32LE(offset), tree.readUInt32LE(offset + 4)), name);
  }
}

function descriptor(file, name, inspect) {
  const bytes = readFile(file, name, maxPackage);
  inspect(bytes, name);
  return { name, size: bytes.length, sha256: crypto.createHash("sha256").update(bytes).digest("hex") };
}

function base64(text, size, label) {
  const bytes = Buffer.from(text, "base64");
  if (bytes.length !== size || bytes.toString("base64") !== text) throw Error("Invalid " + label);
  return bytes;
}

function verifyEnvelope(bytes, data, key) {
  if (bytes.length > maxEnvelope || data.length > maxPayload) throw Error("Update manifest too large");
  const text = bytes.toString("utf8");
  const envelope = JSON.parse(text);
  // JSON.parse alone silently accepts duplicate fields. The two values are
  // canonical Base64 strings, so neither can contain whitespace or escapes.
  if (!envelope || Object.keys(envelope).length !== 2 ||
      typeof envelope.signature !== "string" || envelope.payload !== data.toString("base64") ||
      text.replace(/[ \r\n\t]/g, "") !== JSON.stringify(envelope) ||
      !crypto.verify(null, data, key, base64(envelope.signature, 64, "signature"))) {
    throw Error("Manifest, signature or artifacts do not match the release key");
  }
}

function run(mode, installer, manifest, ...extra) {
  if (mode === "init" && installer === undefined) return init();
  if (!["sign", "verify"].includes(mode) || !manifest || extra.length) {
    throw Error("Usage: node tools/sign-update.cjs sign|verify INSTALLER MANIFEST");
  }
  if (path.basename(manifest) !== manifestName) throw Error("Expected " + manifestName);
  if (mode === "sign" && fs.existsSync(manifest)) throw Error("Refusing to replace an existing manifest");
  const cargo = fs.readFileSync(path.join(root, "Cargo.toml"), "utf8");
  const workspace = cargo.split(/^\[workspace\.package\]\s*$/m)[1]?.split(/^\[/m)[0];
  if (typeof version !== "string" || version.length > 64 ||
      !/^0\.3\.(?:0|[1-9]\d*)-omni\.(?:0|[1-9]\d*)$/.test(version) ||
      workspace?.match(/^version\s*=\s*"([^"]+)"/m)?.[1] !== version) {
    throw Error("Invalid or inconsistent workspace and desktop versions");
  }
  const meta = {
    schema: 2, project: "icercat/LOKI", line: "0.3",
    channel: "preview", version,
    desktop: descriptor(installer, "Loki-Omni_" + version + "_x64-setup.exe", checkExe),
  };
  const pub = base64(fs.readFileSync(publicFile, "utf8").trim(), 32, "public key");
  const key = crypto.createPublicKey({ key: Buffer.concat([prefix,pub]), format:"der", type:"spki" });
  const data = Buffer.from(JSON.stringify(meta));
  let bytes;
  if (mode === "sign") {
    const secret = protect(fs.readFileSync(keyFile()), true);
    const privateKey = crypto.createPrivateKey({key: secret, format:"der", type:"pkcs8"});
    secret.fill(0);
    const envelope = { payload: data.toString("base64"), signature: crypto.sign(null, data, privateKey).toString("base64") };
    bytes = Buffer.from(JSON.stringify(envelope) + "\n");
  } else {
    bytes = readFile(manifest, manifestName, maxEnvelope);
  }
  verifyEnvelope(bytes, data, key);
  if (mode === "sign") fs.writeFileSync(manifest, bytes, {flag:"wx"});
  console.log("Verified Loki Omni", version, meta.channel, meta.desktop.sha256);
}

try { run(...process.argv.slice(2)); }
catch (error) { console.error(error.message); process.exitCode = 1; }
