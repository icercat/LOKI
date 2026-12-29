import { useId, useLayoutEffect, useMemo, useState } from "react";
import { pickNotes } from "../../lib/platform";
import { useLoki } from "../../state/store";
import { serverCall } from "./HostForms";

export const KNOWLEDGE_ERROR = "無法使用知識庫。請確認管理權限，並將主機更新至 0.3.20 或更新版本。";
type ImportResult = { added: number; skipped: number };

export async function importNotes(action: "knowledge_import" | "memory_import" | "game_knowledge", value: string[] | string) {
  const result = await serverCall<ImportResult>(action, value);
  if (!Number.isSafeInteger(result?.added) || !Number.isSafeInteger(result?.skipped)) {
    throw new Error("主機未回傳匯入結果，請確認版本。");
  }
  return result;
}

/** A preview or a confirmation belongs to one authenticated connection. */
export function useNoteHost() {
  const session = useLoki((state) => state.session);
  const welcome = useLoki((state) => state.welcome);
  const online = useLoki((state) => state.link === "online");
  return useMemo(() => {
    if (!session || !online || !(welcome?.owner || welcome?.can_configure)) return null;
    return {
      name: welcome.host_name || "目前主機",
      current: () => {
        const state = useLoki.getState();
        return state.session === session && state.welcome === welcome && state.link === "online" &&
          (welcome.owner || welcome.can_configure);
      },
    };
  }, [session, welcome, online]);
}

type Props = {
  refresh(): Promise<void>;
} & ({ target?: "memory"; known: readonly string[] } | { target: "knowledge" });

export function ImportMemory(props: Props) {
  const host = useNoteHost();
  const heading = useId();
  const knowledge = props.target === "knowledge";
  const destination = knowledge ? "知識庫" : "個人記憶";
  const [preview, setPreview] = useState<string[]>([]);
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const selected = preview.filter((note) => chosen.has(note));
  const reset = () => {
    setPreview([]);
    setChosen(new Set());
    setMessage("");
  };
  useLayoutEffect(() => {
    reset();
    setBusy(false);
  }, [host]);
  if (!host) return null;

  const pick = async () => {
    if (busy || !host.current()) return;
    reset();
    setBusy(true);
    try {
      const notes = await pickNotes();
      if (!notes || !host.current()) return;
      if (notes.length > 100 || notes.some(text => !text.trim() || text.includes("\0") || Array.from(text).length > 500)) {
        setMessage("每次最多匯入 100 則，每則需有內容且不超過 500 字。請先整理檔案。");
        return;
      }
      // A page of knowledge is not a complete duplicate index. The host
      // checks all pages and reports the authoritative count.
      const existing: readonly string[] = props.target === "knowledge" ? [] : props.known;
      const fresh = notes.filter(note => !existing.includes(note));
      setPreview(fresh);
      setChosen(new Set(fresh));
      if (!notes.length) setMessage("檔案中沒有可匯入的文字。");
      else if (!fresh.length) setMessage("主機已收錄檔案中的所有個人記憶。");
      else if (notes.length > fresh.length) setMessage(`略過主機已有的 ${notes.length - fresh.length} 則。`);
    } catch (error) {
      if (host.current()) setMessage(String(error));
    } finally {
      if (host.current()) setBusy(false);
    }
  };
  const send = async () => {
    if (busy || !selected.length || !host.current()) return;
    setBusy(true);
    setMessage("");
    try {
      const { added, skipped } = await importNotes(knowledge ? "knowledge_import" : "memory_import", selected);
      if (!host.current()) return;
      reset();
      setMessage(`${destination}已新增 ${added} 則，略過 ${skipped} 則重複內容。`);
      await props.refresh().catch(() => undefined);
    } catch (error) {
      if (host.current()) setMessage(knowledge ? KNOWLEDGE_ERROR : String(error));
    } finally {
      if (host.current()) setBusy(false);
    }
  };
  return (
    <section className="settings-section" aria-labelledby={heading} data-update-busy={busy}>
      <h3 id={heading} className="settings-heading">從檔案匯入{destination}</h3>
      <p className="setting-note">支援 UTF-8 的 TXT（每行一則）、Markdown（MD，段落或清單）與 JSON 陣列。每檔最多 1 MiB、100 則，每則最多 500 字。</p>
      <p className="setting-note">只會將勾選的文字傳到「{host.name}」的{destination}，供這台主機的裝置共用。
        {!knowledge && "使用外部嵌入服務時，文字也會送到該服務。"}</p>
      {!preview.length ? (
        <button type="button" className="button button-small" aria-label={`選擇${destination}檔案並預覽`}
          disabled={busy} onClick={() => void pick()}>選擇檔案並預覽</button>
      ) : (
        <>
          <div className="memory-preview rows">
            {preview.map((text) => (
              <label key={text} className="setting-row">
                <input type="checkbox" disabled={busy} checked={chosen.has(text)}
                  onChange={(e) => {
                    const next = new Set(chosen);
                    if (e.currentTarget.checked) next.add(text);
                    else next.delete(text);
                    setChosen(next);
                  }} />
                <span className="memory-text">{text}</span>
              </label>
            ))}
          </div>
          <div className="row-actions">
            <button type="button" className="button button-small" disabled={busy} onClick={reset}>取消</button>
            <button type="button" className="button button-small" disabled={busy || !selected.length}
              onClick={() => setChosen(new Set())}>清除勾選</button>
            <button type="button" className="button button-small" disabled={busy || !selected.length}
              onClick={() => void send()}>{busy ? "匯入中…" : `匯入 ${selected.length} 則到${destination}`}</button>
          </div>
        </>
      )}
      {message && <p role="status" className="setting-note">{message}</p>}
    </section>
  );
}
