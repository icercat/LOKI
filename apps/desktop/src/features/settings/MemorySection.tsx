import { useState } from "react";
import type { Session, Settings } from "../../lib/platform";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { KnowledgeSection } from "./KnowledgeSection";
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
  const [knowledgeRevision, setKnowledgeRevision] = useState(0);
  const choice = useMemoryChoice(values.memory, onApplied);
  const { finder, isReady, isSaved, isApplying, problem } = choice;
  // The download takes itself into use when it is done.
  const hasApply = finder !== "built_in" || (isReady && !isSaved);

  return (
    <>
      <section className="settings-section" aria-labelledby="recall-heading">
        <div className="settings-headline">
          <h3 className="settings-heading" id="recall-heading">個人記憶</h3>
          {canManage && <button type="button" className="button button-small"
            onClick={() => document.getElementById("knowledge-heading")?.focus()}>前往知識庫</button>}
        </div>
        <Segments role="radio" label="想起以前的事" options={FINDERS} value={finder} onChange={choice.choose} />
        <form
          className="settings-form"
          onSubmit={(event) => {
            event.preventDefault();
            void choice.apply();
          }}
        >
          {finder === "off"
            ? <p className="setting-note">關閉個人記憶後，仍可查詢和管理知識庫。</p>
            : <MemoryFields choice={choice} />}
          {hasApply && <ApplyRow isReady={isReady} isApplying={isApplying} problem={problem} />}
        </form>
      </section>
      {canManage && (
        <>
          <Memories dream={values.dream} onApplied={onApplied}
            onMoved={() => setKnowledgeRevision(value => value + 1)} />
          <KnowledgeSection revision={knowledgeRevision} />
        </>
      )}
    </>
  );
}
