// Release owner only. Sign the exact UTF-8 manifest bytes, never an installer path.
// The private key is protected by Windows DPAPI for the current account.
// It never appears in an argument, the checkout, release assets or logs.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const { crc32, inflateRawSync } = require("node:zlib");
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

// Inspect the same in-memory bytes that will be hashed. Never run an EXE or
// extract a ZIP supplied to the signing account.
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

function checkVersion(resource, name, setup) {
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
          if (text !== version && (setup || text !== version + ".0")) {
            throw Error(name + " has unexpected " + field.key + ", expected " + version);
          }
        }
        if (setup && field.key === "ProductName" && text !== "Loki") throw Error("Wrong installer product");
        seen.add(field.key);
      }
      if (setup && !["ProductName", "ProductVersion", "FileVersion"].every(key => seen.has(key))) {
        throw Error("Incomplete NSIS version information");
      }
    }
  }
  if (setup && !tables) throw Error("Missing NSIS version strings");
}

function checkExe(bytes, name, setup = false) {
  const pe = bytes.readUInt32LE(60);
  const opt = pe + 24;
  const is64 = bytes.readUInt16LE(opt) === 0x20b;
  const machine = bytes.readUInt16LE(pe + 4);
  const subsystem = name === "loki-server.exe" ? 3 : 2;
  // The x64 desktop uses a 32-bit NSIS stub. Server is console, tray is GUI.
  if (bytes.readUInt16LE(0) !== 0x5a4d || bytes.readUInt32LE(pe) !== 0x4550 ||
      (bytes.readUInt16LE(pe + 22) & 0x2002) !== 2 || bytes.readUInt16LE(opt + 68) !== subsystem ||
      !(is64 ? machine === 0x8664 : setup && machine === 0x14c && bytes.readUInt16LE(opt) === 0x10b)) {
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
  if (setup) {
    const header = range(bytes, end, 28);
    if (header.readUInt32LE(4) !== 0xdeadbeef || header.toString("latin1", 8, 20) !== "NullsoftInst" ||
        header.readUInt32LE(24) !== bytes.length - end) throw Error("Invalid or incomplete NSIS installer");
  }
  function atRva(rva, size) {
    const section = sections.find(s => rva >= s.rva && rva - s.rva + size <= s.data.length);
    if (!section) throw Error("Invalid PE resource address: " + name);
    return range(section.data, rva - section.rva, size);
  }
  const address = bytes.readUInt32LE(resources);
  const size = bytes.readUInt32LE(resources + 4);
  // The standalone Rust binaries currently have no Windows version resources.
  if (!setup && !address && !size) return;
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
  if (!setup && !versions.length) return;
  if (versions.length !== 1) throw Error("Expected a Windows version resource: " + name);
  const ids = entries(versions[0].offset, true);
  if (ids.length !== 1) throw Error("Ambiguous version resource: " + name);
  const languages = entries(ids[0].offset, false);
  if (!languages.length) throw Error("Missing version data: " + name);
  for (const { offset } of languages) {
    checkVersion(atRva(tree.readUInt32LE(offset), tree.readUInt32LE(offset + 4)), name, setup);
  }
}

// The release ZIP is a single, flat archive. Check both sets of names and
// sizes so a ZIP reader cannot see different files from the ones we inspect.
function checkZip(bytes) {
  const expected = new Set(["loki-server.exe", "loki-tray.exe", "AUDIO-NOTICES.txt"]);
  const end = bytes.length - 22;
  const tail = range(bytes, end, 22);
  const central = tail.readUInt32LE(16);
  if (tail.readUInt32LE(0) !== 0x06054b50 || tail.readUInt32LE(4) !== 0 ||
      tail.readUInt16LE(8) !== 3 || tail.readUInt16LE(10) !== 3 ||
      central + tail.readUInt32LE(12) !== end || tail.readUInt16LE(20) !== 0) {
    throw Error("Expected a single Server ZIP with exactly three files");
  }
  let pos = central;
  let total = 0;
  const spans = [];
  while (expected.size) {
    const record = range(bytes, pos, 46);
    const flags = record.readUInt16LE(8);
    const method = record.readUInt16LE(10);
    const crc = record.readUInt32LE(16);
    const compressed = record.readUInt32LE(20);
    const size = record.readUInt32LE(24);
    const nameLength = record.readUInt16LE(28);
    const name = range(bytes, pos + 46, nameLength).toString("latin1");
    const attrs = record.readUInt32LE(38);
    const local = record.readUInt32LE(42);
    total += size;
    if (record.readUInt32LE(0) !== 0x02014b50 || !expected.delete(name) ||
        (flags & ~0x080e) || ![0, 8].includes(method) || !size || total > maxPackage ||
        record.readUInt16LE(30) || record.readUInt16LE(34) || (attrs & 0x410) ||
        ![0, 8].includes(attrs >>> 28)) throw Error("Unexpected or unsafe Server ZIP entry");
    pos += 46 + nameLength + record.readUInt16LE(32);

    const header = range(bytes, local, 30);
    if (header.readUInt32LE(0) !== 0x04034b50 || header.readUInt16LE(6) !== flags ||
        header.readUInt16LE(8) !== method || header.readUInt16LE(26) !== nameLength ||
        header.readUInt16LE(28) || range(bytes, local + 30, nameLength).toString("latin1") !== name) {
      throw Error("ZIP local header mismatch: " + name);
    }
    const start = local + 30 + nameLength;
    let next = start + compressed;
    const values = record.subarray(16, 28);
    if (flags & 8) {
      // Streaming ZIP writers may defer these three fields until after the data.
      for (const i of [0, 4, 8]) {
        const localValue = header.readUInt32LE(14 + i);
        if (localValue && localValue !== values.readUInt32LE(i)) throw Error("Inconsistent ZIP header: " + name);
      }
      if (bytes.readUInt32LE(next) === 0x08074b50) next += 4;
      if (!range(bytes, next, 12).equals(values)) throw Error("Wrong ZIP data descriptor: " + name);
      next += 12;
    } else if (!header.subarray(14, 26).equals(values)) {
      throw Error("ZIP size or checksum mismatch: " + name);
    }
    if (next > central) throw Error("Invalid ZIP data bounds");
    spans.push([local, next]);
    const packed = range(bytes, start, compressed);
    let data = packed;
    if (method === 8) {
      const result = inflateRawSync(packed, { info: true, maxOutputLength: size });
      if (result.engine.bytesWritten !== compressed) throw Error("Trailing compressed data: " + name);
      data = result.buffer;
    }
    if (data.length !== size || crc32(data) !== crc) throw Error("Corrupt ZIP entry: " + name);
    if (name === "AUDIO-NOTICES.txt") {
      if (!data.equals(fs.readFileSync(path.join(root, "apps/desktop/src-tauri", name)))) {
        throw Error("Server notices do not match the desktop release");
      }
    } else {
      checkExe(data, name);
    }
  }
  let offset = 0;
  for (const [start, next] of spans.sort((a, b) => a[0] - b[0])) {
    if (start !== offset) throw Error("Unexpected or overlapping ZIP data");
    offset = next;
  }
  if (offset !== central || pos !== end) throw Error("Unexpected ZIP directory or trailing data");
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

function run(mode, installer, zip, manifest, ...extra) {
  if (mode === "init" && installer === undefined) return init();
  if (manifest === undefined) {
    manifest = zip;
    zip = undefined;
  }
  if (!["sign", "verify"].includes(mode) || !manifest || extra.length) {
    throw Error("Usage: node tools/sign-update.cjs sign|verify INSTALLER [SERVER_ZIP] MANIFEST");
  }
  if (path.basename(manifest) !== manifestName) throw Error("Expected " + manifestName);
  if (mode === "sign" && fs.existsSync(manifest)) throw Error("Refusing to replace an existing manifest");
  const cargo = fs.readFileSync(path.join(root, "Cargo.toml"), "utf8");
  const workspace = cargo.split(/^\[workspace\.package\]\s*$/m)[1]?.split(/^\[/m)[0];
  if (typeof version !== "string" || version.length > 64 ||
      !/^0\.3\.(0|[1-9]\d*)(?:-(?:alpha|beta|rc)\.(?:0|[1-9]\d*))?$/.test(version) ||
      workspace?.match(/^version\s*=\s*"([^"]+)"/m)?.[1] !== version) {
    throw Error("Invalid or inconsistent workspace and desktop versions");
  }
  const meta = {
    schema: zip === undefined ? 2 : 1, project: "icercat/LOKI", line: "0.3",
    channel: version.includes("-") ? "preview" : "stable", version,
    desktop: descriptor(installer, "Loki_" + version + "_x64-setup.exe", (bytes, name) => checkExe(bytes, name, true)),
  };
  if (zip !== undefined) {
    meta.server = descriptor(zip, "Loki-Server_" + version + "_x64.zip", checkZip);
  }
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
  console.log("Verified Loki", version, meta.channel, meta.desktop.sha256, meta.server?.sha256 ?? "");
}

try { run(...process.argv.slice(2)); }
catch (error) { console.error(error.message); process.exitCode = 1; }
