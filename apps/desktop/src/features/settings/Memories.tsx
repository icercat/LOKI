import { useCallback, useEffect, useState } from "react";
import { clock } from "../../lib/format";
import type { DreamSettings, Session } from "../../lib/platform";
import type { DreamChange } from "../../protocol/DreamChange";
import type { Memory } from "../../protocol/Memory";
import type { ServerMessage } from "../../protocol/ServerMessage";
import { notify, request, useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { isDesktop } from "../../lib/platform";
import { ImportMemory } from "./ImportMemory";
import { serverCall } from "./HostForms";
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
  const [importing, setImporting] = useState(false);
  const [result, setResult] = useState("");
  const session = useLoki((state) => state.session);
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

  const importGame = async (id: string, name: string) => {
    setImporting(true);
    setResult("");
    try {
      const { added } = await serverCall<{ added: number }>("game_memory", id);
      setResult(added ? `${name}已新增 ${added} 則記憶。` : `${name}的記憶已收錄。`);
    } catch (error) {
      setResult(String(error));
    } finally {
      await refresh().catch(() => undefined);
      setImporting(false);
    }
  };

  if (!known) return null;
  const conflicts = known.changes.filter(({ kind }) => kind === "conflict");
  const tidied = known.changes.filter(({ kind }) => kind !== "conflict");
  return (
    <>
      <DreamSection saved={dream} canDream={known.can_dream} onApplied={onApplied} />
      {isDesktop && known.source && link === "online" && (
        <ImportMemory key={session?.url} known={known.items.map((item) => item.text)} refresh={refresh} />
      )}
      {known.source && (
        <section className="settings-section" aria-labelledby="game-notes">
          <h3 id="game-notes" className="settings-heading">遊戲記憶</h3>
          <p className="setting-note">外觀筆記可單獨匯入。主線含劇透。主機上的裝置共用這些記憶，可在「記住的事」逐則刪除。使用外部嵌入服務時會送出筆記文字。</p>
          <div className="rows">
            {([
              ["hsr-portraits", "星穹鐵道角色外觀", "4.6～4.8 新角與知更鳥・晴歌，共 5 人"],
              ["hsr", "星穹鐵道主線", "4.8，3 則"],
              ["genshin", "原神主線", "7.3，3 則"],
            ] as const).map(([id, name, detail]) => (
              <div key={id} className="setting-row">
                <div>
                  <p className="setting-name">{name}</p>
                  <p className="setting-note">{detail}</p>
                </div>
                <button type="button" className="button button-small" disabled={importing}
                  aria-label={`匯入${name}`} onClick={() => void importGame(id, name)}>匯入記憶</button>
              </div>
            ))}
          </div>
          {result && <p className="setting-note" role="status">{result}</p>}
        </section>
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
