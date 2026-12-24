import { describe, expect, it } from "vitest";
import { transcriptOf } from "./transcript";

const LONG = "你是 Loki。".repeat(200);
const EXPECTED = [
  { role: "system", text: LONG, calls: [] },
  { role: "user", text: "幾點了", calls: [] },
  { role: "assistant", text: "我看看", calls: ['time({"zone":"Asia/Taipei"})'] },
  { role: "tool", text: "10:00", calls: [] },
];
const ARGS = '{"zone":"Asia/Taipei"}';

describe("a request reads the same whichever service it went to", () => {
  it("OpenAI", () => {
    const body = {
      model: "m",
      stream: true,
      messages: [
        { role: "system", content: LONG },
        { role: "user", content: "幾點了" },
        { role: "assistant", content: "我看看", tool_calls: [{ id: "1", function: { name: "time", arguments: ARGS } }] },
        { role: "tool", tool_call_id: "1", content: "10:00" },
      ],
    };
    expect(transcriptOf(body)).toEqual({
      messages: EXPECTED,
      settings: [["model", "m"], ["stream", "true"]],
    });
  });

  it("Anthropic", () => {
    const body = {
      model: "m",
      system: LONG,
      messages: [
        { role: "user", content: [{ type: "text", text: "幾點了" }] },
        {
          role: "assistant",
          content: [
            { type: "thinking", thinking: "", signature: "s" },
            { type: "text", text: "我看看" },
            { type: "tool_use", id: "1", name: "time", input: { zone: "Asia/Taipei" } },
          ],
        },
        { role: "user", content: [{ type: "tool_result", tool_use_id: "1", content: "10:00" }] },
      ],
    };
    expect(transcriptOf(body)).toEqual({ messages: EXPECTED, settings: [["model", "m"]] });
  });

  it("ChatGPT", () => {
    const body = {
      model: "m",
      instructions: LONG,
      input: [
        { type: "message", role: "user", content: [{ type: "input_text", text: "幾點了" }] },
        { type: "message", role: "assistant", content: [{ type: "output_text", text: "我看看" }] },
        { type: "function_call", call_id: "1", name: "time", arguments: ARGS },
        { type: "function_call_output", call_id: "1", output: "10:00" },
      ],
    };
    const { messages, settings } = transcriptOf(body);
    expect(messages).toEqual([
      ...EXPECTED.slice(0, 2),
      { role: "assistant", text: "我看看", calls: [] },
      { role: "assistant", text: "", calls: [`time(${ARGS})`] },
      EXPECTED[3],
    ]);
    expect(settings).toEqual([["model", "m"]]);
  });
});

it("shows what it does not know instead of failing", () => {
  const { messages } = transcriptOf({ messages: [{ role: "user", content: [{ type: "new", x: 1 }] }, 7] });
  expect(messages[0]?.text).toContain('"new"');
  expect(transcriptOf("text")).toEqual({ messages: [], settings: [] });
});
