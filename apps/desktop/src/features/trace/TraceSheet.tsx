import { type ReactNode, useEffect, useState } from "react";
import { ANSWERS, explainTool, explainTurn, OUTCOMES, requestBudget, STAGES, VERDICTS } from "../../lib/explain";
import { splitFiles } from "../../lib/files";
import { number, seconds } from "../../lib/format";
import { findStep, type Phase, type PhaseKind, phasesOf } from "../../lib/phases";
import type { StepDetail } from "../../protocol/StepDetail";
import type { TraceStep } from "../../protocol/TraceStep";
import type { TurnView } from "../../protocol/TurnView";
import { inspect, useLoki } from "../../state/store";
import { Diff, Extent } from "../../ui/Diff";
import { Icon } from "../../ui/Icon";
import { Segments } from "../../ui/Segments";
import { Record } from "./Record";

const TICK_MS = 100;
const NO_STEPS: readonly TraceStep[] = [];

const PHASE_NAMES: { [K in PhaseKind]: string } = {
  prepare: "讀取對話",
  wait: "等待模型",
  reply: "回覆",
  choose: "選擇工具",
  tool: "工具",
};

const nameOf = ({ kind, begun }: Phase) =>
  begun?.kind === "tool_requested" ? explainTool(begun.call).doing : PHASE_NAMES[kind];

/** What was asked, or the files where that is all there was. */
function aboutOf(text: string): string {
  const { words, files } = splitFiles(text);
  return words || files.map(({ name }) => name).join("、");
}

export function TraceSheet() {
  const id = useLoki((state) => state.inspecting);
  const turn = useLoki((state) => state.turns.find((item) => item.id === id));
  const steps = useLoki((state) => (id && state.traces[id]) || NO_STEPS);
  const attempts = useLoki((state) => state.turns)
    .filter((item) => item.position === turn?.position)
    .map((item) => ({ value: item.id, label: `第 ${item.attempt} 次` }));
  if (!turn) return null;

  return (
    <aside className="sheet" aria-label="過程">
      <header className="sheet-bar">
        <h2 className="dialog-title">過程</h2>
        <p className="sheet-about">{aboutOf(turn.user_text)}</p>
        <button
          type="button"
          className="icon-button"
          aria-label="關閉過程"
          onClick={() => inspect(null)}
        >
          <Icon name="close" />
        </button>
      </header>
      <div className="sheet-body">
        {attempts.length > 1 && (
          <Segments
            role="tabs"
            label="嘗試"
            options={attempts}
            value={turn.id}
            onChange={(next) => void inspect(next)}
          />
        )}
        <Clockwork key={turn.id} turn={turn} steps={steps} />
        <Record key={`record-${turn.id}`} steps={steps} />
      </div>
    </aside>
  );
}

/** Time since the message was accepted, ticking until the turn ends. */
function useElapsed(turn: TurnView, steps: readonly TraceStep[]): number {
  const last = steps.at(-1)?.elapsed_ms ?? 0;
  const isRunning = turn.finished_at === null;
  // Counted from the newest step, so clocks on two computers need not agree.
  const [extra, setExtra] = useState(0);
  // Runs on purpose when these change: a new step restarts the count
  useEffect(() => {
    setExtra(0);
    if (!isRunning) return;
    const startedAt = performance.now();
    const timer = setInterval(() => setExtra(performance.now() - startedAt), TICK_MS);
    return () => clearInterval(timer);
  }, [isRunning, steps.length]);
  return isRunning ? last + extra : last;
}

function Clockwork({ turn, steps }: { turn: TurnView; steps: readonly TraceStep[] }) {
  const elapsed = useElapsed(turn, steps);
  const firstToken = findStep(steps, "first_token");
  const phases = phasesOf(steps);
  const note = explainTurn(turn, steps);
  const budget = note?.budget ?? requestBudget(steps);

  return (
    <>
      <dl className="figures">
        <Figure name="總時間" value={(elapsed / 1000).toFixed(2)} unit="秒" />
        <Figure
          name={firstToken?.detail.reasoning ? "首個思考片段" : "第一個字"}
          value={firstToken ? (firstToken.elapsed_ms / 1000).toFixed(2) : "–"}
          unit={firstToken ? "秒" : ""}
        />
        <Figure name="輸出" value={turn.usage ? number(turn.usage.output_tokens) : "–"} unit="" />
      </dl>
      {budget && <p className="phase-facts">{budget}</p>}
      {turn.error && turn.usage && (
        <p className="phase-facts">服務回報累計輸入 {number(turn.usage.prompt_tokens)} · 輸出 {number(turn.usage.output_tokens)} tokens</p>
      )}
      {note && (
        <p className={turn.error ? "phase-facts is-bad" : "phase-facts"}>
          <strong>{note.title}</strong><br />{note.fix}
        </p>
      )}
      <ol className="phases">
        {phases.map((phase, place) => (
          <PhaseRow key={place} phase={phase} elapsed={elapsed}>
            <PhaseFacts phase={phase} steps={steps} />
            {phase.end === "failed" && phase.kind !== "tool" && turn.error && (
              <p className="phase-facts is-bad">
                <span className="data">{turn.error.detail}</span>
              </p>
            )}
            {phase.end === "cancelled" && <Stopped steps={steps} />}
          </PhaseRow>
        ))}
      </ol>
    </>
  );
}

function Figure({ name, value, unit }: { name: string; value: string; unit: string }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>
        {value}
        {unit && <small>{unit}</small>}
      </dd>
    </div>
  );
}

function PhaseRow({
  phase,
  elapsed,
  children,
}: {
  phase: Phase;
  elapsed: number;
  children: ReactNode;
}) {
  const to = phase.to ?? elapsed;
  const share = (ms: number) => (elapsed > 0 ? (ms / elapsed) * 100 : 0);
  // Keep the smallest bar inside the track when it starts at the very end.
  const left = Math.min(share(phase.from), 99);
  return (
    <li className={`phase is-${phase.end}`}>
      <span className="phase-at">{(phase.from / 1000).toFixed(2)}</span>
      <div className="phase-head">
        <span>{nameOf(phase)}</span>
        <span className="phase-time">{seconds(to - phase.from)}</span>
      </div>
      <div className="phase-track">
        <div
          className="phase-bar"
          style={{ marginLeft: `${left}%`, width: `${share(to - phase.from)}%` }}
        />
      </div>
      {children}
    </li>
  );
}

function PhaseFacts({ phase, steps }: { phase: Phase; steps: readonly TraceStep[] }) {
  if (phase.kind === "prepare") return <Prepared steps={steps} />;
  if (phase.kind === "tool") return <ToolFacts phase={phase} />;
  if (phase.begun?.kind === "model_called") {
    const { model, endpoint } = phase.begun;
    return (
      <p className="phase-facts data">
        {model}
        {endpoint !== model && (
          <>
            <br />
            {endpoint}
          </>
        )}
      </p>
    );
  }
  if (phase.kind !== "reply") return null;
  const done = findStep(steps, "completed")?.detail;
  const facts = [
    done?.reasoning && done.reply.trim() && "先思考再回覆",
    done?.usage && `輸入 ${number(done.usage.prompt_tokens)} tokens`,
  ].filter(Boolean);
  return facts.length > 0 ? <p className="phase-facts">{facts.join(" · ")}</p> : null;
}

function fallbackReason(reason: string) {
  switch (reason) {
    case "timeout": return "摘要逾時";
    case "incomplete": case "interrupted": return "摘要未完成";
    case "tool": return "已拒絕摘要中的工具要求";
    case "budget": case "length": return "摘要超出預算";
    case "empty": return "模型未提供摘要";
    case "format": return "摘要格式不符";
    default: return "摘要服務無法使用";
  }
}

function Prepared({ steps }: { steps: readonly TraceStep[] }) {
  const device = findStep(steps, "received")?.detail.device;
  const built = findStep(steps, "context_built")?.detail;
  const recalled = findStep(steps, "memory_recalled")?.detail;
  const info = built?.compression;
  const facts = [
    device && `來自 ${device}`,
    built && `保留原文 ${built.included} 則`,
    built && built.omitted > 0 && `省略 ${built.omitted} 則`,
  ].filter(Boolean);
  return (
    <>
      <p className="phase-facts">{facts.join(" · ")}</p>
      {info && (
        <p className="phase-facts">
          <strong>上下文壓縮 · {info.reused ? "沿用" : ""}{info.fallback ? "原句摘錄" : "模型摘要"}</strong>
          <br />
          {number(info.messages)} 則 · {number(info.before_tokens)} → {number(info.after_tokens)} tokens
          <br />本次對話輸入約省 {number(info.before_tokens - info.after_tokens)} tokens
          {info.fallback && <><br />{fallbackReason(info.fallback)}</>}
          {info.sampled && !info.fallback && <><br />舊內容過長，已節選後摘要。</>}
          {info.usage && <><br />摘要另用輸入 {number(info.usage.prompt_tokens)} · 輸出 {number(info.usage.output_tokens)} tokens</>}
        </p>
      )}
      {recalled && recalled.items.length > 0 && (
        <ul className="recalled" aria-label="想起的記憶">
          {recalled.items.map((item, place) => (
            <li key={place}>
              <Icon name="memory" size={14} />
              <span className="recalled-text">{item.text}</span>
              {item.score > 0 && (
                <span className="recalled-score data">{item.score.toFixed(2)}</span>
              )}
            </li>
          ))}
        </ul>
      )}
      {recalled?.error && (
        <p className="phase-facts is-bad">
          無法搜尋記憶
          <br />
          <span className="data">{recalled.error}</span>
        </p>
      )}
    </>
  );
}

function ToolFacts({ phase }: { phase: Phase }) {
  if (phase.begun?.kind !== "tool_requested") return null;
  const { detail, reason, folder } = explainTool(phase.begun.call);
  const { change } = phase.begun;
  const result = phase.finished?.kind === "tool_finished" ? phase.finished : null;
  return (
    <>
      {reason && <p className="phase-facts">{reason}</p>}
      {(change || detail) && (
        <p className="phase-facts">
          <span className="data">{change?.path ?? detail}</span>
          {change && <Extent added={change.added} removed={change.removed} />}
        </p>
      )}
      {folder && <p className="phase-facts data">{folder}</p>}
      {change && <Diff text={change.diff} />}
      <Decisions steps={phase.decided ?? []} />
      {result && <p className="phase-facts">{OUTCOMES[result.outcome]}</p>}
      {result?.output && <p className="tool-output data">{result.output}</p>}
    </>
  );
}

/** Who had a say before a command ran, in the order they said it. */
function Decisions({ steps }: { steps: readonly StepDetail[] }) {
  return steps.map((step, place) => {
    if (step.kind === "tool_reviewed") {
      return (
        <p key={place} className="phase-facts">
          審查：{VERDICTS[step.verdict]}
          {step.why && `，${step.why}`}
          <br />
          <span className="data">{step.reviewer}</span>
        </p>
      );
    }
    if (step.kind !== "tool_answered") return null;
    return (
      <p key={place} className="phase-facts">
        {step.device && `${step.device}：`}
        {ANSWERS[step.answer]}
      </p>
    );
  });
}

function Stopped({ steps }: { steps: readonly TraceStep[] }) {
  const stage = findStep(steps, "cancelled")?.detail.stage;
  return stage ? <p className="phase-facts">{STAGES[stage]}停止</p> : null;
}
