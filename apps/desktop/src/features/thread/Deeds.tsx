import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { DEED_NOTES, type Deed } from "../../lib/deeds";
import type { TurnView } from "../../protocol/TurnView";
import { isFinished } from "../../state/reduce";
import { Extent } from "../../ui/Diff";
import { Icon } from "../../ui/Icon";
import { around, smoothly } from "../../ui/smoothly";
import { useLetGo } from "./following";
import { useDeeds, useRecalled } from "./useDeeds";

/** The newest ones that stay in sight while it works. */
const IN_SIGHT = 4;
/** Long enough to see that the last one is done. */
const FOLD_AFTER_MS = 600;

/** What Loki did on the way to its answer, a line each. */
export function Deeds({ turn }: { turn: TurnView }) {
  const root = useRef<HTMLDivElement>(null);
  const letGo = useLetGo();
  const isOver = isFinished(turn.status);
  const [isFolded, setFolded] = useState(isOver);
  const [isOpen, setOpen] = useState(false);
  useRecalled(turn);
  const deeds = useDeeds(turn);

  const change = (apply: () => void) => smoothly(around(root.current), () => flushSync(apply));
  useEffect(() => {
    if (!isOver || isFolded) return;
    const timer = setTimeout(() => change(() => setFolded(true)), FOLD_AFTER_MS);
    return () => clearTimeout(timer);
  }, [isOver, isFolded]);

  if (deeds.length === 0) return null;
  // One line more takes no more room than the button would.
  const room = isFolded ? 0 : IN_SIGHT;
  const hidden = deeds.length <= room + 1 ? 0 : deeds.length - room;
  const shown = isOpen ? deeds : deeds.slice(hidden);
  return (
    <div className="deeds" ref={root} role="group" aria-label="做了什麼">
      {hidden > 0 && (
        <button
          type="button"
          className="deeds-toggle"
          aria-expanded={isOpen}
          onClick={() => {
            if (!isOpen) letGo();
            change(() => setOpen(!isOpen));
          }}
        >
          {isFolded ? `做了 ${hidden} 步` : `先前 ${hidden} 步`}
          <Icon name="more" size={14} />
        </button>
      )}
      {shown.length > 0 && (
        <ol aria-live={isOver ? undefined : "polite"}>
          {shown.map((deed) => (
            <Line key={deed.id} deed={deed} />
          ))}
        </ol>
      )}
    </div>
  );
}

function Line({ deed }: { deed: Deed }) {
  const { icon, verb, object, change, state } = deed;
  const note = DEED_NOTES[state];
  const isNow = state === "running";
  return (
    <li className="deed">
      <Icon name={icon} size={16} />
      <span className={isNow ? "deed-words shimmer" : "deed-words"}>
        {verb}
        {object && <> <span className="deed-object">{object}</span></>}
      </span>
      {change && state !== "denied" && <Extent {...change} />}
      {note && <span className={`deed-note is-${state}`}>{note}</span>}
    </li>
  );
}
