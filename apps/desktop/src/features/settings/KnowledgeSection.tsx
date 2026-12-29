import { useEffect, useState } from "react";
import { clock } from "../../lib/format";
import { isDesktop } from "../../lib/platform";
import { Icon } from "../../ui/Icon";
import { serverCall } from "./HostForms";
import { ImportMemory, importNotes, KNOWLEDGE_ERROR, useNoteHost } from "./ImportMemory";
import "./knowledge.css";

const PAGE_SIZE = 50;
const GAMES = [
  ["hsr", "星穹鐵道主線", "主線劇情摘要，含劇透"],
  ["hsr-portraits", "星穹鐵道角色外觀", "角色造型與辨識特徵"],
  ["hsr-draws", "星穹鐵道抽卡筆記", "躍遷畫面與結果判讀"],
  ["genshin", "原神主線", "主線劇情摘要，含劇透"],
  ["genshin-draws", "原神抽卡筆記", "祈願畫面與結果判讀"],
] as const;
type Entry = { id: string; text: string; source: string; created_at: number };
type Page = { items: Entry[]; total: number };
type Host = NonNullable<ReturnType<typeof useNoteHost>>;

function sourceOf(source: string) {
  if (source === "manual") return "手動新增或匯入";
  if (source === "memory") return "個人記憶轉入";
  return GAMES.find(([id]) => id === source)?.[1] ?? (source || "來源不明");
}

export function KnowledgeSection({ revision = 0 }: { revision?: number }) {
  const host = useNoteHost();
  // Reset drafts, search and confirmations even for a new pairing at the same URL.
  const [scope, setScope] = useState({ host, key: 0 });
  if (scope.host !== host) setScope({ host, key: scope.key + 1 });
  return (
    <section className="settings-section knowledge" aria-labelledby="knowledge-heading">
      <h3 className="settings-heading" id="knowledge-heading" tabIndex={-1}>知識庫</h3>
      {host ? <Library key={scope.key} host={host} revision={revision} /> : (
        <p className="setting-note">請連上主機，並在主機或已取得管理權限的裝置上管理知識庫。</p>
      )}
    </section>
  );
}

function Library({ host, revision }: { host: Host; revision: number }) {
  const [search, setSearch] = useState("");
  const [page, setPage] = useState({ query: "", offset: 0 });
  const [list, setList] = useState<Page | null>(null);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ area: "add" | "game" | "remove"; message: string } | null>(null);
  const text = draft.trim();
  const length = Array.from(text).length;
  const invalid = length > 500 || text.includes("\0");
  const invalidSearch = Array.from(search.trim()).length > 500 || search.includes("\0");
  const refresh = async () => setPage(current => ({ ...current }));

  useEffect(() => {
    if (!host.current()) return;
    let active = true;
    setLoading(true);
    setFailed(false);
    void serverCall<Page>("knowledge_list", page).then(result => {
      if (!active || !host.current()) return;
      if (!Array.isArray(result?.items) || !Number.isSafeInteger(result.total) || result.total < 0 ||
          result.items.length > PAGE_SIZE || !result.items.every(item =>
            typeof item?.id === "string" && typeof item.text === "string" &&
            typeof item.source === "string" && Number.isFinite(item.created_at))) {
        throw new Error("Unsupported knowledge list");
      }
      // The last item on a page may have been removed by another device.
      if (page.offset && page.offset >= result.total) {
        const last = Math.max(0, Math.ceil(result.total / PAGE_SIZE) - 1);
        setPage({ query: page.query, offset: last * PAGE_SIZE });
        return;
      }
      setList(result);
      setLoading(false);
    }).catch(() => {
      if (!active || !host.current()) return;
      setLoading(false);
      setFailed(true);
    });
    return () => { active = false; };
  }, [host, page, revision]);

  const change = async (area: "add" | "game" | "remove", action: () => Promise<string>) => {
    if (!host.current() || busy || !list || failed) return;
    setBusy(true);
    setNotice(null);
    try {
      const message = await action();
      if (!host.current()) return;
      if (area === "add") setDraft("");
      setNotice({ area, message });
      await refresh();
    } catch {
      if (host.current()) setNotice({ area, message: KNOWLEDGE_ERROR });
    } finally {
      if (host.current()) setBusy(false);
    }
  };
  const add = () => {
    if (!text || invalid) return;
    return change("add", async () => {
      const { added } = await importNotes("knowledge_import", [text]);
      return added ? "已新增 1 則知識。" : "知識庫已有相同內容，已略過。";
    });
  };
  const game = (id: string, name: string) => change("game", async () => {
    const { added, skipped } = await importNotes("game_knowledge", id);
    return `${name}已新增 ${added} 則知識，略過 ${skipped} 則重複內容。`;
  });
  const remove = (id: string) => change("remove", async () => {
    const { removed } = await serverCall<{ removed: boolean }>("knowledge_remove", id);
    if (typeof removed !== "boolean") throw new Error("Unsupported removal response");
    return removed ? "已刪除這則知識。" : "這則知識已不存在。";
  });
  const go = (query: string, offset = 0) => {
    setNotice(null);
    setPage({ query, offset });
  };
  const disabled = busy || !list || failed;
  return (
    <div data-update-busy={busy} data-update-dirty={!!draft}>
      <p className="setting-note">知識保存在「{host.name}」，與個人記憶分開管理。關閉個人記憶後仍可使用。</p>
      {failed && (
        <div className="settings-actions knowledge-feedback">
          <p role="alert" className="settings-error">{KNOWLEDGE_ERROR}</p>
          <button type="button" className="button button-small" onClick={() => void refresh()}>重新讀取知識庫</button>
        </div>
      )}
      {loading && !list && <p role="status" className="setting-note">正在讀取知識庫…</p>}
      {list && (
        <>
          <form className="settings-form knowledge-add" onSubmit={event => { event.preventDefault(); void add(); }}>
            <label className="field">
              <span className="field-label">新增知識</span>
              <textarea className="input" rows={3} value={draft} disabled={busy}
                placeholder="輸入一則要保留的參考資料" onChange={event => setDraft(event.target.value)} />
            </label>
            <div className="settings-actions">
              <span className={invalid ? "settings-error" : "setting-note"}>{length} / 500 字</span>
              <button className="button button-key" disabled={disabled || !text || invalid}>新增到知識庫</button>
            </div>
            {invalid && <p role="alert" className="settings-error">每則知識最多 500 字，請分段或移除空字元。</p>}
            {notice?.area === "add" && <p className="setting-note" role="status">{notice.message}</p>}
          </form>
          {isDesktop && <ImportMemory target="knowledge" refresh={refresh} />}
          <section className="settings-section" aria-labelledby="game-notes">
            <h4 id="game-notes" className="settings-heading">遊戲知識</h4>
            <p className="setting-note">首次使用新版時，主機會預先安裝內建遊戲筆記。主線含劇透，刪除後可分組重新匯入。</p>
            <div className="rows">
              {GAMES.map(([id, name, detail]) => (
                <div key={id} className="setting-row">
                  <div><p className="setting-name">{name}</p><p className="setting-note">{detail}</p></div>
                  <button type="button" className="button button-small" disabled={disabled}
                    aria-label={`匯入${name}`} onClick={() => void game(id, name)}>匯入知識</button>
                </div>
              ))}
            </div>
            {notice?.area === "game" && <p className="setting-note" role="status">{notice.message}</p>}
          </section>
          <section className="settings-section" aria-labelledby="knowledge-list">
            <h4 id="knowledge-list" className="settings-heading">管理知識</h4>
            <form className="knowledge-search" onSubmit={event => {
              event.preventDefault();
              if (!invalidSearch && !busy) go(search.trim());
            }}>
              <input type="search" className="input" aria-label="搜尋知識庫" placeholder="輸入關鍵字"
                value={search} onChange={event => setSearch(event.target.value)} />
              <button className="button" disabled={invalidSearch || busy}>搜尋</button>
              {(page.query || search) && <button type="button" className="button" disabled={busy}
                onClick={() => { setSearch(""); go(""); }}>清除搜尋</button>}
            </form>
            {invalidSearch && <p role="alert" className="settings-error">搜尋字詞不可含空字元或超過 500 字。</p>}
            {notice?.area === "remove" && <p className="setting-note" role="status">{notice.message}</p>}
            {loading ? <p role="status" className="setting-note">正在搜尋…</p> : !failed && (
              <Entries list={list} page={page} go={go} busy={busy} remove={remove} />
            )}
          </section>
        </>
      )}
    </div>
  );
}

function Entries({ list, page, go, busy, remove }: {
  list: Page;
  page: { query: string; offset: number };
  go(query: string, offset: number): void;
  busy: boolean;
  remove(id: string): void;
}) {
  const [asked, ask] = useState<string | null>(null);
  const { items, total } = list;
  const { query, offset } = page;
  if (!total) return <p className="setting-note" role="status">{query ? "找不到相符的知識。" : "知識庫目前沒有資料。"}</p>;
  return (
    <>
      <div className="knowledge-pages">
        <span className="setting-note" role="status">{offset + 1}–{offset + items.length}，共 {total} 則</span>
        {total > PAGE_SIZE && <div className="row-actions">
          <button type="button" className="button button-small" disabled={busy || !offset}
            onClick={() => go(query, offset - PAGE_SIZE)}>上一頁</button>
          <button type="button" className="button button-small" disabled={busy || offset + PAGE_SIZE >= total}
            onClick={() => go(query, offset + PAGE_SIZE)}>下一頁</button>
        </div>}
      </div>
      <ul className="rows knowledge-entries" aria-label="知識清單">
        {items.map(item => (
          <li className="setting-row" key={item.id}>
            <div>
              <p className="memory-text">{item.text}</p>
              <p className="setting-note">{sourceOf(item.source)} · {clock(item.created_at)}</p>
            </div>
            {asked === item.id ? (
              <div className="row-actions">
                <button type="button" className="button button-small" disabled={busy} onClick={() => ask(null)}>取消</button>
                <button type="button" className="button button-small" disabled={busy}
                  onClick={() => remove(item.id)}>確認刪除</button>
              </div>
            ) : (
              <button type="button" className="icon-button" title="刪除知識" aria-label={`刪除知識：${item.text}`}
                disabled={busy} onClick={() => ask(item.id)}><Icon name="delete" size={16} /></button>
            )}
          </li>
        ))}
      </ul>
    </>
  );
}
