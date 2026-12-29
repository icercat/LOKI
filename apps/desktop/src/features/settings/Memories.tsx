import { useCallback, useEffect, useRef, useState } from "react";
import { clock } from "../../lib/format";
import { isDesktop, type DreamSettings, type Session } from "../../lib/platform";
import type { DreamChange } from "../../protocol/DreamChange";
import type { Memory } from "../../protocol/Memory";
import type { ServerMessage } from "../../protocol/ServerMessage";
import { notify, request, useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { ImportMemory, KNOWLEDGE_ERROR, useNoteHost } from "./ImportMemory";
import { serverCall } from "./HostForms";
import { DreamSection } from "./DreamSection";

/** How many changes are shown at first. */
const FEW = 8;

type Known = Extract<ServerMessage, { type: "memory.list" }>["data"];

interface Props {
  dream: DreamSettings;
  onApplied(session: Session): void;
  onMoved?(): void;
}

/** What Loki was told, and what it made of that by itself. */
export function Memories({ dream, onApplied, onMoved }: Props) {
  const [known, setKnown] = useState<Known | null>(null);
  const [isLong, setLong] = useState(false);
  const [moving, setMoving] = useState(false);
  const [result, setResult] = useState("");
  const host = useNoteHost();
  const dreams = useLoki((state) => state.dreams.count);
  const latest = useRef(0);
  const refresh = useCallback(async () => {
    if (!host?.current()) return;
    const revision = ++latest.current;
    const answer = await request({ type: "memory.list" });
    if (revision === latest.current && host.current() && answer.type === "memory.list") {
      setKnown(answer.data);
    }
  }, [host]);
  useEffect(() => {
    setKnown(null);
    setMoving(false);
    setResult("");
    setLong(false);
  }, [host]);
  // Changed by every dream, and by a host that started anew.
  useEffect(() => {
    void refresh().catch(() => undefined);
  }, [refresh, dreams]);

  const act = async (message: Parameters<typeof request>[0], problem: string) => {
    if (!host?.current()) return;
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

  const move = async (id: string) => {
    if (!host?.current() || moving) return;
    setMoving(true);
    setResult("");
    try {
      const { moved } = await serverCall<{ moved: boolean }>("knowledge_move", id);
      if (!host.current()) return;
      if (typeof moved !== "boolean") throw new Error("Unsupported transfer response");
      setResult(moved ? "已將這則個人記憶轉入知識庫。" : "未轉入知識庫，請確認這則個人記憶是否仍可使用。");
      if (moved) onMoved?.();
      await refresh().catch(() => notify("無法重新讀取個人記憶，請重新開啟設定。"));
    } catch {
      if (host.current()) setResult(KNOWLEDGE_ERROR);
    } finally {
      if (host.current()) setMoving(false);
    }
  };

  if (!host || !known || !known.source) return null;
  const conflicts = known.changes.filter(({ kind }) => kind === "conflict");
  const tidied = known.changes.filter(({ kind }) => kind !== "conflict");
  return (
    <>
      <DreamSection saved={dream} canDream={known.can_dream} onApplied={onApplied} />
      {isDesktop && (
        <ImportMemory target="memory" known={known.items.map((item) => item.text)} refresh={refresh} />
      )}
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
      <section className="settings-section" aria-labelledby="memories-heading" data-update-busy={moving}>
        <h3 className="settings-heading" id="memories-heading">
          記住的事
        </h3>
        {result && <p className="setting-note" role="status">{result}</p>}
        {known.items.length === 0 && <p className="setting-note">目前沒有個人記憶</p>}
        {known.items.length > 0 && (
          <Facts items={known.items} changes={tidied} onRemove={remove} onMove={move} busy={moving} />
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
  onMove?(id: string): void;
  busy?: boolean;
}

function Facts({ items, changes, onRemove, onMove, busy }: FactsProps) {
  const [asked, setAsked] = useState<{ id: string; move: boolean } | null>(null);
  const originals = (id: string) =>
    changes.find(({ kind, memory }) => kind === "merged" && memory.id === id)?.others.length ?? 0;
  return (
    <ul className="rows">
      {items.map((item) => (
        <li key={item.id} className="setting-row">
          <div>
            <p className="memory-text">{item.text}</p>
            <p className="setting-note" role={asked?.id === item.id ? "alert" : undefined}>
              {asked?.id === item.id
                ? asked.move ? "轉入知識庫後，這則內容將從個人記憶移除。" +
                    (originals(item.id) ? "合併前的記憶可能會重新出現。" : "")
                  : `合併前的 ${originals(item.id)} 則也會一併刪除，無法復原`
                : clock(item.created_at)}
            </p>
          </div>
          {asked?.id === item.id ? (
            <div className="row-actions">
              <button type="button" className="button button-small" onClick={() => setAsked(null)}>
                取消
              </button>
              <button type="button" className="button button-small" disabled={busy} onClick={() => {
                setAsked(null);
                if (asked.move) onMove?.(item.id);
                else onRemove(item.id);
              }}>
                {asked.move ? "確認轉入" : "刪除"}
              </button>
            </div>
          ) : (
            <div className="row-actions">
              {onMove && <button type="button" className="button button-small" disabled={busy}
                aria-label={`轉入知識庫：${item.text}`} onClick={() => setAsked({ id: item.id, move: true })}>
                轉入知識庫
              </button>}
              <button type="button" className="icon-button" disabled={busy}
                aria-label={`刪除記憶：${item.text}`} title="刪除"
                onClick={() => (originals(item.id) > 0 ? setAsked({ id: item.id, move: false }) : onRemove(item.id))}>
                <Icon name="delete" size={16} />
              </button>
            </div>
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
