import { useHostForms } from "./HostForms";
import { useEffect, useRef, useState } from "react";
import { dreamWords } from "../../lib/explain";
import { RequestError } from "../../lib/socket";
import { type DreamSettings, type Session, } from "../../lib/platform";
import { notify, request, useLoki } from "../../state/store";

interface Props {
  saved: DreamSettings;
  /** Whether the host has a model that can do it. */
  canDream: boolean;
  onApplied(session: Session): void;
}

export function DreamSection({ saved, canDream, onApplied }: Props) {
  const { setDreaming } = useHostForms();
  const [isBusy, setBusy] = useState(false);
  const { isDreaming, outcome, dream } = useDream();

  const toggle = async () => {
    setBusy(true);
    try {
      onApplied(await setDreaming(!saved.enabled));
    } catch (error) {
      notify(String(error));
    }
    setBusy(false);
  };

  return (
    <section className="settings-section" aria-labelledby="dream-heading">
      <div className="settings-headline">
        <h3 className="settings-heading" id="dream-heading">
          做夢
        </h3>
        {saved.enabled && canDream && (
          <button
            type="button"
            className="button button-small"
            disabled={isDreaming}
            onClick={() => void dream()}
          >
            {isDreaming ? "整理中" : "現在整理"}
          </button>
        )}
      </div>
      <div className="rows">
        <div className="setting-row">
          <div>
            <p className="setting-name" id="dream-enabled">
              沒人說話時整理記憶
            </p>
            <p className="setting-note">
              安靜 {saved.idle_minutes} 分鐘後重讀當天的對話，一天一次，你一開口就停
            </p>
          </div>
          <button
            type="button"
            className="switch"
            role="switch"
            aria-checked={saved.enabled}
            aria-labelledby="dream-enabled"
            disabled={isBusy}
            onClick={() => void toggle()}
          />
        </div>
      </div>
      {saved.enabled && !canDream && (
        <p className="setting-note">需要先連接模型，並開啟記憶</p>
      )}
      {outcome && (
        <p className="setting-note" role="status">
          {outcome}
        </p>
      )}
    </section>
  );
}

/** The host only says that it began; how it went is news for everybody. */
function useDream() {
  const { count, report } = useLoki((state) => state.dreams);
  const link = useLoki((state) => state.link);
  const [isDreaming, setDreamingNow] = useState(false);
  const [outcome, setOutcome] = useState<string | null>(null);
  const seen = useRef(count);

  useEffect(() => {
    if (seen.current === count) return;
    seen.current = count;
    setDreamingNow(false);
    setOutcome(report ? (dreamWords(report) ?? "沒有需要整理的") : "這次沒有整理完，稍後再試");
  }, [count, report]);

  // A host that went away takes its dream with it.
  useEffect(() => {
    if (link !== "online") setDreamingNow(false);
  }, [link]);

  const dream = async () => {
    setOutcome(null);
    setDreamingNow(true);
    try {
      await request({ type: "dream.start" });
    } catch (error) {
      setDreamingNow(false);
      setOutcome(error instanceof RequestError && error.code === "busy" ? error.message : "現在無法整理，稍後再試");
    }
  };
  return { isDreaming, outcome, dream };
}
