import { modelLabel } from "./useModels";
import { ProbeControls } from "./ProbeControls";
import { EMBEDDING } from "../../lib/models";
import { CopyButton } from "../../ui/CopyButton";
import { HelperInstall } from "./HelperInstall";
import type { MemoryChoice } from "./useMemoryChoice";

const COMMAND = `ollama pull ${EMBEDDING}`;

/** What the chosen way of finding memories needs before it can be used. */
export function MemoryFields({ choice }: { choice: MemoryChoice }) {
  const { finder } = choice;
  if (finder === "off") return <p className="setting-note">Loki 只會記得目前這段對話</p>;
  if (finder === "lexical") {
    return <p className="setting-note">找出用字相近的記憶。說「蝦子」時，想不起「海鮮過敏」</p>;
  }
  if (finder === "built_in") {
    return (
      <HelperInstall job="memory">
        Snowflake Arctic Embed 會依意思找回記憶，在這台電腦上執行，不占顯示記憶體
      </HelperInstall>
    );
  }
  if (finder === "ollama") return <Ollama choice={choice} />;
  return <Other choice={choice} />;
}

function Ollama({ choice }: { choice: MemoryChoice }) {
  const { lookup, models, lookAgain } = choice;
  const again = (
    <button type="button" className="button button-small" onClick={lookAgain}>
      再找一次
    </button>
  );
  if (lookup.state === "failed") {
    return (
      <div className="welcome-again">
        <p className="setting-note">連不到 Ollama，開啟後再找一次</p>
        {again}
      </div>
    );
  }
  if (lookup.state !== "found") return <p className="setting-note">找找 Ollama 裡能用的模型…</p>;
  if (models.length > 0) return <Models choice={choice} />;
  return (
    <div className="token">
      <p className="setting-name">Ollama 裡還沒有能用的模型，先執行這行指令</p>
      <code>{COMMAND}</code>
      <div className="helper-actions">
        <CopyButton label="複製指令" text={COMMAND} />
        {again}
      </div>
    </div>
  );
}

function Other({ choice }: { choice: MemoryChoice }) {
  const { otherUrl, setOtherUrl, apiKey, setApiKey, hasStoredKey, lookup } = choice;
  return (
    <>
      <p className="setting-note">對話內容會傳到你填的網址</p>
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
      <Models choice={choice} />
      {lookup.state === "failed" && <p className="setting-note">讀不到模型清單，可以直接填模型名稱</p>}
    </>
  );
}

function Models({ choice }: { choice: MemoryChoice }) {
  const { models, model, setModel } = choice;
  // One written by hand is not lost when the service does not list it.
  const names = model === "" || models.includes(model) ? models : [model, ...models];
  return (
    <>
    <label className="field">
      <span className="field-label">模型</span>
      {models.length > 0 ? (
        <select className="input" value={model} onChange={(event) => setModel(event.target.value)}>
          {names.map((name) => (
            <option key={name} value={name}>{modelLabel(choice.lookup, name)}</option>
          ))}
        </select>
      ) : (
        <input
          className="input data"
          value={model}
          placeholder={EMBEDDING}
          spellCheck={false}
          onChange={(event) => setModel(event.target.value)}
        />
      )}
      {/nomic/.test(model) && <span className="field-note">中文效果不佳，建議改用 {EMBEDDING}</span>}
    </label>
    <ProbeControls lookup={choice.lookup} model={model} names={models} embedding />
    </>
  );
}
