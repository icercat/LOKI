import { useState } from "react";
import { applyMemory, type MemorySettings, type Session, type Settings } from "../../lib/platform";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { Memories } from "./Memories";
import { useApply } from "./useApply";
import { OLLAMA_URL, useModels } from "./useModels";

const KINDS: readonly { value: MemorySettings["kind"]; label: string }[] = [
  { value: "lexical", label: "比對字詞" },
  { value: "openai_compatible", label: "比對語意" },
  { value: "off", label: "關閉" },
];
const SUGGESTED = "snowflake-arctic-embed2";

interface Props {
  values: Settings;
  /** Needs a running host. */
  canManage: boolean;
  onApplied(session: Session): void;
}

export function MemorySection({ values, canManage, onApplied }: Props) {
  const saved = values.memory;
  const [kind, setKind] = useState(saved.kind);
  const [url, setUrl] = useState(saved.base_url || OLLAMA_URL);
  const [model, setModel] = useState(saved.model || SUGGESTED);
  const { apply, isApplying, problem } = useApply(onApplied);
  const lookup = useModels(kind === "openai_compatible" ? url.trim() : null, null);
  const isService = kind === "openai_compatible";

  return (
    <>
      <section className="settings-section" aria-labelledby="recall-heading">
        <h3 className="settings-heading" id="recall-heading">
          搜尋方式
        </h3>
        <Segments role="radio" label="搜尋方式" options={KINDS} value={kind} onChange={(next: MemorySettings["kind"]) => setKind(next)} />
        <form
          className="settings-form"
          onSubmit={(event) => {
            event.preventDefault();
            const service = isService
              ? { base_url: url.trim(), model: model.trim() }
              : { base_url: "", model: "" };
            void apply(() => applyMemory({ kind, ...service }));
          }}
        >
          {isService && (
            <>
              <label className="field">
                <span className="field-label">向量模型網址</span>
                <input
                  className="input data"
                  value={url}
                  spellCheck={false}
                  onChange={(event) => setUrl(event.target.value)}
                />
              </label>
              <label className="field">
                <span className="field-label">向量模型</span>
                <input
                  className="input data"
                  value={model}
                  list="embedding-models"
                  spellCheck={false}
                  onChange={(event) => setModel(event.target.value)}
                />
                <datalist id="embedding-models">
                  {lookup.state === "found" &&
                    lookup.models.map((name) => <option key={name} value={name} />)}
                </datalist>
                <span className="field-note">
                  {lookup.state === "failed"
                    ? "連不到這個服務"
                    : /nomic/.test(model)
                      ? `中文效果不佳，建議使用 ${SUGGESTED}`
                      : null}
                </span>
              </label>
            </>
          )}
          <ApplyRow
            isReady={!isService || (url.trim() !== "" && model.trim() !== "")}
            isApplying={isApplying}
            problem={problem}
          />
        </form>
      </section>
      {canManage && <Memories dream={values.dream} onApplied={onApplied} />}
    </>
  );
}
