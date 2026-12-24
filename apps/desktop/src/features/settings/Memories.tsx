import { useCallback, useEffect, useState } from "react";
import { clock } from "../../lib/format";
import type { DreamSettings, Session } from "../../lib/platform";
import type { DreamChange } from "../../protocol/DreamChange";
import type { Memory } from "../../protocol/Memory";
import type { ServerMessage } from "../../protocol/ServerMessage";
import { notify, request, useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { DreamSection } from "./DreamSection";

/** How many changes are shown at first. */
const FEW = 8;

type Known = Extract<ServerMessage, { type: "memory.list" }>["data"];

interface Props {
  dream: DreamSettings;
  onApplied(session: Session): void;
}

/** What Loki was told, and what it made of that by itself. */
export function Memories({ dream, onApplied }: Props) {
  const [known, setKnown] = useState<Known | null>(null);
  const [isLong, setLong] = useState(false);
  const dreams = useLoki((state) => state.dreams.count);
  const link = useLoki((state) => state.link);
  const refresh = useCallback(async () => {
    const answer = await request({ type: "memory.list" });
    if (answer.type === "memory.list") setKnown(answer.data);
  }, []);
  // Changed by every dream, and by a host that started anew.
  useEffect(() => {
    if (link === "online") void refresh().catch(() => undefined);
  }, [refresh, dreams, link]);

  const act = async (message: Parameters<typeof request>[0], problem: string) => {
    try {
      await request(message);
    } catch {
      notify(problem);
    }
    await refresh().catch(() => undefined);
  };
  const remove = (id: string) => act({ type: "memory.remove", data: { id } }, "無法刪除這則記憶");
  const undo = (id: string) =>
    act({ type: "dream.undo", data: { change_id: id } }, "這項更改已經無法復原");

  if (!known) return null;
  const conflicts = known.changes.filter(({ kind }) => kind === "conflict");
  const tidied = known.changes.filter(({ kind }) => kind !== "conflict");
  return (
    <>
      <DreamSection saved={dream} canDream={known.can_dream} onApplied={onApplied} />
      {conflicts.length > 0 && (
        <section className="settings-section" aria-labelledby="conflicts-heading">
          <h3 className="settings-heading" id="conflicts-heading">
            互相矛盾
          </h3>
          {conflicts.map((change) => (
            <Conflict
              key={change.id}
              change={change}
              changes={tidied}
              onRemove={remove}
              onKeep={undo}
            />
          ))}
        </section>
      )}
      {tidied.length > 0 && (
        <section className="settings-section" aria-labelledby="tidied-heading">
          <h3 className="settings-heading" id="tidied-heading">
            做夢時整理的
          </h3>
          <ul className="rows">
            {tidied.slice(0, isLong ? undefined : FEW).map((change) => (
              <li key={change.id} className="setting-row">
                <div>
                  <p className="memory-text">{change.memory.text}</p>
                  <p className="setting-note">{origin(change)}</p>
                </div>
                <button
                  type="button"
                  className="button button-small"
                  aria-label={`復原：${change.memory.text}`}
                  onClick={() => void undo(change.id)}
                >
                  復原
                </button>
              </li>
            ))}
          </ul>
          {!isLong && tidied.length > FEW && (
            <button type="button" className="button button-small" onClick={() => setLong(true)}>
              顯示較早的 {tidied.length - FEW} 項
            </button>
          )}
        </section>
      )}
      <section className="settings-section" aria-labelledby="memories-heading">
        <h3 className="settings-heading" id="memories-heading">
          記住的事
        </h3>
        {known.items.length === 0 && <p className="setting-note">目前沒有記憶</p>}
        {known.items.length > 0 && (
          <Facts items={known.items} changes={tidied} onRemove={remove} />
        )}
      </section>
    </>
  );
}

const origin = ({ kind, others, because }: DreamChange) =>
  kind === "merged"
    ? `合併自${others.map(({ text }) => `「${text}」`).join("")}`
    : `因為你說過「${because}」`;

interface FactsProps {
  items: readonly Memory[];
  /** What dreams did, to know which of the items stand for others. */
  changes: readonly DreamChange[];
  onRemove(id: string): void;
}

function Facts({ items, changes, onRemove }: FactsProps) {
  const [asked, setAsked] = useState<string | null>(null);
  const originals = (id: string) =>
    changes.find(({ kind, memory }) => kind === "merged" && memory.id === id)?.others.length ?? 0;
  return (
    <ul className="rows">
      {items.map((item) => (
        <li key={item.id} className="setting-row">
          <div>
            <p className="memory-text">{item.text}</p>
            <p className="setting-note" role={asked === item.id ? "alert" : undefined}>
              {asked === item.id
                ? `合併前的 ${originals(item.id)} 則也會一併刪除，無法復原`
                : clock(item.created_at)}
            </p>
          </div>
          {asked === item.id ? (
            <div className="row-actions">
              <button type="button" className="button button-small" onClick={() => setAsked(null)}>
                取消
              </button>
              <button type="button" className="button button-small" onClick={() => onRemove(item.id)}>
                刪除
              </button>
            </div>
          ) : (
            <button
              type="button"
              className="icon-button"
              aria-label={`刪除記憶：${item.text}`}
              title="刪除"
              onClick={() => (originals(item.id) > 0 ? setAsked(item.id) : onRemove(item.id))}
            >
              <Icon name="delete" size={16} />
            </button>
          )}
        </li>
      ))}
    </ul>
  );
}

interface ConflictProps {
  change: DreamChange;
  changes: readonly DreamChange[];
  onRemove(id: string): void;
  onKeep(id: string): void;
}

function Conflict({ change, changes, onRemove, onKeep }: ConflictProps) {
  return (
    <div className="conflict" role="group" aria-label={change.because || "互相矛盾的記憶"}>
      <Facts items={[change.memory, ...change.others]} changes={changes} onRemove={onRemove} />
      <div className="conflict-foot">
        <p className="setting-note">{change.because || "刪除不對的那一則"}</p>
        <button type="button" className="button button-small" onClick={() => onKeep(change.id)}>
          都保留
        </button>
      </div>
    </div>
  );
}
