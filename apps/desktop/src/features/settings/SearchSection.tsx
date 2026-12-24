import { useHostForms } from "./HostForms";
import { type ReactNode, useState } from "react";
import { type SearchSettings, type Session } from "../../lib/platform";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { useApply } from "./useApply";

type Kind = SearchSettings["kind"];

const KINDS: readonly { value: Kind; label: string }[] = [
  { value: "off", label: "關閉" },
  { value: "exa", label: "內建" },
  { value: "searxng", label: "SearXNG" },
  { value: "brave", label: "Brave" },
  { value: "tavily", label: "Tavily" },
];
/** Services that take a key, and where to get one. */
const KEYED: Partial<Record<Kind, { name: string; page: string; isOptional?: boolean }>> = {
  exa: { name: "Exa", page: "https://dashboard.exa.ai/api-keys", isOptional: true },
  brave: { name: "Brave", page: "https://brave.com/search/api/" },
  tavily: { name: "Tavily", page: "https://app.tavily.com" },
};
/** Who gets to see what is searched for. */
const NOTES: Record<Kind, string> = {
  off: "Loki 不會搜尋網路",
  exa: "免費，不填金鑰也能用，但短時間內搜尋太多次會暫停。搜尋的文字會傳給 Exa",
  searxng: "搜尋的文字會傳到你填的網址",
  brave: "搜尋的文字會傳給 Brave",
  tavily: "搜尋的文字會傳給 Tavily",
};

interface Props {
  saved: SearchSettings;
  onApplied(session: Session): void;
}

export function SearchSection({ saved, onApplied }: Props) {
  const { applySearch } = useHostForms();
  const [kind, setKind] = useState(saved.kind);
  const [url, setUrl] = useState(saved.base_url);
  const [key, setKey] = useState("");
  const { apply, isApplying, problem, forget } = useApply(onApplied);
  const keyed = KEYED[kind];
  // The stored key belongs to the service it was entered for.
  const hasKey = saved.has_key && saved.kind === kind;

  const choose = (next: Kind) => {
    setKind(next);
    setKey("");
    forget();
  };
  const isReady =
    kind === "searxng"
      ? /^https?:\/\/.+/.test(url.trim())
      : !keyed || keyed.isOptional || hasKey || key.trim() !== "";
  const save = () =>
    applySearch({
      kind,
      base_url: kind === "searxng" ? url.trim() : "",
      api_key: (keyed && key.trim()) || null,
    });

  return (
    <section className="settings-section" aria-labelledby="search-heading">
      <h3 className="settings-heading" id="search-heading">
        搜尋網路
      </h3>
      <Segments role="radio" label="搜尋服務" options={KINDS} value={kind} onChange={choose} />
      <form
        className="settings-form"
        onSubmit={(event) => {
          event.preventDefault();
          void apply(save);
        }}
      >
        <p className="setting-note">{NOTES[kind]}</p>
        {kind === "searxng" && (
          <Field label="網址" note="在 SearXNG 的設定檔把 json 加入 search.formats，Loki 才讀得到結果">
            <input
              className="input data"
              value={url}
              placeholder="http://127.0.0.1:8080"
              spellCheck={false}
              onChange={(event) => setUrl(event.target.value)}
            />
          </Field>
        )}
        {keyed && (
          <Field
            label="API 金鑰"
            note={
              <a href={keyed.page} target="_blank" rel="noreferrer">
                到 {keyed.name} 申請金鑰
              </a>
            }
          >
            <input
              className="input data"
              type="password"
              autoComplete="off"
              value={key}
              placeholder={hasKey ? "已儲存" : keyed.isOptional ? "可以不填" : ""}
              onChange={(event) => setKey(event.target.value)}
            />
          </Field>
        )}
        <ApplyRow isReady={isReady} isApplying={isApplying} problem={problem} />
      </form>
    </section>
  );
}

function Field(props: { label: string; note: ReactNode; children: ReactNode }) {
  return (
    <div className="field">
      <label className="field">
        <span className="field-label">{props.label}</span>
        {props.children}
      </label>
      <span className="field-note">{props.note}</span>
    </div>
  );
}
