import type { ModelSettings } from "../../lib/platform";
import { isEmbedding } from "../../lib/models";
import { useCodex } from "./useCodex";
import { offeredBy, sourceOf } from "./useModelChoice";
import { modelLabel, useModels } from "./useModels";

interface Props {
  chat: ModelSettings;
  reviewer: string;
  isDisabled: boolean;
  onEdit(name: string): void;
  onSave(name: string): void;
}

/** Another model of the chat model's service, or the chat model itself. */
export function ReviewerField({ chat, reviewer, isDisabled, onEdit, onSave }: Props) {
  const source = sourceOf(chat);
  const isCodex = chat.kind === "codex";
  const lookup = useModels(
    isCodex ? null : chat.base_url,
    null,
    0,
    chat.kind === "anthropic_compatible" ? chat.kind : "openai_compatible",
  );
  const codex = useCodex(isCodex);
  const models = offeredBy(source, codex, lookup).filter((name) => !isEmbedding(name));
  const isLooking = isCodex
    ? codex.status === null && codex.problem === null
    : lookup.state === "idle" || lookup.state === "looking";
  const hasNoList = !isLooking && models.length === 0;
  // The one in use is not lost when the service does not list it.
  const names = reviewer === "" || models.includes(reviewer) ? models : [reviewer, ...models];
  const loadsAnother = source === "ollama" && reviewer !== "" && reviewer !== chat.model;

  return (
    <label className="field">
      <span className="field-label">負責審查的模型</span>
      {hasNoList ? (
        <input
          className="input data"
          value={reviewer}
          placeholder={chat.model}
          spellCheck={false}
          disabled={isDisabled}
          onChange={(event) => onEdit(event.target.value)}
          onBlur={() => onSave(reviewer)}
        />
      ) : (
        <select
          className="input"
          value={reviewer}
          disabled={isDisabled}
          onChange={(event) => onSave(event.target.value)}
        >
          <option value="">與聊天模型相同（{modelLabel(lookup, chat.model)}）</option>
          {names.map((name) => (
            <option key={name} value={name}>{modelLabel(lookup, name)}</option>
          ))}
        </select>
      )}
      {isLooking && <span className="field-note">讀取模型清單…</span>}
      {hasNoList && <span className="field-note">讀不到模型清單，可以直接填模型名稱</span>}
      {loadsAnother && (
        <span className="field-note">審查時會另外載入這個模型，占用更多顯示記憶體</span>
      )}
    </label>
  );
}
