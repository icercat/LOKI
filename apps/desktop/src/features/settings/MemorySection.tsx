import { useCallback, useEffect, useState } from "react";
import { clock } from "../../lib/format";
import { applyMemory, type MemorySettings, type Session } from "../../lib/platform";
import type { Memory } from "../../protocol/Memory";
import { notify, request } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { useApply } from "./useApply";
import { OLLAMA_URL, useModels } from "./useModels";

const KINDS: readonly { value: MemorySettings["kind"]; label: string }[] = [
  { value: "lexical", label: "比對字詞" },
  { value: "openai_compatible", label: "比對語意" },
  { value: "off", label: "關閉" },
];
const SUGGESTED = "snowflake-arctic-embed2";

interface Props {
  saved: MemorySettings;
  /** Needs a running host. */
  canManage: boolean;
  onApplied(session: Session): void;
}

export function MemorySection({ saved, canManage, onApplied }: Props) {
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
      {canManage && <Memories />}
    </>
  );
}

function Memories() {
  const [items, setItems] = useState<readonly Memory[] | null>(null);
  const refresh = useCallback(async () => {
    const answer = await request({ type: "memory.list" });
    if (answer.type === "memory.list") setItems(answer.data.items);
  }, []);
  useEffect(() => void refresh().catch(() => undefined), [refresh]);

  const remove = async (id: string) => {
    try {
      await request({ type: "memory.remove", data: { id } });
      await refresh();
    } catch {
      notify("無法刪除這則記憶");
    }
  };

  if (!items) return null;
  return (
    <section className="settings-section" aria-labelledby="memories-heading">
      <h3 className="settings-heading" id="memories-heading">
        記住的事
      </h3>
      {items.length === 0 && <p className="setting-note">目前沒有記憶</p>}
      {items.length > 0 && (
        <ul className="rows">
          {items.map((item) => (
            <li key={item.id} className="setting-row">
              <div>
                <p className="memory-text">{item.text}</p>
                <p className="setting-note">{clock(item.created_at)}</p>
              </div>
              <button
                type="button"
                className="icon-button"
                aria-label={`刪除記憶：${item.text}`}
                title="刪除"
                onClick={() => void remove(item.id)}
              >
                <Icon name="delete" size={16} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
