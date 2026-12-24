import type { JsonValue } from "../protocol/serde_json/JsonValue";

type Fields = { [key: string]: JsonValue | undefined };

export interface Said {
  /** `system`, `user`, `assistant`, `tool` or `thinking`, whatever the service calls it. */
  role: string;
  text: string;
  /** Tools it asked for, as `name(arguments)`. */
  calls: string[];
}

export interface Transcript {
  messages: Said[];
  /** The small settings beside them, such as the model. */
  settings: [name: string, value: string][];
}

/** Longer than any setting: a text that has no place among them. */
const MAX_SETTING = 80;
/** Where the first message is when it has a place of its own. */
const INSTRUCTIONS = ["system", "instructions"];

const fieldsOf = (value: JsonValue | undefined): Fields =>
  typeof value === "object" && value !== null && !Array.isArray(value) ? value : {};

const listOf = (value: JsonValue | undefined): JsonValue[] => (Array.isArray(value) ? value : []);

const written = (value: JsonValue | undefined): string => {
  if (value === undefined || value === null) return "";
  return typeof value === "string" ? value : JSON.stringify(value, null, 2);
};

const said = (role: string, text: string, calls: string[] = []): Said => ({ role, text, calls });

const callOf = (name: JsonValue | undefined, args: JsonValue | undefined) => [
  `${written(name)}(${typeof args === "string" ? args : JSON.stringify(args ?? {})})`,
];

/** One piece of a message that comes in pieces. */
function fromBlock(role: string, block: JsonValue): Said {
  const fields = fieldsOf(block);
  switch (fields.type) {
    case "text":
    case "input_text":
    case "output_text":
      return said(role, written(fields.text));
    case "thinking":
      return said("thinking", written(fields.thinking));
    case "redacted_thinking":
      return said("thinking", "");
    case "tool_use":
      return said(role, "", callOf(fields.name, fields.input));
    case "tool_result":
      return said("tool", textOf(fields.content));
    default:
      return said(role, written(block));
  }
}

const textOf = (content: JsonValue | undefined): string =>
  Array.isArray(content)
    ? content.map((block) => fromBlock("", block).text).join("\n")
    : written(content);

function fromMessage(message: JsonValue): Said[] {
  const fields = fieldsOf(message);
  if (fields.type === "function_call") {
    return [said("assistant", "", callOf(fields.name, fields.arguments))];
  }
  if (fields.type === "function_call_output") return [said("tool", textOf(fields.output))];
  const role = fields.role === "developer" ? "system" : written(fields.role);
  const pieces = Array.isArray(fields.content)
    ? fields.content.map((block) => fromBlock(role, block))
    : [said(role, written(fields.content))];
  const calls = listOf(fields.tool_calls).flatMap((call) => {
    const { name, arguments: args } = fieldsOf(fieldsOf(call).function);
    return callOf(name, args);
  });
  return [...pieces, said(role, "", calls)];
}

/** Neighbours of one side become one, and what says nothing is left out. */
function joined(all: readonly Said[]): Said[] {
  return all.reduce<Said[]>((list, next) => {
    if (!next.text && next.calls.length === 0) return list;
    const last = list.at(-1);
    if (last?.role !== next.role || last.role === "tool") return [...list, next];
    const text = [last.text, next.text].filter(Boolean).join("\n\n");
    return [...list.slice(0, -1), said(last.role, text, [...last.calls, ...next.calls])];
  }, []);
}

/** A recorded request the way it reads, for every kind of service Loki talks to. */
export function transcriptOf(body: JsonValue): Transcript {
  const fields = fieldsOf(body);
  const instructions = INSTRUCTIONS.map((name) => said("system", textOf(fields[name])));
  const sent = [...listOf(fields.messages), ...listOf(fields.input)];
  const settings = Object.entries(fields).flatMap(([name, value]): Transcript["settings"] => {
    const isSmall = value !== undefined && value !== null && typeof value !== "object";
    const shown = String(value);
    return isSmall && !INSTRUCTIONS.includes(name) && shown.length <= MAX_SETTING
      ? [[name, shown]]
      : [];
  });
  return {
    messages: [...joined(instructions), ...sent.flatMap((message) => joined(fromMessage(message)))],
    settings,
  };
}
