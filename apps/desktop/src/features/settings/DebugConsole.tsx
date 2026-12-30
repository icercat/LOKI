import { useEffect, useState } from "react";
import { version } from "../../../package.json";
import { gpuReport, type GpuReport } from "../../lib/platform";
import { clearDiagnostics, EVENT_LIMIT, LINK_LABELS, useDiagnostics } from "../../state/diagnostics";
import { openConversation, useLoki } from "../../state/store";
import { isFinished } from "../../state/reduce";
import { CopyButton } from "../../ui/CopyButton";
import { useCharacterMotion } from "../../ui/motion";
import "./debug.css";

const clock = new Intl.DateTimeFormat("zh-TW", {
  hourCycle: "h23", hour: "2-digit", minute: "2-digit", second: "2-digit",
});

const issues = new Map([
  ["directx_unavailable", "無法讀取 DirectX 顯卡資料"],
  ["wmi_unavailable", "無法連線至 Windows 管理服務"],
  ["gpu_counters_unavailable", "Windows 顯卡效能計數器無法使用"],
  ["no_matching_adapter", "沒有可配對專用顯存容量與用量的顯卡"],
]);

function memory(card: { used_mb: number; total_mb: number }) {
  return `${Number(card.used_mb)} / ${Number(card.total_mb)} MiB`;
}

export function DebugConsole() {
  const { reduced, always } = useCharacterMotion();
  const motion = [reduced ? "系統要求減少動畫" : "系統允許動畫",
    always ? "角色動畫獨立開啟" : "角色跟隨系統"].join(" · ");
  const link = useLoki(s => s.link);
  const remote = useLoki(s => s.session?.mode === "remote");
  const status = useLoki(s => s.status);
  const openId = useLoki(s => s.openId);
  const active = useLoki(s => s.turns.some(turn => !isFinished(turn.status)));
  const events = useDiagnostics();
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [loading, setLoading] = useState(false);
  const [gpu, setGpu] = useState<GpuReport | null>(null);
  useEffect(() => {
    let current = true;
    gpuReport().then(
      report => { if (current) setGpu(report); },
      () => { if (current) setGpu({ windows: [], nvml: null, problem: "gpu_query_failed" }); },
    );
    return () => { current = false; };
  }, [refresh]);

  const reload = async () => {
    if (!openId || loading || active || link !== "online") return;
    setLoading(true);
    try { await openConversation(openId); }
    finally { setLoading(false); }
  };

  const hostVersion = status?.version && /^\d+\.\d+\.\d+$/.test(status.version) ? `v${status.version}` : "未知版本";
  const connection = `本機 v${version} · ${remote ? "遠端主機" : "內建主機"} ${hostVersion} · ${LINK_LABELS[link]}`;
  const cards = [
    ...(gpu?.nvml ? [{ source: "NVML", ...gpu.nvml }] : []),
    ...(gpu?.windows ?? []).map(card => ({ source: "Windows", ...card })),
  ];
  const issue = gpu?.problem ? issues.get(gpu.problem) ?? "本機顯卡查詢失敗" : null;
  const server = remote && link === "online" ? status?.vram : null;
  const visible = errorsOnly ? events.filter(event => event.kind === "異常") : events;
  // Keep remote names, addresses, error details and identifiers out of the clipboard.
  const report = [
    connection,
    motion,
    ...cards.map(card => `${card.source} · ${card.card} · ${memory(card)}`),
    ...(issue ? [issue] : []),
    ...(server ? [`遠端主機 · ${memory(server)}`] : []),
    ...visible.map(event => `${clock.format(event.at)} [${event.kind}] ${event.summary}`),
  ].join("\n");

  return (
    <section className="settings-section diagnostics" aria-label="除錯主控台">
      <div className="settings-headline">
        <h3 className="settings-heading">Debug Console</h3>
        <CopyButton label="複製診斷摘要" text={report} />
      </div>
      <p className="setting-note">{connection} · {motion}</p>
      <div className="rows">
        <div className="setting-row">
          <h4 className="setting-name">專用顯存</h4>
          <button className="button button-small" disabled={!gpu} onClick={() => {
            setGpu(null);
            setRefresh(n => n + 1);
          }}>{gpu ? "更新本機讀數" : "讀取中…"}</button>
        </div>
        {cards.map((card, index) => (
          <div className="setting-row" key={index}>
            <div><p className="setting-name">{card.card}</p><p className="setting-note">本機 · {card.source}</p></div>
            <span className="data">{memory(card)}</span>
          </div>
        ))}
        {gpu && (issue || !cards.length) && (
          <p className="setting-row setting-note">{issue ?? "本機沒有可讀取的顯存資料"}</p>
        )}
        {remote && (
          <div className="setting-row">
            <div><p className="setting-name">{server?.card ?? "伺服器"}</p><p className="setting-note">遠端主機</p></div>
            <span className="data">{server ? memory(server) : "無資料"}</span>
          </div>
        )}
      </div>
      {gpu?.nvml && gpu.windows.length > 0 && (
        <p className="setting-note">同一張卡的 NVML 和 Windows 讀數可能不同。側欄優先使用 NVML，兩者不相加。</p>
      )}
      <div className="settings-headline">
        <h4 className="setting-name">近期事件</h4>
        <div className="settings-actions">
          <button className="button button-small" onClick={() => void reload()}
            disabled={!openId || link !== "online" || active || loading}>
            {loading ? "讀取中…" : "重新讀取對話"}
          </button>
          <button className="button button-small" aria-pressed={errorsOnly}
            onClick={() => setErrorsOnly(!errorsOnly)}>只看異常</button>
          <button className="button button-small" disabled={!events.length} onClick={clearDiagnostics}>清除</button>
        </div>
      </div>
      <ol className="diagnostic-events" aria-label="近期事件">
        {!visible.length && <li className="setting-note">{errorsOnly ? "目前沒有異常" : "尚無事件"}</li>}
        {visible.map(event => (
          <li key={event.id} data-kind={event.kind}>
            <time>{clock.format(event.at)}</time><span>{event.kind}</span>
            <span>{event.summary}</span>
          </li>
        ))}
      </ol>
      <p className="setting-note">原始回覆含格式和 UI 資料，顯示字數只算正文。選項數為已顯示／已解析。</p>
      <p className="setting-note">僅在此視窗暫存最近 {EVENT_LIMIT} 筆事件，不記錄訊息原文或連線權杖。重新讀取不會重新產生回覆。</p>
    </section>
  );
}
