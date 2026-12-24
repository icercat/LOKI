import { CodexLogin } from "./CodexLogin";
import type { ModelChoice, Source } from "./useModelChoice";
import type { Lookup } from "./useModels";

/** What the chosen service needs to know before it can be used. */
export function ModelFields({ choice }: { choice: ModelChoice }) {
  const { source, codex, models, lookup, model, setModel } = choice;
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
          <label className="field">
            <span className="field-label">網址</span>
            <input
              className="input data"
              value={otherUrl}
              placeholder="https://api.example.com/v1"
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
                <option key={name}>{name}</option>
              ))}
            </select>
          ) : (
            <input
              className="input data"
              value={model}
              placeholder="qwen3.5:9b"
              spellCheck={false}
              onChange={(event) => setModel(event.target.value)}
            />
          )}
          <LookupNote lookup={lookup} source={source} />
        </label>
      )}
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
