import { useRemoteForms } from "./HostForms";
import { CopyButton } from "../../ui/CopyButton";
import type { CodexLink } from "./useCodex";

const INSTALL = navigator.userAgent.includes("Windows")
  ? 'powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex"'
  : "curl -fsSL https://chatgpt.com/codex/install.sh | sh";

/** What is still missing before Codex can be used, and how to get there. */
export function CodexLogin({ link }: { link: CodexLink }) {
  const remote = useRemoteForms();
  if (remote && link.status?.state !== "ready") {
    return (
      <div className="codex">
        <p className="setting-note">請在伺服器安裝 Codex 並執行 codex login 完成登入。</p>
        {link.problem && <p className="settings-error">{link.problem}</p>}
        <button className="button" type="button" onClick={link.check}>重新檢查伺服器</button>
      </div>
    );
  }
  const { status, isWaiting, problem, check, signIn } = link;
  return (
    <div className="codex">
      {problem ? (
        <Problem text={problem} />
      ) : (
        status === null && <p className="setting-note">尋找 Codex…</p>
      )}
      {status?.state === "failed" && <Problem text={`Codex 沒有回應：${status.detail}`} />}
      {status?.state === "no_program" && (
        <div className="token">
          <p className="setting-name">這台電腦還沒有 Codex，執行這行指令安裝</p>
          <code>{INSTALL}</code>
          <div>
            <CopyButton label="複製指令" text={INSTALL} />
          </div>
        </div>
      )}
      {status?.state === "ready" && <p className="setting-note">已用 ChatGPT 帳號登入</p>}
      {status?.state === "signed_out" && (
        <div className="codex-step">
          <button type="button" className="button button-key" onClick={signIn}>
            {isWaiting ? "重新開啟登入頁面" : "用 ChatGPT 登入"}
          </button>
          {isWaiting && <p className="setting-note">在瀏覽器完成登入，這裡會自動繼續</p>}
        </div>
      )}
      {(status?.state === "no_program" || status?.state === "failed") && (
        <div>
          <button type="button" className="button" onClick={check}>
            重新檢查
          </button>
        </div>
      )}
    </div>
  );
}

function Problem({ text }: { text: string }) {
  return (
    <p className="settings-error" role="alert">
      {text}
    </p>
  );
}
