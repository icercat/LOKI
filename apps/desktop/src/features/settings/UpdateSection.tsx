import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { create } from "zustand";
import { clock } from "../../lib/format";
import { useLoki } from "../../state/store";
import { isUpdateDesktop } from "../../state/updateActivity";
import { SwitchRow } from "./SwitchRow";

type Channel = "stable" | "preview";
export interface Snapshot {
  current: string;
  available: string | null;
  automatic: boolean;
  rapid_checks: boolean;
  channel: Channel;
  phase: "idle" | "checking" | "available" | "downloading" | "ready" | "installing" | "failed";
  reason: string | null;
  last_checked: number | null;
  install_at: number | null;
  snooze_until: number | null;
  supported: boolean;
  recovery?: { previous: string; note: string; healthy: boolean } | null;
}

const RELEASES = "https://github.com/icercat/LOKI/releases";
const version = (value: string) => value.startsWith("v") ? value : "v" + value;
const failures = {
  update_status: "無法讀取更新狀態",
  update_configure: "無法儲存更新設定",
  update_check: "無法檢查更新",
  update_prepare: "無法準備更新",
  update_postpone: "無法延後更新",
};
type Command = keyof typeof failures;
interface View {
  snapshot: Snapshot | null;
  pending: Command | null;
  error: string;
}

const initial: View = { snapshot: null, pending: null, error: "" };
const useView = create<View>(() => initial);
let watchers = 0;
let generation = 0;
let disconnect: (() => void) | undefined;

type Preferences = Pick<Snapshot, "automatic" | "channel"> & { rapidChecks: boolean };

async function run(command: Command, options?: Preferences) {
  const { snapshot, pending } = useView.getState();
  // An incoming countdown must be actionable even during a slow initial read.
  if (pending && !(pending === "update_status" && command === "update_postpone")) return;
  if (!isUpdateDesktop()) return;
  const current = generation;
  const active = () => current === generation && useView.getState().pending === command;
  useView.setState({ pending: command, error: "" });
  try {
    const next = options ? await invoke<Snapshot>(command, options) : await invoke<Snapshot>(command);
    // Rust returns checking/downloading immediately. Its completion event can
    // reach this webview before that initial reply, just like a late status read.
    if (active() && useView.getState().snapshot === snapshot) useView.setState({ snapshot: next });
  } catch (error) {
    if (active() && (command !== "update_status" || useView.getState().snapshot === snapshot)) {
      useView.setState({ error: failures[command] + "。" + String(error) });
    }
  } finally {
    if (active()) useView.setState({ pending: null });
  }
}

/** The settings page and the main window share one listener and one command at a time. */
async function watch(current: number) {
  if (current !== generation) return;
  try {
    const stop = await listen<Snapshot>("update-changed", ({ payload }) => {
      if (current === generation) useView.setState({ snapshot: payload });
    });
    const unsubscribe = () => void Promise.resolve(stop()).catch(() => console.warn("無法停止接收更新通知。"));
    if (current !== generation) return unsubscribe();
    disconnect = unsubscribe;
  } catch {
    if (current !== generation) return;
    // Keep the warning reachable even if the event subscription failed at startup.
    console.warn("無法接收更新通知，將重新讀取更新狀態。");
    const retry = window.setTimeout(() => void watch(current), 10_000);
    disconnect = () => window.clearTimeout(retry);
  }
  await run("update_status");
}

function useUpdateEvents() {
  useEffect(() => {
    if (!isUpdateDesktop()) return;
    if (++watchers === 1) {
      const current = ++generation;
      queueMicrotask(() => void watch(current));
    }
    return () => {
      if (--watchers) return;
      generation++;
      disconnect?.();
      disconnect = undefined;
      useView.setState(initial);
    };
  }, []);
}

function allowed({ available, channel }: Snapshot) {
  if (!available || available.length > 64) return false;
  const match = /^v?0\.3\.(?:0|[1-9]\d*)(-[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*)?$/.exec(available);
  return !!match && (!match[1] || channel === "preview");
}

function Postpone() {
  const pending = useView(state => state.pending);
  return (
    <button type="button" className="button button-small" disabled={!!pending && pending !== "update_status"}
      onClick={() => void run("update_postpone")}>
      {pending === "update_postpone" ? "正在延後…" : "延後 1 小時"}
    </button>
  );
}

/** Rust owns the deadline and rechecks activity before installing. */
function Seconds({ until }: { until: number }) {
  const left = () => Math.max(0, Math.ceil((until - Date.now()) / 1000));
  const [seconds, setSeconds] = useState(left);
  useEffect(() => {
    const timer = window.setInterval(() => {
      const next = left();
      setSeconds(next);
      if (!next) window.clearInterval(timer);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [until]);
  return <span role="timer" className="data">{seconds} 秒</span>;
}

function RestartTime({ view }: { view: Snapshot }) {
  const { available, install_at } = view;
  if (install_at === null) return <span role="status">倒數已暫停，Loki 會等到閒置時再更新。</span>;
  return (
    <>
      <span role="status">Loki 即將重新啟動並更新{available && allowed(view) ? "至 " + version(available) : ""}</span>
      {" · "}<Seconds key={install_at} until={install_at} />
    </>
  );
}

export function UpdateCountdown() {
  const { snapshot, error } = useView();
  const ready = snapshot !== null && snapshot.supported && snapshot.phase === "ready" &&
    (snapshot.snooze_until === null || snapshot.snooze_until <= Date.now());
  const counting = ready && snapshot.install_at !== null;
  const [recent, setRecent] = useState(false);
  useEffect(() => {
    // Moving the pointer to the button can itself stop the countdown in Rust.
    // Keep the same button under the pointer long enough to finish the click.
    if (counting || !ready) return setRecent(counting);
    if (!recent) return;
    const timer = window.setTimeout(() => setRecent(false), 10_000);
    return () => window.clearTimeout(timer);
  }, [counting, ready, recent]);
  if (!ready || (!counting && !recent)) return null;
  return (
    <div className="notice" style={{
      top: 68, padding: "8px 12px", width: "min(460px, 90%)", justifyContent: "space-between",
      whiteSpace: "normal", overflowWrap: "anywhere",
    }}>
      <div>
        <p className="setting-name"><RestartTime view={snapshot} /></p>
        {error && <p className="settings-error" role="alert">{error}</p>}
      </div>
      <Postpone />
    </div>
  );
}

export function UpdateNotice() {
  useUpdateEvents();
  const settings = useLoki(state => state.settingsOpen);
  // A native modal makes the rest of the document inert. Show its own copy there.
  return settings ? null : <UpdateCountdown />;
}

function status(view: Snapshot, pending: Command | null) {
  const target = view.available && allowed(view) ? " " + version(view.available) : "";
  if (pending === "update_check" && (view.phase === "idle" || view.phase === "failed")) return "正在檢查更新…";
  if (pending === "update_prepare" && view.phase === "available") return "正在準備下載" + target + "…";
  switch (view.phase) {
    case "idle": return view.last_checked === null ? "尚未檢查更新" : "目前已是這個頻道的最新版本";
    case "checking": return "正在檢查更新…";
    case "available": return target ? "有可用的更新" + target : "這個頻道沒有可安裝的版本";
    case "downloading": return "正在下載更新" + target + "…";
    case "ready": return "已下載" + target + "，等待閒置時安裝";
    case "installing": return "正在安裝更新" + target + "，Loki 將重新啟動…";
    case "failed": return "更新失敗";
  }
}

function UpdateControls({ view }: { view: Snapshot }) {
  const pending = useView(state => state.pending);
  const { automatic, rapid_checks: rapidChecks, channel, phase, reason, last_checked, install_at, snooze_until } = view;
  const configure = (change: Partial<Preferences>) =>
    void run("update_configure", { automatic, channel, rapidChecks, ...change });
  const interval = rapidChecks ? "10 分鐘" : "6 小時";
  // Changing preferences also cancels an in-flight automatic check or download.
  const locked = !!pending || phase === "installing";
  const download = phase === "available" && allowed(view);
  const snoozed = snooze_until !== null && snooze_until > Date.now();
  const counting = phase === "ready" && install_at !== null && !snoozed;
  return (
    <>
      <div className="rows">
        <SwitchRow name="自動更新"
          note={automatic ? `啟動時檢查，之後每 ${interval}檢查一次。` : "已停止自動檢查，仍可手動更新。"}
          isOn={automatic} isDisabled={locked}
          onToggle={() => configure({ automatic: !automatic })} />
        <SwitchRow name="開發期間每 10 分鐘檢查"
          note={automatic ? "暫時縮短檢查間隔。安裝仍會等到閒置且 OBS 已關閉。" : "開啟自動更新後可使用，原本的選擇會保留。"}
          isOn={rapidChecks} isDisabled={locked || !automatic}
          onToggle={() => configure({ rapidChecks: !rapidChecks })} />
        <div className="setting-row">
          <div>
            <label className="setting-name" htmlFor="update-channel">更新頻道</label>
            <p className="setting-note">只更新 0.3.x 系列。預覽頻道也會收到穩定版。</p>
          </div>
          <div className="row-actions">
            <select className="input" id="update-channel" value={channel} disabled={locked}
              onChange={event => configure({ channel: event.target.value === "preview" ? "preview" : "stable" })}>
              <option value="stable">穩定版（預設）</option>
              <option value="preview">預覽版與穩定版</option>
            </select>
          </div>
        </div>
      </div>
      <div className="rows">
        <div className="setting-row">
          <div>
            {counting ? <p className="setting-name"><RestartTime view={view} /></p> : (
              <div role={phase === "failed" ? "alert" : "status"}>
                <p className={phase === "failed" ? "settings-error" : "setting-name"}>{status(view, pending)}</p>
                {reason && <p className="setting-note">{reason}</p>}
                {snoozed && <p className="setting-note">已延後至 {clock(snooze_until)}</p>}
              </div>
            )}
            {last_checked !== null && <p className="setting-note">上次檢查　{clock(last_checked)}</p>}
          </div>
          {phase === "ready" && !snoozed && <Postpone />}
          {(phase === "idle" || phase === "available" || phase === "failed") && (
            <button type="button" className="button button-key" disabled={locked}
              onClick={() => void run(download ? "update_prepare" : "update_check")}>
              {download ? "下載並在閒置時安裝" : phase === "failed" ? "重新檢查" : "檢查更新"}
            </button>
          )}
        </div>
      </div>
      <p className="setting-note">
        電腦閒置 5 分鐘、Loki 完成工作且 OBS 已關閉後，會先倒數 60 秒，再安裝更新並重新啟動 Loki。倒數時可延後 1 小時。
      </p>
      {view.recovery && (
        <div className="rows">
          <div className="setting-row">
            <div>
              <p className="setting-name">更新復原 · 上次可用版本 {version(view.recovery.previous)}</p>
              <p className={view.recovery.healthy ? "setting-note" : "settings-error"}>{view.recovery.note}</p>
              <p className="setting-note">
                如需復原，請先結束 Loki 和 OBS，再從 Windows 開始選單開啟「Loki 更新復原」。
                確認資料庫相容並經你同意後，才會使用簽章驗證過的安裝檔。復原會保留資料並關閉自動更新。
              </p>
            </div>
          </div>
        </div>
      )}
    </>
  );
}

export function UpdateSection() {
  useUpdateEvents();
  const { snapshot, pending, error } = useView();
  const server = useLoki(state =>
    state.link === "online" && state.session?.mode === "remote" ? state.status?.version : undefined);
  if (!isUpdateDesktop()) return null;
  return (
    <section className="settings-section" aria-labelledby="update-heading">
      <h3 className="settings-heading" id="update-heading">更新 · 這台電腦</h3>
      <p className="setting-note">只更新這台電腦的 Loki 用戶端和內建主機。遠端伺服器需另行更新。</p>
      <div className="settings-headline">
        <div>
          {snapshot && <p className="setting-name">目前版本 {version(snapshot.current)}</p>}
          {server && <p className="setting-note">已連線的伺服器版本 {version(server)}（唯讀）</p>}
        </div>
        <a className="setting-note" href={RELEASES} target="_blank" rel="noreferrer">GitHub 官方發布頁</a>
      </div>
      {!snapshot && !error && <p role="status">正在讀取更新狀態…</p>}
      {snapshot && (snapshot.supported ? <UpdateControls view={snapshot} /> : (
        <p className="setting-note" role="status">
          目前的安裝方式不支援應用程式內更新。免安裝版請從 GitHub 官方發布頁下載 0.3.x 的 Windows 安裝檔。
          {snapshot.reason}
        </p>
      ))}
      {error && (
        <div role="alert" className="settings-actions settings-error">
          {error}
          <button type="button" className="button button-small" disabled={!!pending}
            onClick={() => void run("update_status")}>重新讀取</button>
        </div>
      )}
    </section>
  );
}
