import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { isDesktop } from "../../lib/platform";
import { RequestError } from "../../lib/socket";
import { request, useLoki } from "../../state/store";

const MAX_MB = 1_048_576;
type Command = { op: "read" } | { op: "save"; previous: number; reserve_mb: number };
type Snapshot = { reserve_mb: number; free_mb: number | null; reason: string | null };

function valid(mb: number) {
  return Number.isInteger(mb) && mb >= 0 && mb <= MAX_MB;
}

async function run(server: boolean, value: Command): Promise<Snapshot> {
  if (!server) return invoke<Snapshot>("vram_budget", { value });
  const response = await request({ type: "settings.form", data: { action: "vram_budget", value } });
  const data = response.type === "settings.form" ? response.data.value as Snapshot | null : null;
  if (!data || !valid(data.reserve_mb) ||
      (data.free_mb !== null && !(Number.isInteger(data.free_mb) && data.free_mb >= 0)) ||
      (data.reason !== null && typeof data.reason !== "string")) {
    throw new Error("Unsupported budget response");
  }
  return data;
}

function Reserve({ name, server = false }: { name: string; server?: boolean }) {
  const session = useLoki(state => server ? state.session : null);
  const welcome = useLoki(state => server ? state.welcome : null);
  const [saved, setSaved] = useState<Snapshot | null>(null);
  const [text, setText] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const amount = Number(text);
  const invalid = !/^\d+$/.test(text) || !valid(amount);
  const dirty = saved !== null && text !== String(saved.reserve_mb);

  const apply = useCallback(async (command: Command) => {
    // A new pairing can reuse the same URL. Never submit a draft to a
    // replacement connection or show a late response from the previous one.
    const current = () => {
      const state = useLoki.getState();
      return !server || (state.session === session && state.welcome === welcome && state.link === "online");
    };
    if (!current()) return;
    setPending(true);
    setError("");
    try {
      const result = await run(server, command);
      if (!current()) return;
      setSaved(result);
      setText(String(result.reserve_mb));
    } catch (problem) {
      if (!current()) return;
      const message = problem instanceof Error ? problem.message : problem;
      if (problem instanceof RequestError && ["busy", "timeout", "offline"].includes(problem.code)) {
        setError("伺服器暫時忙碌或未連線，請稍後重新讀取。");
      } else if (message === "VRAM 預留設定已變更，請重新讀取。") {
        setError(message);
      } else {
        setError(server ? "無法確認伺服器的預留設定。請確認版本與管理權限，再重新讀取。"
          : "無法確認本機的預留設定。請檢查資料夾權限，再重新讀取。");
      }
    } finally {
      if (current()) setPending(false);
    }
  }, [server, session, welcome]);

  useEffect(() => {
    setSaved(null);
    setText("");
    void apply({ op: "read" });
  }, [apply]);

  return (
    <div className="rows" role="group" aria-label={name}>
      <div className="setting-row">
        <div>
          <p className="setting-name">{name}</p>
          {saved && (
            <p role="status" className="setting-note">
              {saved.reserve_mb === 0 ? "已關閉" : `預留門檻 ${saved.reserve_mb} MiB`} · {saved.reason ??
                (saved.free_mb === null ? "無法量測可用 VRAM，不會因此暫緩工作。" : `讀取時可用 ${saved.free_mb} MiB`)}
            </p>
          )}
          {pending && <p className="setting-note" role="status">正在更新預留設定…</p>}
          {error && <p role="alert" className="settings-error">{error}</p>}
        </div>
        <button type="button" className="button button-small" disabled={pending}
          onClick={() => void apply({ op: "read" })}>{dirty ? "放棄修改並重讀" : "重新讀取"}</button>
      </div>
      {saved && (
        <div className="setting-row">
          <label className="field">
            <span className="field-label">{name}預留量（MiB）</span>
            <input type="number" className="input" min={0} max={MAX_MB} step={1} value={text}
              disabled={pending} aria-invalid={invalid} onChange={event => setText(event.target.value)} />
            {invalid && <span className="settings-error" role="alert">請輸入 0 到 1,048,576 之間的整數。</span>}
          </label>
          <button type="button" className="button button-key" disabled={pending || invalid || !dirty}
            onClick={() => void apply({ op: "save", previous: saved.reserve_mb, reserve_mb: amount })}>
            儲存{name}預留量
          </button>
        </div>
      )}
    </div>
  );
}

export function VramBudgetSection() {
  const [open, setOpen] = useState(false);
  const embedded = useLoki(state => state.session?.mode === "embedded");
  const manage = useLoki(state => state.link === "online" && (state.session?.mode === "embedded"
    ? state.welcome?.owner === true : state.session?.mode === "remote" && state.welcome?.can_configure === true));

  return (
    <section className="settings-section" aria-label="遊戲 VRAM 預留">
      <div className="settings-headline">
        <h3 className="settings-heading">遊戲 VRAM 預留</h3>
        <button type="button" className="button button-small" aria-expanded={open}
          onClick={() => setOpen(!open)}>{open ? "收合" : "設定預留量"}</button>
      </div>
      <p className="setting-note">
        預設為 0（關閉）。可用量低於門檻時，本機會暫緩自動截圖，伺服器會暫緩自動看圖、遊戲講評與記憶整理。
        背景工作稍後會自動重試。手動看圖、聊天與壓力測試不受影響。
      </p>
      {open && (
        <div className="settings-form">
          {isDesktop && <Reserve name="本機" />}
          {manage ? <Reserve name={embedded ? "內建伺服器" : "伺服器"} server />
            : <p className="setting-note">請連上內建伺服器，或使用有管理權限的裝置調整伺服器預留量。</p>}
        </div>
      )}
    </section>
  );
}
