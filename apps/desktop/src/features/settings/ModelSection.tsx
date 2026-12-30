import type { ModelSettings, Session } from "../../lib/platform";
import { Segments } from "../../ui/Segments";
import { ModelFields } from "./ModelFields";
import { TokenFields, useTokenLimits } from "./TokenFields";
import { type Source, useModelChoice } from "./useModelChoice";

const SOURCES: readonly { value: Source; label: string }[] = [
  { value: "scripted", label: "模擬" },
  { value: "codex", label: "ChatGPT" },
  { value: "ollama", label: "Ollama" },
  { value: "other", label: "其他服務" },
];

interface Props {
  saved: ModelSettings;
  onApplied(session: Session): void;
}

export function ModelSection({ saved, onApplied }: Props) {
  const choice = useModelChoice(saved, onApplied);
  const { source, isReady, isApplying, problem, lookup } = choice;
  const budget = useTokenLimits(saved, choice);
  const disabled = !isReady || isApplying || lookup.state === "looking" || !!budget?.problem;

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
        onChange={choice.choose}
      />
      <form
        className="settings-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (!disabled) void choice.apply(budget?.change);
        }}
      >
        <ModelFields choice={choice} />
        {source !== "scripted" && <TokenFields budget={budget} choice={choice} />}
        <div className="settings-actions">
          <button
            type="submit"
            className="button button-key"
            disabled={disabled}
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
