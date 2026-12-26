import { useEffect, useState } from "react";
import { clock } from "../../lib/format";
import { isDesktop, openDataFolder } from "../../lib/platform";
import { useTheme } from "../../lib/theme";
import { usePromptSync, syncPrompts } from "../../state/promptSync";
import { useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { SwitchRow } from "./SwitchRow";

function transportNote(url: string) {
  try {
    const { hostname, protocol } = new URL(url);
    if (hostname === "localhost" || hostname === "[::1]" || /^127(?:\.\d+){3}$/.test(hostname)) return "";
    if (protocol === "ws:") return "兩份文件會透過未加密的連線傳送，請只在可信任的網路使用。";
  } catch {
    // Never put the connection URL or credentials in the settings page.
  }
  return "兩份文件會透過目前的連線傳到遠端伺服器。";
}

function ServerSync({ host, url }: { host: string; url: string }) {
  const { enabled, busy, status, message, backup, updatedAt } = usePromptSync();
  const conflict = status === "conflict";
  const unsupported = status === "unsupported";
  const problem = !busy && (conflict || unsupported || status === "error");
  const transport = transportNote(url);
  const summary = {
    idle: enabled ? "等待下次檢查" : "自動同步已關閉",
    ok: "已同步",
    conflict: "伺服器上的文件已變更，自動同步已暫停。",
    unsupported: "請將伺服器更新至 0.3.17 或更新版本。",
    error: "同步失敗，請檢查連線後再試。",
  };

  const feedback = unsupported && !message.includes("0.3.17")
    ? `${message} ${summary.unsupported}`.trim()
    : message || summary[status];

  const overwrite = () => {
    if (window.confirm(
      `確定以這台電腦的版本取代${host}的 personality.md 和 system_prompt.md？\n伺服器會先備份這兩份文件。變更會影響所有連線裝置。`,
    )) void syncPrompts("overwrite");
  };

  return (
    <div className="settings-form">
      <div className="rows">
        <SwitchRow
          name={`自動同步到${host}`}
          note="開啟後立即以這台電腦的版本同步，之後每輪對話前都會比對。伺服器會先備份再取代兩份文件，影響所有連線裝置。"
          isOn={enabled}
          isDisabled={busy || (unsupported && !enabled)}
          onToggle={() => void syncPrompts(enabled ? "disable" : "enable")}
        />
        <p className="setting-note">本機若沒有 system_prompt.md，同步時會清空伺服器的額外指示。{transport}</p>
        <div className="setting-row">
          <div>
            <p className={problem ? "settings-error" : "setting-name"} role={problem ? "alert" : "status"}>
              {busy ? "正在處理同步…" : feedback}
            </p>
            {updatedAt !== null && <p className="setting-note">上次更新　{clock(updatedAt)}</p>}
            {backup && <p className="setting-note">上次備份　<bdi className="data">{backup}</bdi></p>}
          </div>
          {conflict ? (
            <button type="button" className="button button-small button-danger" disabled={busy || !enabled} onClick={overwrite}>
              以這台電腦的版本取代
            </button>
          ) : (
            <button type="button" className="button button-small" disabled={busy || !enabled || unsupported}
              onClick={() => void syncPrompts("now")}>
              立即同步
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

export function PromptSyncSection() {
  const theme = useTheme(state => state.theme);
  const session = useLoki(state => state.session);
  const admin = useLoki(state => state.welcome?.can_configure);
  const hostName = useLoki(state => state.welcome?.host_name);
  const [folderError, setFolderError] = useState(false);
  const embedded = session?.mode === "embedded";
  const allowed = embedded || admin === true;

  useEffect(() => {
    if (isDesktop && session && allowed) void syncPrompts("inspect");
  }, [session, theme, allowed, hostName]);

  if (!isDesktop || !session) return null;
  const host = hostName ? `「${hostName}」` : "伺服器";
  const openFolder = () => {
    setFolderError(false);
    void openDataFolder().catch(() => setFolderError(true));
  };

  return (
    <section className="settings-section" aria-labelledby="prompt-sync-heading">
      <div className="settings-headline">
        <h3 className="settings-heading" id="prompt-sync-heading">個性與系統提示詞</h3>
        {allowed && (
          <button type="button" className="button button-small" onClick={openFolder}>
            <Icon name="folder" size={16} />
            開啟本機資料夾
          </button>
        )}
      </div>
      {!allowed ? (
        <p className="setting-note">{admin === false
          ? `同步到${host}需要伺服器管理權限。請先在伺服器上授權這台裝置。`
          : "連線後才能確認這台裝置的同步權限。"}</p>
      ) : (
        <>
          <div className="field">
            <p className="setting-note">
              {theme.built_in ? "在本機資料夾編輯 personality.md 可調整個性。"
                : "按目前主題的「編輯」修改「個性」，留白時使用本機資料夾的 personality.md。"}
              其他指示可寫在同一資料夾的 system_prompt.md（選用）。
            </p>
            {folderError && <p role="alert" className="settings-error">無法開啟本機資料夾，請再試一次。</p>}
            {embedded && <p className="setting-note">內建伺服器會在每輪對話前自動重新讀取目前主題的個性與額外指示。</p>}
          </div>
          {!embedded && <ServerSync host={host} url={session.url} />}
        </>
      )}
    </section>
  );
}
