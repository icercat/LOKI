import { useState } from "react";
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
        </>
      )}
      {problem && <p className="settings-error" role="alert">{problem}</p>}
    </section>
  );
}
