import { useState } from "react";
import { useLoki } from "../../state/store";

function CommandLine({ command }: { command: string }) {
  const [feedback, setFeedback] = useState("");
  return (
    <div className="setting-row">
      <code className="data server-grant">{command}</code>
      <button type="button" className="button button-small" aria-label={"複製 " + command}
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(command);
            setFeedback("已複製");
          } catch {
            setFeedback("請手動複製");
          }
        }}>{feedback || "複製"}</button>
    </div>
  );
}

/** Only show instructions here. Granting a role must remain a host action. */
export function ServerGrant() {
  const known = useLoki(s => s.link === "online" && s.welcome?.device_id);
  const rejected = useLoki(s => s.link === "refused" && s.refusal === "unauthorized");
  // Never interpolate free-form text from a host into a shell command.
  const id = known && /^[a-zA-Z0-9][a-zA-Z0-9-]{0,63}$/.test(known) ? known : null;
  const target = id ?? "裝置ID";
  return (
    <section className="server-summary">
      <h3 className="settings-heading">伺服器管理權限</h3>
      {rejected && <p role="alert" className="settings-error">
        主機不接受目前的配對權杖。請先核對連線位址，在主機的「其他裝置」新增裝置，再把新權杖填回這台電腦。
      </p>}
      <p className="setting-note">在主機電腦開啟「設定 → 主機與裝置 → 內建伺服器指令」，逐行執行。第一行會列出裝置 ID 與名稱。</p>
      <p className="setting-note">{id ? "第二行已填入這台裝置的 ID。請先核對名稱。" :
        "第二行請把「裝置ID」換成清單中這台電腦的 ID，請勿填入配對權杖。"}重新啟動主機會暫時中斷所有連線。</p>
      <CommandLine command="device list" />
      <CommandLine key={target} command={"config set server.settings_device " + target} />
      <CommandLine command="restart" />
      <details>
        <summary className="setting-name">舊版獨立 Server 的 PowerShell 指令</summary>
        <p className="setting-note">在 loki-server.exe 所在資料夾執行，沿用原本的資料目錄。</p>
        <CommandLine command={".\\loki-server.exe device list"} />
        <CommandLine key={target} command={'.\\loki-server.exe config set server.settings_device "' + target + '"'} />
        <CommandLine command={".\\loki-server.exe restart"} />
      </details>
    </section>
  );
}
