import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { SwitchRow } from "./SwitchRow";

type Mode = "off" | "main" | "avatar" | "unsupported";

export function StartupSection() {
  const [mode, setMode] = useState<Mode | null>(null);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");
  const [attempt, retry] = useState(0);

  useEffect(() => {
    let active = true;
    setBusy(true);
    setError("");
    void invoke<Mode>("startup_mode").then(
      (next) => { if (active) setMode(next); },
      (reason) => { if (active) setError(String(reason)); },
    ).finally(() => { if (active) setBusy(false); });
    return () => { active = false; };
  }, [attempt]);

  const choose = async (next: Mode) => {
    setBusy(true);
    setError("");
    try { setMode(await invoke<Mode>("set_startup", { mode: next })); }
    catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  };

  return (
    <section className="settings-section">
      <h3 className="settings-heading">開機啟動</h3>
      <p className="setting-note">只影響這台電腦目前的 Windows 使用者。</p>
      {busy && !mode && <p role="status">正在讀取啟動設定…</p>}
      {error && <div role="alert" className="settings-error">
        {error} <button type="button" className="button button-small" onClick={() => retry(attempt + 1)}>重新讀取</button>
      </div>}
      {mode === "unsupported" && <p className="setting-note">此系統目前不支援開機啟動。</p>}
      {mode && mode !== "unsupported" && (
        <div className="rows">
          <SwitchRow name="開機時啟動 Loki" note="登入 Windows 後自動啟動"
            isOn={mode !== "off"} isDisabled={busy} onToggle={() => void choose(mode === "off" ? "main" : "off")} />
          <SwitchRow name="只顯示桌面角色" note="登入時隱藏主介面，從角色右鍵選單或系統匣開啟。"
            isOn={mode === "avatar"} isDisabled={busy || mode === "off"} onToggle={() => void choose(mode === "avatar" ? "main" : "avatar")} />
        </div>
      )}
    </section>
  );
}
