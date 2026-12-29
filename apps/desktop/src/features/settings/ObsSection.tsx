import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useObsSource } from "../../avatar/Obs";
import { SwitchRow } from "./SwitchRow";

export function ObsSection() {
  const source = useObsSource();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [copied, setCopied] = useState(false);
  const toggle = async () => {
    setBusy(true);
    setProblem("");
    setCopied(false);
    try { await invoke("obs_set", { enabled: !source?.path }); }
    catch (error) { setProblem(String(error)); }
    finally { setBusy(false); }
  };
  return (
    <section className="settings-section" aria-labelledby="obs-heading">
      <h3 className="settings-heading" id="obs-heading">OBS 角色來源</h3>
      <div className="rows">
        <SwitchRow name="讓角色在 OBS 漫步" isOn={!!source?.path}
          note="同步這台電腦的角色外觀與動作。隱藏桌面角色也能用，對話、字幕與音訊不會傳到此外掛。"
          isDisabled={busy || !source} onToggle={() => void toggle()} />
      </div>
      {source?.path && (
        <>
          <p className="setting-note">首次使用，在 OBS「工具 → 腳本」按 ＋，貼上這個檔案路徑。回到原場景，在「來源」按 ＋，選擇「Loki 漫步角色」。</p>
          <div className="setting-row">
            <code className="setting-note" style={{ overflowWrap: "anywhere" }}>{source.path}</code>
            <button type="button" className="button button-small" onClick={() => {
              void navigator.clipboard.writeText(source.path!).then(() => setCopied(true),
                () => setProblem("無法複製，請手動選取路徑。"));
            }}>{copied ? "已複製" : "複製路徑"}</button>
          </div>
          <p className="setting-note">在 OBS 來源屬性調整大小、步速和走動範圍。結束 Loki 後角色仍會散步，關閉上方開關就會隱藏。</p>
          <ObsPranks disabled={busy} />
        </>
      )}
      {problem && <p className="settings-error" role="alert">{problem}</p>}
    </section>
  );
}

const effects = [
  { id: "trio", name: "分身排排跳" },
  { id: "teleport", name: "瞬移捉迷藏" },
  { id: "flip", name: "倒掛探頭" },
] as const;

type Effect = (typeof effects)[number]["id"];
type PrankRequest = { action: "status" | "enable" | "disable" | "stop" }
  | { action: "play"; effect: Effect };
interface PrankStatus {
  enabled: boolean;
  active: Effect | null;
  remaining_ms: number;
  ready_in_ms: number;
}

function ObsPranks({ disabled }: { disabled: boolean }) {
  const [status, setStatus] = useState<PrankStatus>();
  const [elapsed, setElapsed] = useState(0);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const send = useCallback(async (request: PrankRequest) => {
    setBusy(true);
    setProblem("");
    try {
      const next = await invoke<PrankStatus>("obs_prank", { request });
      setStatus(next);
      setElapsed(0);
    } catch (error) {
      setProblem(typeof error === "string" ? error : "無法更新觀眾惡作劇，請稍後再試。");
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => { void send({ action: "status" }); }, [send]);
  // Only animate the local countdown. The bridge owns the time limits even
  // when Settings is closed, then reports the remaining time on reopening.
  useEffect(() => {
    if (!status?.enabled || !status.ready_in_ms) return;
    const start = performance.now();
    const timer = window.setInterval(() => {
      const ms = performance.now() - start;
      setElapsed(ms);
      if (ms >= status.ready_in_ms) window.clearInterval(timer);
    }, 250);
    return () => window.clearInterval(timer);
  }, [status]);

  const active = status && elapsed < status.remaining_ms
    ? effects.find(({ id }) => id === status.active) : undefined;
  const wait = Math.ceil(((status?.ready_in_ms ?? 0) - elapsed) / 1000);
  const locked = disabled || busy;
  return (
    <>
      <div className="rows">
        <SwitchRow name="觀眾惡作劇" isOn={!!status?.enabled} isDisabled={locked || !status}
          note="手動讓 OBS 角色逗逗觀眾，不讀取聊天室。每段約 4 秒，兩次至少間隔 10 秒。關閉來源或結束 Loki 後需重新開啟。"
          onToggle={() => void send({ action: status?.enabled ? "disable" : "enable" })} />
        {status?.enabled && (
          <div className="setting-row">
            <div className="settings-actions" role="group" aria-label="手動播放觀眾惡作劇"
              data-update-busy={!!active || busy}>
              {effects.map(({ id, name }) => (
                <button type="button" key={id} className="button button-small"
                  disabled={locked || wait > 0} onClick={() => void send({ action: "play", effect: id })}>
                  {name}
                </button>
              ))}
              <button type="button" className="button button-small button-key"
                disabled={locked || !active} onClick={() => void send({ action: "stop" })}>
                立即停止
              </button>
              <span className="setting-note" role="status">
                {active ? `正在播放「${active.name}」` : wait > 0 ? `冷卻中，${wait} 秒後可再玩` : "可播放"}
              </span>
            </div>
          </div>
        )}
      </div>
      {status?.enabled && (
        <p className="setting-note">若已載入舊版腳本，請在 OBS「工具 → 腳本」選取 loki.lua，按「重新載入腳本」。</p>
      )}
      {problem && (
        <div className="settings-actions settings-error" role="alert">
          {problem}
          <button type="button" className="button button-small" disabled={locked}
            onClick={() => void send({ action: "status" })}>重新讀取</button>
        </div>
      )}
    </>
  );
}
