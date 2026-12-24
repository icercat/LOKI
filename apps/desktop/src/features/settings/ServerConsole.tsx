import { useState, type FormEvent } from "react";
import { serverCommand, type Session } from "../../lib/platform";

export function ServerConsole({ onChanged }: { onChanged(session: Session): void }) {
  const [line, setLine] = useState("");
  const [result, setResult] = useState("");
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const run = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !line.trim()) return;
    if (/\bset\s+server\.settings_device\s+/.test(line) &&
      !window.confirm("這台裝置將可以更改模型、伺服器資料夾與指令權限。確定授權嗎？")) return;
    if (/(?:^|\s)(restart|unmanage)$/.test(line.trim()) &&
      !window.confirm("重新啟動會中斷所有連線，確定繼續嗎？")) return;
    setBusy(true);
    setProblem("");
    setResult("");
    try {
      const [reply, session] = await serverCommand(line.trim());
      setResult(reply);
      if (session) onChanged(session);
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="settings-section" aria-labelledby="server-console">
      <h3 id="server-console" className="settings-heading">內建伺服器指令</h3>
      <p className="setting-note">支援 Loki 管理指令，可省略 loki-server 前綴。輸入 help 列出指令。</p>
      <p className="setting-note">先在「其他裝置」新增並配對，再貼上該裝置的授權指令。授權後輸入 restart 套用。</p>
      <form className="settings-form" onSubmit={(event) => void run(event)}>
        <label className="field">
          <span className="field-label">伺服器指令</span>
          <input className="input data" value={line} spellCheck={false} autoComplete="off"
            onChange={(event) => setLine(event.target.value)} placeholder="device list" disabled={busy} />
        </label>
        <div className="settings-actions">
          <button className="button button-key" disabled={busy || !line.trim()}>執行</button>
          {["status", "device list", "restart", "device unmanage"].map((example) => (
            <button type="button" className="button button-small" disabled={busy}
              key={example} onClick={() => setLine(example)}>{example}</button>
          ))}
        </div>
      </form>
      {result && <pre className="data" role="status" style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", userSelect: "text" }}>{result}</pre>}
      {problem && <p className="settings-error" role="alert">{problem}</p>}
    </section>
  );
}
