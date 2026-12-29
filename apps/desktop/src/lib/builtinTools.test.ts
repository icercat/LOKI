import { expect, it } from "vitest";
import { BUILTIN_TOOLS, builtinToolLabel } from "./builtinTools";

// Only the test reads Rust sources. The desktop catalog works without a host.
const sources = import.meta.glob<string>("../../../../crates/providers/src/tools/**/*.rs", {
  eager: true, query: "?raw", import: "default",
});

it("matches the Rust tool declarations, including conditional tools and file operations", () => {
  const rust = Object.values(sources).join("\n");
  // Providers use super::spec("…", …) or ToolSpec { name: … }. The web reader shares a constant.
  const constants = new Map(Array.from(rust.matchAll(/\bconst (\w+): &str = "(\w+)";/g), m => [m[1], m[2]] as const));
  const spec = /(?:super::spec\(|ToolSpec\s*\{\s*name:)\s*(?:"(\w+)"|([A-Z_]+)\.into\()/g;
  const names = Array.from(rust.matchAll(spec), ([, literal, constant]) => literal ?? constants.get(constant));
  expect(names).toHaveLength(Array.from(rust.matchAll(/\bimpl Tool for \w+/g)).length);
  expect(BUILTIN_TOOLS.map(tool => tool.name).sort()).toEqual(names.sort());
});

it("labels exact built-in IDs only", () => {
  expect(builtinToolLabel("web_search")).toBe("搜尋網路");
  for (const { name, label } of BUILTIN_TOOLS) expect(builtinToolLabel(name)).toBe(label);
  for (const name of ["skill_web_search", "mcp_docs__read_file", "unknown", "toString", ""]) {
    expect(builtinToolLabel(name)).toBeUndefined();
  }
});
