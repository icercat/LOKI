import type { WatchSettings } from "../../lib/platform";
import { type Reading, type StressModel, useStress } from "../../state/stress";
import { Meter } from "../../ui/Meter";
import "./stress.css";

const PHASE = {
  idle: "尚未開始", starting: "正在啟動", running: "測試中", waiting: "等待連線",
  stopping: "正在停止", stopped: "已停止", failed: "未完成",
};
const STATE = {
  queued: "排隊中", loading: "載入中", ready: "已載入",
  failed: "載入失敗", skipped: "已略過", evicted: "已移出顯示記憶體",
};
const SOURCE = { ollama: "Ollama", process: "程序", delta: "載入差額估算" };
const number = new Intl.NumberFormat("zh-TW", { maximumFractionDigits: 2 });

function memory(mb: number | null | undefined, missing = "無資料") {
  if (mb == null || !Number.isFinite(mb) || mb < 0) return missing;
  const exact = `${number.format(mb)} MiB`;
  return mb < 1024 ? exact : `${number.format(mb / 1024)} GiB（${exact}）`;
}

function ModelRow({ model }: { model: StressModel }) {
  const { name, state, role, detail, vram_mb, source } = model;
  const unavailable = state === "failed" || state === "skipped" || state === "evicted";
  return (
    <li className="stress-model">
      <div>
        <p className="setting-name">{name || "未指定模型"}</p>
        <p className="setting-note">{role} · <span data-state={state}>{STATE[state]}</span></p>
      </div>
      <div className="stress-amount">
        <p>{memory(vram_mb, "無法量測")}</p>
        {vram_mb != null && source && <p className="setting-note">{SOURCE[source]}</p>}
      </div>
      {(detail || unavailable) && (
        <p className="setting-note stress-detail">{detail || "未提供原因"}</p>
      )}
    </li>
  );
}

function Device({ name, reading }: { name: string; reading: Reading }) {
  const { phase, snapshot, message } = reading;
  const card = snapshot?.vram;
  const models = snapshot?.models ?? [];
  const ready = models.filter(model => model.state === "ready").length;
  const previous = phase === "stopped" || phase === "waiting" || phase === "failed";
  return (
    <article className="rows stress-device" aria-label={name}>
      <div className="stress-header">
        <h4 className="setting-name">{name}</h4>
        <span className="setting-note" role="status">{PHASE[phase]}</span>
      </div>
      {message && <p className="settings-error" role="alert">{message}</p>}
      {snapshot && (
        <>
          <div className="stress-board">
            {card ? (
              <>
                <div className="stress-header setting-note">
                  <span>{card.card}</span>
                  <span>已用 {number.format(card.used_mb)} / {number.format(card.total_mb)} MiB</span>
                </div>
                <Meter label={`${name}顯示記憶體用量`} value={card.used_mb} max={card.total_mb}
                  text={`${memory(card.used_mb)} / ${memory(card.total_mb)}`}
                  isTight={card.total_mb > 0 && card.used_mb >= card.total_mb * 0.92} />
              </>
            ) : <p className="setting-note">無法讀取這台電腦的 VRAM，目前沒有顯示卡資料。</p>}
            <dl className="stress-stats">
              <div><dt>{previous ? "上次可用" : "目前可用"}</dt><dd>{memory(card?.free_mb)}</dd></div>
              <div><dt>觀測最低可用</dt><dd>{memory(snapshot.min_free_mb)}</dd></div>
              <div><dt>觀測使用峰值</dt><dd>{memory(snapshot.peak_used_mb)}</dd></div>
            </dl>
          </div>
          {models.length ? (
            <>
              <p className="setting-note" role="status">
                {previous ? "最後觀測" : "模型載入進度"}　{ready} / {models.length}
                {ready < models.length && " · 模型未全數載入"}
              </p>
              <ul aria-label={`${name}模型用量`}>
                {models.map(model => <ModelRow key={JSON.stringify([model.role, model.name])} model={model} />)}
              </ul>
            </>
          ) : <p className="setting-note">沒有模型載入資料，無法判斷是否全數載入。</p>}
        </>
      )}
    </article>
  );
}

export function StressSection({ watch }: { watch?: WatchSettings }) {
  const { readings, busy, stopping, start, stop, server, embedded, canStart } = useStress(watch);
  const scope = embedded ? "本機與內建伺服器的測試結果合併顯示。"
    : server ? "同時測試本機和伺服器，兩台電腦分開計算。" : "僅測試本機。測試伺服器需要管理權限。";
  return (
    <section className="settings-section stress" aria-label="VRAM 壓力測試" data-update-busy={busy}>
      <div className="settings-headline">
        <h3 className="settings-heading">VRAM 壓力測試</h3>
        <button type="button" className={busy ? "button" : "button button-key"}
          disabled={busy ? stopping : !canStart} onClick={busy ? stop : start}>
          {stopping ? "正在停止…" : busy ? "停止測試" : "開始測試"}
        </button>
      </div>
      <p className="setting-note">{scope}載入模型可能影響遊戲效能，離開此頁會停止測試。</p>
      <Device name="本機" reading={readings.local} />
      {server && <Device name="伺服器" reading={readings.server} />}
      <p className="setting-note">
        約每 3 秒取得一次整張顯示卡的快照，可用量不保證能全部分配給新模型。
        載入差額估算會受 OBS、遊戲和其他程式影響，個別用量不宜直接相加。
      </p>
    </section>
  );
}
