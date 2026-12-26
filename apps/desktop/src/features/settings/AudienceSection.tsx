import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { readViewerAnswer, useSpeech } from "../../state/speech";
import { useAudio } from "../../state/audioOptions";
import { useHearing } from "../../state/hearing";
import { isViewerGreeting, viewerQuestion } from "../../state/viewerQuestions";
import { Icon } from "../../ui/Icon";
import { Segments } from "../../ui/Segments";
import { SwitchRow } from "./SwitchRow";

type Snapshot = {
  enabled: boolean;
  online: boolean;
  rows: { key: number; platform: "twitch" | "youtube"; text: string }[];
};

// Serialize opens and closes across quick tab switches, including StrictMode
// remounts. A late hide must never unlock capture under a newer panel.
let pending: Promise<void> = Promise.resolve();
function enqueue<T>(action: () => Promise<T>): Promise<T> {
  const result = pending.then(action);
  pending = result.then(() => undefined, () => undefined);
  return result;
}

// A new main page replaces the old DOM even if its renderer couldn't
// run unmount effects. Always serialize recovery before a new read.
export function resetAudiencePanel() {
  return enqueue(() => invoke<void>("audience_hide").catch(() => invoke<void>("audience_hide")));
}

export function AudienceSection() {
  const [visible, setVisible] = useState(!document.hidden);
  useEffect(() => {
    const change = () => setVisible(!document.hidden);
    document.addEventListener("visibilitychange", change);
    return () => document.removeEventListener("visibilitychange", change);
  }, []);
  return visible ? <Inbox /> : null;
}

function Inbox() {
  const [view, setView] = useState<Snapshot | null>(null);
  const [filter, setFilter] = useState<"all" | "questions">("all");
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(0);
  const [error, setError] = useState(false);
  const [failed, setFailed] = useState(false);
  const generation = useRef(0);
  const systemVoice = useAudio(state => state.system);
  const canSpeak = useSpeech(state => state.canSpeak && (systemVoice || state.voice?.kind === "built_in"));
  const recording = useHearing(state => state.phase !== "idle");
  const speaking = useSpeech(state => !!state.turnId);

  useEffect(() => {
    let timer: number;
    const poll = async () => {
      const current = generation.current;
      try {
        const next = await enqueue(() => invoke<Snapshot>("audience_read"));
        if (current !== generation.current) return;
        setView(next);
        setError(false);
      } catch {
        if (current === generation.current) {
          setView(null);
          setError(true);
        }
      } finally {
        if (current === generation.current) timer = window.setTimeout(poll, 1500);
      }
    };
    void poll();
    return () => {
      generation.current++;
      window.clearTimeout(timer);
    };
  }, [revision]);

  // The main window is the sole consumer. Release capture only after removing
  // the DOM that displayed untrusted text, including on minimize or close.
  useEffect(() => () => {
    void resetAudiencePanel().catch(() => undefined);
  }, []);
  useEffect(() => {
    if (view?.enabled === false) {
      void resetAudiencePanel().catch(() => setError(true));
    }
  }, [view?.enabled]);

  const change = async (enabled?: boolean) => {
    generation.current++;
    setBusy(true);
    setFailed(false);
    setView(old => old && { ...old, rows: [] });
    try {
      await enqueue(() => enabled === undefined
        ? invoke("audience_clear") : invoke("audience_set", { enabled }));
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
      setRevision(previous => previous + 1);
    }
  };

  const rows = (view?.rows ?? []).map(row => ({ ...row, match: viewerQuestion(row.text) }));
  const questions = rows.filter(row => row.match.kind !== "comment" && !isViewerGreeting(row.match.answer));
  const shown = filter === "all" ? rows : questions;
  return (
    <section className="settings-section" aria-labelledby="audience-heading">
      <h3 className="settings-heading" id="audience-heading">直播聊天室 · 這台電腦</h3>
      <p className="setting-note">只讀取 OneComme 收到的 Twitch 和 YouTube 新留言。原文不送進模型、工具或記憶，也不會代你發文。</p>
      <div className="rows">
        <SwitchRow name="接收觀眾留言" isOn={!!view?.enabled} isDisabled={busy || !view}
          note="在背景接收，保留最近 10 分鐘，最多 80 則。關閉或斷線即清空。"
          onToggle={() => void change(!view?.enabled)} />
      </div>
      {error && <p role="alert" className="settings-error">聊天室操作失敗，正在重新讀取。</p>}
      {failed && <p role="alert" className="settings-error">變更失敗，請確認目前的接收狀態，再試一次。</p>}
      {!view && !error && <p role="status" className="setting-note">正在讀取設定…</p>}
      {view?.enabled && <>
        <div className="settings-headline">
          <p className="setting-name" role="status">{view.online ? "已連上 OneComme" : "等待本機 OneComme · 自動重連中"}</p>
          <button type="button" className="button button-small" disabled={busy || !rows.length}
            onClick={() => void change()}>清空本機留言</button>
        </div>
        <p className="setting-note audience-notice">停留在這頁時，Loki 會暫停截圖。背景接收時會遮住辨識到的 OneComme 和 OBS 視窗。常見問候與問題只提供固定回答，按下朗讀後才會出聲。</p>
        <Segments<"all" | "questions"> role="tabs" label="篩選留言" value={filter} onChange={setFilter}
          options={[{ value: "all", label: `全部 · ${rows.length}` }, { value: "questions", label: `只看提問 · ${questions.length}` }]} />
        <div role="tabpanel" aria-label="觀眾留言" className="audience-feed">
          {!shown.length && <p className="setting-note">{!view.online
            ? "請在這台電腦開啟 OneComme，確認已連到直播頻道。"
            : filter === "all" ? "正在等新留言，不會載入連線前的紀錄。" : "目前沒有提問。"}</p>}
          {shown.map(({ key, platform, text, match }) => (
            <article className="rows" key={key}>
              <div className="setting-row">
                <div>
                  <p className="setting-note">{platform === "twitch" ? "Twitch" : "YouTube"}
                    {isViewerGreeting(match.answer) ? " · 招呼" : match.kind === "known" ? " · 常見問題" : match.kind === "question" ? " · 觀眾提問" : " · 留言"}</p>
                  <bdi dir="auto">{text}</bdi>
                </div>
              </div>
              {match.kind === "known" && match.answer && (
                <div className="setting-row">
                  <div><p className="setting-note">Loki 的固定回答</p><p>{match.answer}</p></div>
                  <button type="button" className="button button-small" disabled={busy || speaking || recording || !canSpeak}
                    title={!canSpeak ? "請先在語音設定選擇內建朗讀或本機系統語音" : undefined}
                    onClick={() => match.answer && useHearing.getState().phase === "idle" && readViewerAnswer(match.answer)}><Icon name="voice" size={15} />朗讀回答</button>
                </div>
              )}
            </article>
          ))}
        </div>
      </>}
    </section>
  );
}
