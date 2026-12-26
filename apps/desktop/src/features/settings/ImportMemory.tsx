import { useState } from "react";
import { pickNotes } from "../../lib/platform";
import { useLoki } from "../../state/store";
import { serverCall } from "./HostForms";

type Props = { known: readonly string[]; refresh(): Promise<void> };

export function ImportMemory({ known, refresh }: Props) {
  const session = useLoki((state) => state.session);
  const host = useLoki((state) => state.welcome?.host_name);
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
  const pick = async () => {
    reset();
    setBusy(true);
    try {
      const notes = await pickNotes();
      if (!notes || useLoki.getState().session !== session) return;
      const fresh = notes.filter((note) => !known.includes(note));
      setPreview(fresh);
      setChosen(new Set(fresh));
      if (!fresh.length) setMessage("主機已收錄檔案中的所有記憶。");
      else if (notes.length > fresh.length) setMessage(`略過主機已有的 ${notes.length - fresh.length} 則。`);
    } catch (error) {
      setMessage(String(error));
    } finally {
      setBusy(false);
    }
  };
  const send = async () => {
    if (!selected.length || session !== useLoki.getState().session) return;
    setBusy(true);
    try {
      const { added, skipped } = await serverCall<{ added: number; skipped: number }>("memory_import", selected);
      reset();
      setMessage(`已新增 ${added} 則記憶，略過 ${skipped} 則重複內容。`);
    } catch (error) {
      setMessage(String(error));
    } finally {
      await refresh().catch(() => undefined);
      setBusy(false);
    }
  };
  return (
    <section className="settings-section" aria-labelledby="import-heading">
      <h3 id="import-heading" className="settings-heading">從檔案匯入記憶</h3>
      <p className="setting-note">選擇 UTF-8 文字檔（每行一則）、Markdown（段落或清單）或 JSON 陣列。上限 1 MiB、100 則，每則最多 500 字。</p>
      <p className="setting-note">確認後會將勾選的文字傳到「{host || "目前主機"}」，與這台主機的其他裝置共用。使用外部嵌入服務時，文字也會送到該服務。</p>
      {!preview.length ? (
        <button type="button" className="button button-small" disabled={busy} onClick={() => void pick()}>選擇檔案並預覽</button>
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
              onClick={() => void send()}>{busy ? "匯入中…" : `匯入 ${selected.length} 則到主機`}</button>
          </div>
        </>
      )}
      {message && <p role="status" className="setting-note">{message}</p>}
    </section>
  );
}
