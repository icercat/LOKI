import { useState } from "react";
import {
  applyModel,
  type ModelSettings,
  type Session,
} from "../../lib/platform";
import { Segments } from "../../ui/Segments";
import { CodexLogin } from "./CodexLogin";
import { useCodex } from "./useCodex";
import { type Lookup, OLLAMA_URL, useModels } from "./useModels";

type Source = "scripted" | "codex" | "ollama" | "other";

const SOURCES: readonly { value: Source; label: string }[] = [
  { value: "scripted", label: "模擬" },
  { value: "codex", label: "ChatGPT" },
  { value: "ollama", label: "Ollama" },
  { value: "other", label: "其他服務" },
];

const sourceOf = ({ kind, base_url }: ModelSettings): Source =>
  kind !== "openai_compatible" ? kind : base_url === OLLAMA_URL ? "ollama" : "other";

const KINDS: Record<Source, ModelSettings["kind"]> = {
  scripted: "scripted",
  codex: "codex",
  ollama: "openai_compatible",
  other: "openai_compatible",
};

interface Props {
  saved: ModelSettings;
  onApplied(session: Session): void;
}

export function ModelSection({ saved, onApplied }: Props) {
  const [source, setSource] = useState(() => sourceOf(saved));
  const [otherUrl, setOtherUrl] = useState(source === "other" ? saved.base_url : (saved.key_url ?? ""));
  const [model, setModel] = useState(saved.model);
  const [key, setKey] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [isApplying, setApplying] = useState(false);

  const baseUrl = source === "ollama" ? OLLAMA_URL : source === "other" ? otherUrl.trim() : "";
  const hasStoredKey = saved.key_url !== null && baseUrl === saved.key_url;
  const lookup = useModels(baseUrl || null, key);
  const codex = useCodex(source === "codex");
  const models =
    source === "codex"
      ? codex.status?.state === "ready"
        ? codex.status.models
        : []
      : lookup.state === "found"
        ? lookup.models
        : [];
  const hasModelField = source === "codex" ? models.length > 0 : source !== "scripted";

  const isReady =
    source === "scripted" ||
    (source === "codex" ? models.includes(model) : baseUrl !== "" && model.trim() !== "");

  const apply = async () => {
    setApplying(true);
    setProblem(null);
    try {
      const session = await applyModel({
        kind: KINDS[source],
        base_url: baseUrl,
        model: model.trim(),
        api_key: key,
      });
      setKey(null);
      onApplied(session);
    } catch (error) {
      setProblem(String(error));
    } finally {
      setApplying(false);
    }
  };

  return (
    <section className="settings-section" aria-labelledby="model-heading">
      <h3 className="settings-heading" id="model-heading">
        模型
      </h3>
      <Segments
        role="radio"
        label="模型來源"
        options={SOURCES}
        value={source}
        onChange={(next) => {
          setSource(next);
          setKey(null);
          setModel(next === sourceOf(saved) ? saved.model : "");
          setProblem(null);
        }}
      />
      <form
        className="settings-form"
        onSubmit={(event) => {
          event.preventDefault();
          void apply();
        }}
      >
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
                onChange={(event) => {
                  setOtherUrl(event.target.value);
                  // A key typed for one address is never offered to the next.
                  setKey(null);
                }}
              />
            </label>
            <label className="field">
              <span className="field-label">API 金鑰</span>
              <input
                className="input data"
                type="password"
                autoComplete="off"
                value={key ?? ""}
                placeholder={hasStoredKey ? "已儲存" : "不需要時留空"}
                onChange={(event) => setKey(event.target.value || null)}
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
        <div className="settings-actions">
          <button
            type="submit"
            className="button button-key"
            disabled={!isReady || isApplying || lookup.state === "looking"}
          >
            {isApplying ? "套用中…" : "套用"}
          </button>
          {problem && (
            <p className="settings-error" role="alert">
              {problem}
            </p>
          )}
        </div>
      </form>
    </section>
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
