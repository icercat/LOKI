import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { explainTurn, requestBudget } from "../../lib/explain";
import type { StepDetail } from "../../protocol/StepDetail";
import type { TurnError } from "../../protocol/TurnError";
import type { TurnView } from "../../protocol/TurnView";
import { clearDiagnostics, recordMessage, useDiagnostics } from "../../state/diagnostics";
import { useLoki } from "../../state/store";
import { Answer } from "../thread/Answer";
import { TraceSheet } from "./TraceSheet";

const error: TurnError = {
  kind: "invalid_response", stage: "stream", detail: "the reply was empty (finish: length)",
};
const failed: TurnView = {
  id: "t", conversation_id: "c", position: 0, attempt: 1, status: "failed", error,
  user_text: "private-question", reply_text: "", device: "", usage: null,
  pending: null, created_at: 0, finished_at: 1,
};
const steps = (...details: StepDetail[]) =>
  details.map((detail, seq) => ({ turn_id: "t", detail, seq, elapsed_ms: seq }));
const context: StepDetail = {
  kind: "context_built", included: 2, omitted: 0, estimated_tokens: 750, budget_tokens: 900,
};
const call: StepDetail = {
  kind: "model_called", slot: "openai", model: "gemma", endpoint: "private-endpoint",
  body: { max_tokens: 128, messages: [{ role: "user", content: "private-prompt" }] },
};
const trace = steps(context, call, { kind: "first_token", reasoning: true },
  { kind: "failed", error, response: "private-response", reasoning: "private-thought" });

afterEach(() => {
  cleanup();
  clearDiagnostics();
  useLoki.setState(useLoki.getInitialState(), true);
});

it("explains reasoning-only length in chat and trace without promoting reasoning to prose", () => {
  useLoki.setState({ turns: [failed], inspecting: "t", traces: { t: trace } });
  const { container } = render(<><Answer turn={failed} isLive={false} /><TraceSheet /></>);
  for (const panel of [screen.getByRole("alert"), screen.getByRole("complementary")]) {
    expect(panel.textContent).toContain("只收到思考內容");
    expect(panel.textContent).toContain("設定 → 模型 → 上下文與輸出");
    expect(panel.textContent).toContain("輸入估計 750 / 預算 900 tokens · 請求輸出上限 max_tokens 128");
  }
  expect(container.querySelector(".reply")).toBeNull();
  expect(container.textContent).not.toContain("private-thought");
});

it("distinguishes old host failures without guessing reasoning or inferring overflow from budgets", () => {
  expect(explainTurn(failed)?.title).toBe("模型因長度限制停止，沒有可見回覆");
  const stop = { ...error, detail: "the reply was empty (finish: stop)" };
  expect(explainTurn({ ...failed, error: stop })?.title).toBe("模型已停止，沒有可見回覆");
  expect(explainTurn({ ...failed, error: { ...error, kind: "message_too_long" } })?.fix).toContain("分段");
  const other = { ...error, detail: "unrelated length" };
  expect(explainTurn({ ...failed, error: other }, steps(context, call))?.title).toBe("模型沒有傳回可用的內容");
  expect(requestBudget(steps(call, { ...call, body: { max_tokens: 256 } }))).toContain("max_tokens 256");
  expect(requestBudget(steps(call, { ...call, body: {} }))).toBe("");
});

it("keeps measured failed-turn usage separate from estimates and configured limits", () => {
  const turn = { ...failed, usage: { prompt_tokens: 673, output_tokens: 128 } };
  useLoki.setState({ turns: [turn], inspecting: "t", traces: { t: trace } });
  render(<TraceSheet />);
  screen.getByText("服務回報累計輸入 673 · 輸出 128 tokens");
  recordMessage({ type: "turn.status", data: { turn } }, "c", false);
  expect(useDiagnostics.getState()[0]?.summary).toContain("累計輸入 673 · 輸出 128 tokens");
});

it("keeps truncated text and suggests continuing instead of reporting an empty failure", () => {
  const reply = "第一段";
  const turn: TurnView = { ...failed, status: "completed", error: null, reply_text: reply };
  const done: StepDetail = { kind: "completed", finish: "length", reply, reasoning: "", usage: null };
  useLoki.setState({ traces: { t: steps(call, done) } });
  render(<Answer turn={turn} isLive />);
  expect(screen.getByText(reply)).toBeTruthy();
  expect(screen.getByRole("status").textContent).toContain("從中斷處繼續");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(explainTurn(turn, steps(context, call, { ...done, finish: "stop" }))).toBeNull();
});

it("logs only counts and known finish labels, even for arbitrary provider values", () => {
  for (const step of [...trace, ...steps(
    { ...call, body: { max_tokens: "private-limit" } },
    { kind: "completed", finish: "private-finish", usage: null, reply: "private-answer", reasoning: "" },
  )]) recordMessage({ type: "turn.step", data: { conversation_id: "c", step } }, "c", false);
  recordMessage({ type: "turn.status", data: { turn: failed } }, "c", false);
  const log = useDiagnostics.getState().map(({ summary }) => summary).join("\n");
  expect(log).toContain("輸入估計 750 / 預算 900");
  expect(log).toContain("max_tokens 128");
  expect(log).toContain("模型回覆 0 字 · 思考 15 字 · finish: length");
  expect(log).not.toMatch(/private|the reply was empty/);
});

it("shows the difference between saved input and the separate compression request", () => {
  const prepared = steps({ ...context, compression: {
    messages: 8, before_tokens: 1800, after_tokens: 250, reused: false, sampled: true, fallback: null,
    usage: { prompt_tokens: 2020, output_tokens: 90 },
  } }, ...trace.slice(1).map(step => step.detail));
  useLoki.setState({ turns: [failed], inspecting: "t", traces: { t: prepared } });
  render(<TraceSheet />);
  screen.getByText("上下文壓縮 · 模型摘要");
  expect(screen.getByRole("complementary").textContent).toContain("本次對話輸入約省 1,550 tokens");
  expect(screen.getByRole("complementary").textContent).toContain("摘要另用輸入 2,020 · 輸出 90 tokens");
  screen.getByText(/節選後摘要/);
});

it("never displays an arbitrary fallback diagnostic supplied by a host", () => {
  const prepared = steps({ ...context, compression: {
    messages: 8, before_tokens: 1800, after_tokens: 250, reused: true, sampled: false,
    fallback: "private-error-message", usage: null,
  } }, ...trace.slice(1).map(step => step.detail));
  useLoki.setState({ turns: [failed], inspecting: "t", traces: { t: prepared } });
  render(<TraceSheet />);
  screen.getByText("上下文壓縮 · 沿用原句摘錄");
  for (const step of prepared) recordMessage({ type: "turn.step", data: { conversation_id:"c", step } }, "c", false);
  const log = useDiagnostics.getState().map(item => item.summary).join(" ");
  expect(log).toContain("壓縮 8 則 · 沿用原句摘錄");
  expect(log + screen.getByRole("complementary").textContent).not.toContain("private-error-message");
});
