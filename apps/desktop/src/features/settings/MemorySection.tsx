import type { Session, Settings } from "../../lib/platform";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { Memories } from "./Memories";
import { MemoryFields } from "./MemoryFields";
import { type Finder, useMemoryChoice } from "./useMemoryChoice";

const FINDERS: readonly { value: Finder; label: string }[] = [
  { value: "off", label: "關閉" },
  { value: "lexical", label: "比對字詞" },
  { value: "built_in", label: "內建" },
  { value: "ollama", label: "Ollama" },
  { value: "other", label: "其他服務" },
];

interface Props {
  values: Settings;
  /** Needs a running host. */
  canManage: boolean;
  onApplied(session: Session): void;
}

export function MemorySection({ values, canManage, onApplied }: Props) {
  const choice = useMemoryChoice(values.memory, onApplied);
  const { finder, isReady, isSaved, isApplying, problem } = choice;
  // The download takes itself into use when it is done.
  const hasApply = finder !== "built_in" || (isReady && !isSaved);

  return (
    <>
      <section className="settings-section" aria-labelledby="recall-heading">
        <h3 className="settings-heading" id="recall-heading">
          想起以前的事
        </h3>
        <Segments role="radio" label="想起以前的事" options={FINDERS} value={finder} onChange={choice.choose} />
        <form
          className="settings-form"
          onSubmit={(event) => {
            event.preventDefault();
            void choice.apply();
          }}
        >
          <MemoryFields choice={choice} />
          {hasApply && <ApplyRow isReady={isReady} isApplying={isApplying} problem={problem} />}
        </form>
      </section>
      {canManage && <Memories dream={values.dream} onApplied={onApplied} />}
    </>
  );
}
