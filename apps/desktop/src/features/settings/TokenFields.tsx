import { useState } from "react";
import { number } from "../../lib/format";
import type { ModelSettings, TokenLimits } from "../../lib/platform";
import type { ModelChoice } from "./useModelChoice";
import "./tokens.css";

interface Draft { scope: string; context: string; output: string }

const count = (text: string) =>
  /^\d+$/.test(text) && Number(text) > 0 && Number(text) <= 0xffffffff ? Number(text) : 0;

function fields(scope: string, limits: TokenLimits): Draft {
  return { scope, context: String(limits.context_tokens), output: String(limits.max_output_tokens) };
}

export function useTokenLimits(saved: ModelSettings, { kind, baseUrl }: ModelChoice) {
  const [draft, setDraft] = useState<Draft | null>(null);
  if (kind === "scripted") return null;
  const defaults = saved.token_defaults?.[kind];
  if (!defaults) return null;
  const address = baseUrl.replace(/\/+$/, "");
  const same = kind === saved.kind && address === saved.base_url.replace(/\/+$/, "");
  const initial = same && saved.limits ? saved.limits : defaults;
  const scope = JSON.stringify([kind, address, initial.context_tokens, initial.max_output_tokens]);
  const values = draft?.scope === scope ? draft : fields(scope, initial);
  const context = count(values.context);
  const output = count(values.output);
  const problem = !context || !output ? "請輸入大於 0 的整數。"
    : output >= context ? "上下文長度必須大於輸出額度，才能保留輸入空間。" : "";
  const changed = context !== initial.context_tokens || output !== initial.max_output_tokens;
  return {
    values, context, output, problem,
    change: changed && !problem ? { context_tokens: context, max_output_tokens: output } : undefined,
    edit: (patch: Partial<Pick<Draft, "context" | "output">>) => setDraft({ ...values, ...patch }),
    reset: () => setDraft(fields(scope, defaults)),
  };
}

interface Props {
  budget: ReturnType<typeof useTokenLimits>;
  choice: ModelChoice;
}

export function TokenFields({ budget, choice }: Props) {
  const { kind, lookup, model, source, baseUrl } = choice;
  const fixed = kind === "codex";
  const ollama = source === "ollama" ||
    (kind === "openai_compatible" && /^https?:\/\/(?:ollama(?::\d+)?|[^/]+:11434)\/v1\/?$/i.test(baseUrl));
  const loaded = lookup.state === "found" ? lookup.info?.[model]?.loaded_context : null;
  if (!budget) return (
    <div className="setting-note">
      <h4 className="setting-name">上下文與輸出</h4>
      請將主機更新至 0.3.23 以上，或從「進階設定 → 聊天模型」編輯 TOML。
    </div>
  );
  const { values, context, output, edit, problem } = budget;
  const available = context - output;
  return (
    <fieldset className="token-budget" disabled={choice.isApplying}>
      <legend className="setting-name">上下文與輸出</legend>
      <div className="token-inputs">
        <label className="field">
          <span className="field-label">上下文長度（tokens）</span>
          <input className="input data" inputMode="numeric" value={values.context}
            onChange={e => edit({ context: e.target.value })} />
        </label>
        <label className="field">
          <span className="field-label">{fixed ? "固定預留" : "輸出上限"}（tokens）</span>
          <input className="input data" inputMode="numeric" value={values.output} readOnly={fixed}
            onChange={e => edit({ output: e.target.value })} />
        </label>
      </div>
      <div className="token-actions">
        {problem ? <p className="settings-error" role="alert">{problem}</p> : (
          <p className="setting-note" aria-live="polite">輸入與工具共用 <strong>{number(available)}</strong> tokens</p>
        )}
        <button className="button button-small" type="button" onClick={budget.reset}>恢復預設額度</button>
      </div>
      {!problem && <div className="token-split" aria-hidden="true">
        <span style={{ width: `${100 * available / context}%` }} />
      </div>}
      <p className="setting-note">{fixed
        ? "ChatGPT 的輸出由服務決定。Loki 只在整理對話時預留這部分空間。"
        : "思考可能占用輸出額度。若只收到思考內容，可先提高輸出上限。總長度不變時，可帶入的歷史對話會變少。"}</p>
      {ollama && (
        <>
          <div className="token-actions">
            <p className="setting-note">{loaded ? `Ollama 已載入的上下文長度為 ${number(loaded)} tokens`
              : lookup.state === "looking" || (lookup.state === "found" && lookup.pending)
                ? "正在讀取 Ollama 的上下文長度…" : "Ollama 未回報已載入的上下文長度。"}</p>
            <button type="button" className="button button-small" onClick={choice.lookAgain}
              disabled={lookup.state === "looking" || (lookup.state === "found" && lookup.pending)}>重新讀取</button>
          </div>
          {loaded && context > loaded && <p role="status" className="settings-error">
            Loki 的上下文長度超過 Ollama 目前的容量，較早的內容可能被截斷。
          </p>}
          <p className="setting-note">這裡只調整 Loki 的額度。變更 Ollama 的上下文長度需到主機上的 Ollama 設定，調高會增加記憶體用量。</p>
        </>
      )}
    </fieldset>
  );
}
