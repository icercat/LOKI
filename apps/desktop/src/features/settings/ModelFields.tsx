import type { Dialect } from "../../lib/platform";
import { Segments } from "../../ui/Segments";
import { ProbeControls } from "./ProbeControls";
import { CodexLogin } from "./CodexLogin";
import type { ModelChoice, Source } from "./useModelChoice";
import { modelLabel, type Lookup } from "./useModels";

const DIALECTS: readonly { value: Dialect; label: string }[] = [
  { value: "openai_compatible", label: "OpenAI 相容" },
  { value: "anthropic_compatible", label: "Anthropic 相容" },
];

const EXAMPLES: Record<Dialect, { url: string; model: string }> = {
  openai_compatible: { url: "https://api.example.com/v1", model: "qwen3.5:9b" },
  anthropic_compatible: { url: "https://api.anthropic.com", model: "claude-sonnet-5-6" },
};

/** What the chosen service needs to know before it can be used. */
export function ModelFields({ choice }: { choice: ModelChoice }) {
  const { source, codex, models, lookup, model, setModel } = choice;
  const { dialect, setDialect } = choice;
  const example = EXAMPLES[source === "other" ? dialect : "openai_compatible"];
  const { otherUrl, setOtherUrl, apiKey, setApiKey, hasStoredKey } = choice;
  const hasModelField = source === "codex" ? models.length > 0 : source !== "scripted";
  return (
    <>
      {source === "codex" && (
        <>
          <p className="setting-note">
            對話會傳給 OpenAI，並計入你 ChatGPT 帳號的用量，能用哪些模型依帳號而定。這不是 OpenAI 公開提供的連線方式，可能會突然失效
          </p>
          <CodexLogin link={codex} />
        </>
      )}
      {source === "other" && (
        <>
          <Segments
            role="radio"
            label="服務的格式"
            options={DIALECTS}
            value={dialect}
            onChange={setDialect}
          />
          <label className="field">
            <span className="field-label">網址</span>
            <input
              className="input data"
              value={otherUrl}
              placeholder={example.url}
              spellCheck={false}
              onChange={(event) => setOtherUrl(event.target.value)}
            />
          </label>
          <label className="field">
            <span className="field-label">API 金鑰</span>
            <input
              className="input data"
              type="password"
              autoComplete="off"
              value={apiKey ?? ""}
              placeholder={hasStoredKey ? "已儲存" : "不需要時留空"}
              onChange={(event) => setApiKey(event.target.value || null)}
            />
          </label>
        </>
      )}
      {hasModelField && (
        <label className="field">
          <span className="field-label">模型</span>
          {models.length > 0 ? (
            <select
              className="input"
              value={models.includes(model) ? model : ""}
              onChange={(event) => setModel(event.target.value)}
            >
              <option value="" disabled>
                選擇模型
              </option>
              {models.map((name) => (
                <option key={name} value={name}>{modelLabel(lookup, name)}</option>
              ))}
            </select>
          ) : (
            <input
              className="input data"
              value={model}
              placeholder={example.model}
              spellCheck={false}
              onChange={(event) => setModel(event.target.value)}
            />
          )}
          <LookupNote lookup={lookup} source={source} />
        </label>
      )}
      {hasModelField && source !== "codex" && <ProbeControls lookup={lookup} model={model} names={models} />}
    </>
  );
}

function LookupNote({ lookup, source }: { lookup: Lookup; source: Source }) {
  if (lookup.state === "looking") return <span className="field-note">讀取模型清單…</span>;
  if (lookup.state === "found" && lookup.models.length === 0) {
    return <span className="field-note">服務目前沒有模型</span>;
  }
  if (lookup.state !== "failed") return null;
  return (
    <span className="settings-error">
      {source === "ollama" ? "連不到 Ollama，請先開啟" : "讀不到模型清單，請檢查網址與金鑰"}
    </span>
  );
}
