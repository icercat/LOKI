import { useEffect, useRef, useState } from "react";
import {
  applyModel,
  listModels,
  type ModelSettings,
  type Session,
} from "../../lib/platform";
import { Segments } from "../../ui/Segments";

type Source = "scripted" | "ollama" | "other";

const OLLAMA_URL = "http://127.0.0.1:11434/v1";
const LOOKUP_DELAY_MS = 500;

const SOURCES: readonly { value: Source; label: string }[] = [
  { value: "scripted", label: "模擬" },
  { value: "ollama", label: "Ollama" },
  { value: "other", label: "其他服務" },
];

const sourceOf = ({ kind, base_url }: ModelSettings): Source =>
  kind === "scripted" ? "scripted" : base_url === OLLAMA_URL ? "ollama" : "other";

type Lookup = { state: "idle" | "looking" | "failed" } | { state: "found"; models: string[] };

/** Asks a service for its models; only the latest question's answer counts. */
function useModels(baseUrl: string | null, apiKey: string | null): Lookup {
  const [lookup, setLookup] = useState<Lookup>({ state: "idle" });
  const latest = useRef(0);
  useEffect(() => {
    latest.current += 1;
    const mine = latest.current;
    if (!baseUrl || !/^https?:\/\/.+/.test(baseUrl)) {
      setLookup({ state: "idle" });
      return;
    }
    setLookup({ state: "looking" });
    const finish = (next: Lookup) => {
      if (latest.current === mine) setLookup(next);
    };
    const timer = setTimeout(() => {
      listModels(baseUrl, apiKey).then(
        (models) => finish({ state: "found", models }),
        () => finish({ state: "failed" }),
      );
    }, LOOKUP_DELAY_MS);
    return () => clearTimeout(timer);
  }, [baseUrl, apiKey]);
  return lookup;
}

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

  const baseUrl = source === "ollama" ? OLLAMA_URL : otherUrl.trim();
  const hasStoredKey = saved.key_url !== null && baseUrl === saved.key_url;
  const lookup = useModels(source === "scripted" ? null : baseUrl, key);
  const models = lookup.state === "found" ? lookup.models : [];

  const isReady = source === "scripted" || (baseUrl !== "" && model.trim() !== "");

  const apply = async () => {
    setApplying(true);
    setProblem(null);
    try {
      const session = await applyModel({
        kind: source === "scripted" ? "scripted" : "openai_compatible",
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
        {source !== "scripted" && (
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
