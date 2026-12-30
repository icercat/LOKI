import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  gameWindows,
  isDesktop,
  loadLastLook,
  type Look,
  lookNow,
  onLooked,
  type Settings,
  setWatch,
  type Commentary,
  type WatchSettings,
} from "../../lib/platform";
import { useLoki } from "../../state/store";
import { Segments } from "../../ui/Segments";
import { HelperInstall } from "./HelperInstall";
import { SwitchRow } from "./SwitchRow";
import { RemarkMemory } from "./RemarkMemory";
import { maySee, modelLabel, useModels } from "./useModels";
import { useGameMic } from "../../state/gameMic";
import { usePrivacy } from "../../state/privacy";

const INTERVALS = ["1", "5", "15", "30"].map((value) => ({ value, label: `${value} 分鐘` }));
const TIME = new Intl.DateTimeFormat("zh-TW", { hour: "2-digit", minute: "2-digit" });
const DATE_TIME = new Intl.DateTimeFormat("zh-TW", {
  month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false,
});

/** Where pictures end up, and the host they pass on the way. */
function receiver({ kind, base_url: url }: Settings["model"], server: string | null): string {
  const passing = server === null ? "" : `伺服器 ${server}，再傳給`;
  if (kind === "codex") return `${passing} OpenAI `;
  try {
    const { hostname, host } = new URL(url);
    if (!/^(localhost|127\.|\[::1\])/.test(hostname)) return `${passing} ${host} `;
    return server === null ? "這台電腦" : `伺服器 ${server} `;
  } catch {
    return `${passing} ${url} `;
  }
}

const reasons: Record<string, string> = {
  legacy: "舊版伺服器未提供診斷",
  answered: "模型已回覆",
  empty: "模型有回應，但正文是空白",
  thinking_only: "模型只回傳思考，沒有正文",
  invalid_format: "模型有回文字，但格式不符或沒有具體描述",
  below_threshold: "模型回覆未達主動搭話門檻",
  duplicate: "和剛才的回覆重複",
  no_event: "沒有辨識出明確的遊戲事件",
  unconfirmed: "無法確認事件，這次不插話",
  changed: "設定或前景視窗已變更，已丟棄結果",
  quoted_text: "可能把聊天引文誤認為實際操作，已略過",
  late: "回覆超過 30 秒，已略過這次主動搭話",
  disabled: "定時查看已停止",
  unfocused: "指定的遊戲不在前景",
  unchanged: "畫面變化很小，本次截圖未送模型",
  failed: "查看失敗，請參考上方錯誤",
};

function filtered(value?: object) {
  if (!value || !("filtered" in value)) return;
  if (value.filtered === "less") return "依「少聊這個」略過相似話題";
  if (value.filtered === "wrong") return "依「這張看錯了」略過相似畫面";
}

function Rating({ look }: { look: Look }) {
  const debug = look.debug;
  if (!debug) return null;
  const { score, threshold, decision } = debug.report;
  if (debug.manual) return <p className="look-rating">手動查看 · 直接回覆，不評分</p>;
  if (look.outcome.kind === "deferred") return <p className="look-rating">背景查看已延後，未評分</p>;
  if (score == null) {
    const why = look.outcome.kind === "unchanged" ? "畫面相似，未送出"
      : !debug.frames ? "未取得畫面"
      : decision === "failed" ? "請求失敗"
      : decision === "no_event" || decision === "unconfirmed" ? "遊戲事件未確認"
      : decision === "changed" ? "視窗或設定已變更"
      : decision === "legacy" ? "伺服器未提供評分" : "模型未給出有效分數";
    return <p className="look-rating">未評分 · {why}</p>;
  }
  return (
    <p className="look-rating">
      <strong>{score} / 10 分</strong>
      <span>本次門檻 {threshold ?? "未知"} 分</span>
      {threshold != null && <span>{score >= threshold ? "達到門檻" : "未達門檻"}</span>}
    </p>
  );
}

function Diagnostics({ look }: { look: Look }) {
  const debug = look.debug;
  if (!debug) return null;
  const { report, manual, model, frames } = debug;
  const route = debug.route === "local" ? "Client 本機" : debug.route === "server" ? "Server" : "內建主機";
  return (
    <details className="look-debug">
      <summary>查看診斷 · {manual ? "手動" : "自動"} · {route}</summary>
      <div>模型　{report.receipt?.model || model || "沿用聊天模型"}</div>
      {!manual && <div>主動搭話只使用本次擷取的畫面，不附上先前的發言。</div>}
      <div>截圖　{frames ? `已取得 · ${frames} 張輸入圖` : "未取得"} · {debug.capture_ms} ms</div>
      {debug.captured_at && <div>擷取時間　{new Date(debug.captured_at).toLocaleTimeString("zh-TW", { hour12: false })}</div>}
      {debug.picture_id && <div>本次圖片　{debug.picture_id}</div>}
      {debug.previous_picture_id && <div>上次圖片　{debug.previous_picture_id}（{debug.picture_id === debug.previous_picture_id ? "兩張內容相同" : "兩張內容不同"}）</div>}
      {look.outcome.kind === "unchanged" && <div>已重新擷取，因畫面相似未發送。</div>}
      {report.receipt?.picture_id && <div>Server 圖片　{report.receipt.picture_id}（{report.receipt.picture_id === debug.picture_id ? "與本次截圖一致" : "與本次截圖不符"}）</div>}
      {debug.archive_error && <p className="settings-error">無法保留這次截圖。{debug.archive_error}</p>}
      <div>請求　{debug.request_ms == null ? "未完成或未發出" : `${debug.request_ms} ms（含傳輸和模型等待）`}</div>
      {report.receipt && (
        <div>Server 已收到 {report.receipt.jpeg_bytes.toLocaleString("zh-TW")} 位元組的截圖，模型服務在 {report.receipt.model_ms} ms 後回應。</div>
      )}
      <div>正文　{report.characters == null ? "長度未知" : `${report.characters} 字`}</div>
      {report.threshold != null && <div>評分　{report.score ?? "無"} / 10　搭話門檻 {report.threshold}</div>}
      <div>判定　{look.outcome.kind === "deferred" ? "背景查看已延後" : filtered(debug) ?? reasons[report.decision ?? "legacy"] ?? "未提供"}</div>
      <p className="setting-note">收到服務回應不代表模型看懂圖片。此處只顯示最近一次結果，不記錄思考內容或被過濾的文字。</p>
    </details>
  );
}

const games = [
  ["mc", "Minecraft"], ["apex", "Apex Legends"], ["d2", "Destiny 2"],
  ["hsr", "崩壞：星穹鐵道"], ["genshin", "原神"],
] as const;

type Preference = {
  id: string;
  game: string | null;
  kind: "less" | "wrong";
  at: number;
  until: number;
};

function RemarkPreferences({ onWrong }: { onWrong(id: string): void }) {
  const [rows, setRows] = useState<Preference[] | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [version, setVersion] = useState(0);
  const reload = () => setVersion(v => v + 1);
  useEffect(() => {
    let current = true;
    const following = listen<string | null>("remark-preferences-changed", ({ payload }) => {
      if (!current) return;
      if (payload) onWrong(payload);
      reload();
    }).catch(() => undefined);
    return () => { current = false; void following.then(stop => stop?.()); };
  }, [onWrong]);
  useEffect(() => {
    let current = true;
    setError("");
    void invoke<Preference[]>("remark_preferences").then((items) => {
      if (current) setRows(items);
    }, () => { if (current) setError("無法讀取搭話偏好"); });
    return () => { current = false; };
  }, [version]);
  useEffect(() => {
    if (!rows?.length) return;
    const firstExpiry = Math.min(...rows.map(row => row.until));
    const timer = window.setTimeout(reload, Math.max(1000, firstExpiry - Date.now()));
    return () => window.clearTimeout(timer);
  }, [rows]);

  const undo = async (id: string) => {
    setSaving(true);
    try {
      await invoke("undo_remark_preference", { id });
      reload();
    } catch {
      setError("無法復原，請重新整理搭話偏好");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="field" role="group" aria-label="搭話偏好">
      <span className="field-label">搭話偏好</span>
      <p className="setting-note">在桌面角色的氣泡按「少聊這個」，7 天內減少相似話題。按「這張看錯了」，這則搭話不存檔，24 小時內略過相似畫面。</p>
      <p className="setting-note">只套用到這台電腦與目前主機的自動搭話。偏好只在本機保留比對特徵，不保存原文或截圖。手動查看不受影響。</p>
      {error ? <div className="setting-row">
        <p className="settings-error" role="alert">{error}</p>
        <button type="button" className="button button-small" onClick={reload}>重新整理偏好</button>
      </div> : !rows?.length ? (
        <p className="setting-note">{rows ? "目前沒有生效中的搭話偏好" : "正在讀取搭話偏好…"}</p>
      ) : <div className="rows">
        {rows.map(row => {
          const source = row.game === null ? "桌面" : games.find(([id]) => id === row.game)?.[1] ?? "遊戲";
          const name = row.kind === "less" ? "少聊這個" : "這張看錯了";
          const time = DATE_TIME.format(row.at);
          return <div key={row.id} className="setting-row">
            <div>
              <p className="setting-name">{name} · {source}</p>
              <p className="setting-note">{time} 設定 · {DATE_TIME.format(row.until)} 到期</p>
            </div>
            <button type="button" className="button button-small" disabled={saving}
              aria-label={`復原「${name}」· ${source} · ${time}`} onClick={() => void undo(row.id)}>復原</button>
          </div>;
        })}
      </div>}
    </div>
  );
}

function titleFrom(name: string) {
  if (/minecraft/i.test(name)) return "mc";
  if (/apex legends/i.test(name)) return "apex";
  if (/destiny 2|天命 ?2/i.test(name)) return "d2";
  if (/star rail|星穹[鐵铁]道/i.test(name)) return "hsr";
  if (/genshin|原神/i.test(name)) return "genshin";
  return "";
}

function outcomeOf({ outcome, debug }: Look): string {
  switch (outcome.kind) {
    case "said":
    case "deferred":
    case "failed":
      return outcome.text;
    case "quiet":
      return filtered(debug) ?? reasons[debug?.report.decision ?? "legacy"] ?? "未取得詳細原因";
    case "unchanged":
      return "畫面變化很小，已更新預覽，未送模型";
  }
}

export function WatchSection({ values }: { values: Settings }) {
  const [windows, setWindows] = useState<Awaited<ReturnType<typeof gameWindows>>>([]);
  const [choosing, setChoosing] = useState(false);
  const [choice, setChoice] = useState("");
  const [watch, setSaved] = useState(values.watch);
  const [model, setModel] = useState(values.watch.model);
  const [look, setLook] = useState<Look | null>(null);
  const paused = usePrivacy(state => state.paused);
  const device = useLoki(state => state.welcome?.device_id);
  const rejected = useRef<string | null>(null);
  const discard = useCallback((id: string) => {
    rejected.current = id;
    setLook(previous => previous?.feedback_id === id ? null : previous);
  }, []);
  const showLatest = (next: Look | null) => {
    if (usePrivacy.getState().paused || next?.feedback_id === rejected.current) return;
    setLook((previous) => (previous && (!next || previous.at > next.at)) ? previous : next);
  };
  const [isLooking, setLooking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [seconds, setSeconds] = useState(0);
  const micStatus = useGameMic((s) => s.status);
  const local = !!watch.local_vision;
  const lively = watch.lively !== false;
  const managed = useLoki((state) => !!state.welcome?.can_configure);
  const canUseHost = values.model?.kind !== "scripted" && (values.mode !== "remote" || managed);
  const lookup = useModels(!local && canUseHost && values.model.kind === "openai_compatible" ? values.model.base_url : null, null);
  const names = lookup.state === "found" ? lookup.models.filter((name) => maySee(lookup, name)) : [];
  useEffect(() => {
    if (!isLooking) return;
    const start = Date.now();
    const timer = window.setInterval(() => setSeconds(Math.floor((Date.now()-start)/1000)), 500);
    return () => window.clearInterval(timer);
  }, [isLooking]);
  const hostName = useLoki((state) => state.welcome?.host_name ?? "");
  const isRemote = values.mode === "remote";
  const receiving = {
    service: values.model?.kind === "codex" ? "codex" : values.model?.base_url ?? "",
    host: isRemote ? values.remote_url : "",
  };
  // A yes to one server and its service is no yes to another.
  const isOnHere = ({ enabled, service, host, local_vision }: WatchSettings) =>
    enabled && (local_vision === true || !isRemote || (service === receiving.service && host === receiving.host));
  const isOn = isOnHere(watch);
  const needsWindow = !isOn && watch.game && !watch.target;
  const canEnable = local || canUseHost;

  useEffect(() => {
    setLook(null);
    if (paused) return;
    let active = true;
    const receive = (next: Look | null) => { if (active) showLatest(next); };
    void loadLastLook().then(receive);
    const following = onLooked(receive);
    return () => { active = false; void following.then(stop => stop()); };
  }, [paused, values.mode, values.remote_url, device]);

  const attempt = async (action: () => Promise<void>) => {
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem(String(error));
    }
  };
  // Leaving the field and pressing the switch are one click: the second change
  // must build on the first before it is saved.
  const latest = useRef(watch);
  const saving = useRef(Promise.resolve());
  useEffect(() => {
    latest.current = values.watch;
    setSaved(values.watch);
  }, [values.watch]);
  const change = (next: Partial<WatchSettings>) => {
    const { current } = latest;
    latest.current = { ...current, ...receiving, enabled: isOnHere(current), ...next };
    const snapshot = latest.current;
    saving.current = saving.current.then(() => attempt(async () => {
      try {
        const saved = await setWatch(snapshot);
        if (latest.current === snapshot) latest.current = saved;
        setSaved(saved);
      } catch (error) {
        if (latest.current === snapshot) latest.current = current;
        throw error;
      }
    }));
    return saving.current;
  };
  const styles = watch.commentary?.length ? watch.commentary : ["normal"];
  const toggleStyle = (style: Commentary) => {
    const current = latest.current.commentary;
    const selected: Commentary[] = current?.length ? current : ["normal"];
    const next = selected.includes(style)
      ? selected.filter((item) => item !== style)
      : [...selected, style];
    if (next.length) void change({ commentary: next });
  };
  const listGames = () => attempt(async () => setWindows(await gameWindows()));
  const picked = windows.find(([key]) => key.join(":") === choice);
  const toggleWatching = () => {
    if (!needsWindow) return void change({ enabled: !isOn });
    // An expired game handle is never permission to capture the whole desktop.
    setChoice("");
    setChoosing(!choosing);
    if (!choosing) {
      setWindows([]);
      void listGames();
    }
  };
  const startWatching = (desktop: boolean) => {
    if (!needsWindow || !canEnable || (!desktop && !picked)) return;
    setChoosing(false);
    void change(desktop
      ? { game: false, target: null, game_title: "", on_shout: false, enabled: true }
      : { target: picked![0], game_title: titleFrom(picked![1]), enabled: true });
  };
  const toggleGame = async () => {
    setChoosing(false);
    const game = !watch.game;
    await change({ game, target: null, enabled: false, on_shout: false, game_title: "" });
    if (game) await listGames();
  };
  const lookOnce = async () => {
    setSeconds(0);
    setLooking(true);
    await saving.current;
    await attempt(async () => showLatest(await lookNow()));
    setLooking(false);
  };

  return (
    <>
      <section className="settings-section" aria-labelledby="watch-heading">
        <h3 className="settings-heading" id="watch-heading">
          看螢幕
        </h3>
        <div className="field">
          <span className="field-label">畫面交給誰看</span>
          <Segments role="radio" label="畫面交給誰看"
            options={[{ value: "host", label: isRemote ? "Server 模型" : "聊天服務" }, { value: "local", label: "本機 Qwen3-VL 4B" }]}
            value={local ? "local" : "host"}
            onChange={(value) => void change({ local_vision: value === "local", enabled: false })} />
          {local ? <HelperInstall job="vision">只在本機處理截圖和遊戲連拍，約需 4.5 GiB 顯存。停止使用 90 秒後釋放。</HelperInstall>
            : !canUseHost ? <p className="setting-note">目前無法使用主機看圖，可切換到本機模型。</p> : null}
        </div>
        <div className="rows">
          <div className="setting-row">
            <div>
              <p className="setting-name" id="watch-enabled">
                定時看螢幕，讓 Loki 主動搭話
              </p>
              <p className="setting-note">
                {local ? "截圖只交給這台電腦的模型，不會傳給伺服器。" : canUseHost ?
                  <>截圖會傳給{receiver(values.model, isRemote ? hostName : null)}上的 {watch.model || values.model.model}。</> :
                  "請先確認主機權限與模型。"}
              </p>
              <p className="setting-note">主動發話會等你回饋，最長 1 分鐘後存入側欄的「主動搭話」。文字由主機保存，截圖只存在這台電腦，合計超過 1 GiB 時會從最舊的截圖開始清理，保留文字與分數。刪除對話時也會移除對應截圖。手動查看及未發話的畫面不會存入對話。</p>
            </div>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={isOn}
              disabled={!isOn && !canEnable}
              aria-describedby={needsWindow && canEnable ? "watch-scope" : undefined}
              aria-labelledby="watch-enabled"
              onClick={toggleWatching}
            />
          </div>
        </div>
        {needsWindow && canEnable && (
          <div className="field">
            <p id="watch-scope" className="setting-note">遊戲吐槽尚未指定視窗。重新啟動後要再選一次。按上方開關選擇查看範圍。</p>
            {choosing && (
              <div className="field" role="group" aria-label="選擇查看範圍">
                <label htmlFor="watch-game-choice" className="field-label">只看指定的遊戲視窗</label>
                <select id="watch-game-choice" className="input" value={choice} onChange={event => setChoice(event.target.value)}>
                  <option value="">選擇視窗</option>
                  {windows.map(([key, title]) => <option key={key.join(":")} value={key.join(":")}>{title}</option>)}
                </select>
                <div className="settings-actions">
                  <button className="button button-small" type="button" onClick={() => void listGames()}>重新整理</button>
                  <button className="button button-key button-small" type="button" disabled={!picked} onClick={() => startWatching(false)}>開啟遊戲查看</button>
                </div>
                <p className="setting-note">選擇整個桌面會關閉遊戲吐槽，讓上方指定的模型看到桌面上的其他視窗。</p>
                <div className="settings-actions">
                  <button className="button button-small" type="button" onClick={() => startWatching(true)}>改看整個桌面並開啟</button>
                  <button className="button button-small" type="button" onClick={() => setChoosing(false)}>取消</button>
                </div>
              </div>
            )}
          </div>
        )}
        {problem && <p className="settings-error" role="alert">{problem}</p>}
        {isOn && !values.avatar.shown && (
          <p className="setting-note">桌面角色隱藏時不會看螢幕，請到「主題」開啟</p>
        )}
        <div className="settings-form">
          <div className="rows">
            <SwitchRow isDisabled={isLooking} name="主動一點" note={watch.game ? "即使沒有驚呼，也會約每 10 秒查看遊戲變化。" : local ? "畫面有變化時更常主動找話題。" : "主動留意進展和能幫忙的地方。"}
              isOn={lively} onToggle={() => void change({ lively: !lively })} />
            <RemarkMemory canManage={!isRemote || managed} />
          </div>
          {isDesktop && <RemarkPreferences key={JSON.stringify([values.mode, values.remote_url, device])} onWrong={discard} />}
          <label className="field">
            <span className="field-label">主動搭話門檻</span>
            <select aria-label="主動搭話門檻" className="input" value={watch.threshold ?? "auto"}
              disabled={isLooking}
              onChange={(e) => void change({ threshold: e.target.value === "auto" ? null : Number(e.target.value) })}>
              <option value="auto">跟隨「主動一點」 · 目前 {lively ? 4 : 7} 分</option>
              {Array.from({ length: 11 }, (_, score) => (
                <option key={score} value={score}>{score} 分{score === 0 ? " · 最常開口" : score === 10 ? " · 只說滿分" : ""}</option>
              ))}
            </select>
            <span className="field-note">分數達到門檻就能搭話。分數愈低愈常開口，重複、過期或不確定的內容仍會略過。連線模式請同步更新 Server。</span>
          </label>
          <div className="field">
            <span className="field-label" id="commentary-label">主動搭話</span>
            <div className="commentary-options" role="group" aria-labelledby="commentary-label">
              {([
                ["normal", "偶爾說話"],
                ["helpful", "給建議"],
                ["playful", "愛吐槽"],
                ["roast", "嘴我一下"],
              ] as const).map(([style, label]) => (
                <label key={style}>
                  <input
                    type="checkbox"
                    checked={styles.includes(style)}
                    disabled={styles.length === 1 && styles.includes(style)}
                    onChange={() => toggleStyle(style)}
                  />
                  {label}
                </label>
              ))}
            </div>
            <p className="setting-note">可複選，至少保留一項。Loki 每次會挑一種適合畫面的方式搭話。</p>
          </div>
          <div className="setting-row">
            <div>
              <p className="setting-name" id="game-mode">遊戲吐槽</p>
              <p className="setting-note">只看選定的前景視窗，切走即暫停，重啟後需重新選擇。{lively || watch.on_shout ? "在記憶體保留約 2.4 秒的畫面，選三張分析。" : "每次在 1.3 秒內取樣，選三張分析。"}{local ? "本機分開看三張圖。" : "傳給主機的是一張連拍拼圖。"}</p>
            </div>
            <button type="button" className="switch" role="switch" aria-checked={!!watch.game}
              aria-labelledby="game-mode" onClick={() => void toggleGame()} />
          </div>
          {watch.game && (
            <div className="field">
              <label className="field-label" htmlFor="game-window">遊戲視窗</label>
              <button type="button" className="button button-small"
                onClick={() => void listGames()}>
                重新整理視窗清單
              </button>
              <select id="game-window" className="input"
                value={watch.target?.join(":") ?? ""}
                onChange={(event) => {
                  const selected = windows.find(([key]) => key.join(":") === event.target.value);
                  void change({ target: selected?.[0] ?? null, game_title: titleFrom(selected?.[1] ?? ""), enabled: false });
                }}>
                <option value="">選擇後再開啟定時查看</option>
                {watch.target && !windows.some(([key]) => key.join(":") === watch.target?.join(":")) && (
                  <option value={watch.target.join(":")}>已選取視窗 · {watch.target[0]}</option>
                )}
                {windows.map(([key, title]) => (
                  <option key={key.join(":")} value={key.join(":")}>{title}</option>
                ))}
              </select>
              <label className="field-label" htmlFor="game-title">辨識遊戲</label>
              <select className="input" id="game-title" value={watch.game_title ?? ""}
                onChange={(e) => void change({ game_title: e.target.value })}>
                <option value="">通用遊戲</option>
                {games.map(([id, title]) => <option key={id} value={id}>{title}</option>)}
              </select>
              {(watch.game_title === "hsr" || watch.game_title === "genshin") && (
                <p className="setting-note">抽卡時優先看揭曉和十連結果。開啟「主動一點」並停在結算頁，或開啟「驚呼時查看」讓 Loki 在你出聲時看結果。</p>
              )}
              <div className="rows">
                <SwitchRow isDisabled={isLooking} name="驚呼時查看" note="使用麥克風的音量和人聲特徵，聲音不會上傳或存檔。切離遊戲時停止。"
                  isOn={!!watch.on_shout} onToggle={() => void change({ on_shout: !watch.on_shout })} />
              </div>
              <p className="setting-note">{watch.on_shout && micStatus ? micStatus :
                "選取遊戲並開啟定時查看後切回遊戲。"}{!lively && (watch.on_shout ? "只在驚呼時分析。" : "每 15 秒查看一次。")}</p>
            </div>
          )}
          {watch.game && (lively || watch.on_shout) ?
            <div className="field">
              <span className="field-label">吐槽後休息</span>
              <Segments role="radio" label="吐槽後休息" options={[10,20,30,60,120].map((s) => ({ value: String(s), label: s + " 秒" }))}
                value={String(watch.game_cooldown ?? 20)} onChange={(v) => void change({ game_cooldown: Number(v) })} />
            </div> :
            <div className="field">
              <span className="field-label">{watch.game ? "吐槽後休息" : "間隔"}</span>
              <Segments role="radio" label="間隔" options={INTERVALS} value={String(watch.every_minutes)}
                onChange={(value) => void change({ every_minutes: Number(value) })} />
            </div>}
          {!local && canUseHost && <label className="field">
            <span className="field-label">看圖的模型</span>
            {names.length > 0 ? (
              <select className="input" value={watch.model} onChange={(e) => {
                setModel(e.target.value); void change({ model: e.target.value });
              }}>
                <option value="">沿用聊天模型（{modelLabel(lookup, values.model.model)}）</option>
                {watch.model && !names.includes(watch.model) && <option value={watch.model}>{watch.model} · 尚未確認</option>}
                {names.map((name) => <option value={name} key={name}>{modelLabel(lookup, name)}</option>)}
              </select>
            ) : (
              <input className="input data" value={model} placeholder={values.model.model} spellCheck={false}
                onChange={(e) => setModel(e.target.value)}
                onBlur={() => { if (model.trim() !== latest.current.model) void change({ model }); }} />
            )}
            <span className="field-note">留空沿用聊天模型。看圖可分析連拍，原生影片能力需另外確認。</span>
          </label>}
        </div>
      </section>
      <section className="settings-section" aria-labelledby="look-heading">
        <div className="settings-headline">
          <h3 className="settings-heading" id="look-heading">
            上次看到的畫面
          </h3>
          <button
            type="button"
            className="button button-small"
            disabled={isLooking || !!watch.game || (!local && !canUseHost)}
            title={watch.game ? "請切回遊戲，等待定時查看" : undefined}
            onClick={() => void lookOnce()}
          >
            {isLooking ? `正在看 · ${seconds} 秒` : "現在看一次"}
          </button>
        </div>
        {isLooking && <p role="status" className="setting-note">正在等待{local ? "本機模型" : isRemote ? "伺服器" : "主機"}回覆，手動查看不受評分門檻限制。</p>}
        {!paused && !isLooking && look && (
          <figure className="look">
            {look.picture && <img src={look.picture} alt={look.outcome.kind === "unchanged" ? "本次擷取的畫面，未送模型" : "傳給模型的截圖"} />}
            <figcaption>
              <span className={look.outcome.kind === "failed" ? "settings-error" : undefined}>
                {outcomeOf(look)}
              </span>
              <span className="setting-note">
                {TIME.format(look.at)} · {(look.took_ms / 1000).toFixed(1)} 秒
              </span>
            </figcaption>
            <Rating look={look} />
            <Diagnostics look={look} />
            {!!look.debug?.ratings?.length && <details className="look-debug">
              <summary>近期自動評分 · 最近 {look.debug.ratings.length} 次</summary>
              {look.debug.ratings.map((entry) => (
                <div key={entry.at} className="rating-row">
                  <time>{new Date(entry.at).toLocaleTimeString("zh-TW", { hour12: false })}</time>
                  <span>{entry.score == null ? "未評分" : `${entry.score}/10 · 門檻 ${entry.threshold ?? "未知"}`}</span>
                  <span>{filtered(entry) ?? reasons[entry.decision] ?? "無判定"}</span>
                </div>
              ))}
            </details>}
          </figure>
        )}
      </section>
    </>
  );
}
