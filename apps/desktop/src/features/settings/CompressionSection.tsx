import { useCallback, useEffect, useState } from "react";
import { useLoki } from "../../state/store";
import { Slider } from "../../ui/Slider";
import { serverCall } from "./HostForms";
import { SwitchRow } from "./SwitchRow";

interface Profile {
  enabled: boolean;
  threshold: number;
}

export function CompressionSection() {
  const session = useLoki(state => state.session);
  const welcome = useLoki(state => state.welcome);
  const online = useLoki(state => state.link === "online");
  const [saved, setSaved] = useState<Profile | null>(null);
  const [draft, setDraft] = useState<Profile | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [applied, setApplied] = useState(false);
  const allowed = online && (session?.mode === "embedded" ? welcome?.owner : welcome?.can_configure);
  const dirty = saved?.enabled !== draft?.enabled || saved?.threshold !== draft?.threshold;

  const load = useCallback(async (change?: { previous: Profile; next: Profile }) => {
    const current = () => {
      const state = useLoki.getState();
      return allowed && state.session === session && state.welcome === welcome && state.link === "online";
    };
    if (!current()) return;
    setBusy(true);
    setProblem("");
    setApplied(false);
    try {
      const result = await serverCall<Profile>("context_compression", change ?? null);
      if (!current()) return;
      if (typeof result?.enabled !== "boolean" || !Number.isInteger(result.threshold) ||
        result.threshold < 50 || result.threshold > 95) throw new Error("unsupported");
      setDraft(result);
      setSaved(result);
      setApplied(!!change);
    } catch {
      if (current()) setProblem(change ? "儲存失敗，主機設定可能已變更。請重新讀取後再試。"
        : "無法讀取壓縮設定，請確認主機已更新至 0.3.26 以上。");
    } finally {
      if (current()) setBusy(false);
    }
  }, [allowed, session, welcome]);

  useEffect(() => {
    setSaved(null);
    setDraft(null);
    setApplied(false);
    setProblem("");
    void load();
  }, [load]);

  if (!allowed) return null;
  return (
    <section className="settings-section" aria-label="上下文壓縮">
      <div className="settings-headline">
        <h3 className="settings-heading">上下文壓縮</h3>
        <button type="button" className="button button-small" disabled={busy} onClick={() => void load()}>
          {dirty ? "放棄修改並重讀" : "重新讀取壓縮設定"}
        </button>
      </div>
      {saved && draft && <>
        <div className="rows">
          <SwitchRow name="自動壓縮長對話" isOn={draft.enabled} isDisabled={busy}
            note="主機用目前的聊天模型摘要舊訊息，失敗時摘錄原句。原始紀錄仍可查看，摘要不寫入長期記憶。"
            onToggle={() => setDraft({ ...draft, enabled: !draft.enabled })} />
          {draft.enabled && <label className="setting-row">
            <span className="setting-name">壓縮門檻 · {draft.threshold}%</span>
            <Slider aria-label="壓縮門檻" aria-valuetext={draft.threshold + "%"} min={50} max={95}
              step={1} value={draft.threshold} disabled={busy}
              onChange={event => setDraft({ ...draft, threshold: Number(event.target.value) })} />
          </label>}
        </div>
        <p className="setting-note">{draft.enabled
          ? "依歷史訊息可用的空間計算，優先保留最近三輪。摘要會額外呼叫聊天服務，可能增加等待及用量。模擬模型不會產生摘要。"
          : "超出預算時會略過較舊的訊息，不另做摘要。"}</p>
        <div className="settings-actions">
          <button className="button button-key" type="button" disabled={busy || !dirty}
            onClick={() => void load({ previous: saved, next: draft })}>儲存壓縮設定</button>
          <span className="setting-note" role="status">{applied && !dirty
            ? "已儲存，下一次建立上下文時生效。" : "套用至主機上的所有對話，無須重啟。"}</span>
        </div>
      </>}
      {busy && <p className="setting-note" role="status">正在更新壓縮設定…</p>}
      {problem && <p className="settings-error" role="alert">{problem}</p>}
    </section>
  );
}
