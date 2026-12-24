import { useEffect, useState } from "react";
import { request, useLoki } from "../../state/store";

const sections = {
  model: "聊天模型",
  context: "對話上下文",
  memory: "記憶",
  dream: "做夢",
  reply: "回覆",
  voice: "語音",
  hearing: "聽寫",
  search: "搜尋",
  tools: "工具與檔案",
  commands: "執行指令",
};

export function RemoteSettings() {
  const host = useLoki((state) => state.welcome?.host_name);
  const [section, setSection] = useState("model");
  const [revision, setRevision] = useState(0);
  const [saved, setSaved] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [notice, setNotice] = useState("");
  const dirty = saved !== null && text !== saved;

  useEffect(() => {
    let active = true;
    setSaved(null);
    setText("");
    setProblem("");
    void request({ type: "settings.get", data: { section } })
      .then((answer) => {
        if (!active || answer.type !== "settings.value") return;
        setSaved(answer.data.text);
        setText(answer.data.text);
      })
      .catch(() => {
        if (active) setProblem("無法讀取伺服器設定，請確認連線與裝置權限");
      });
    return () => { active = false; };
  }, [section, revision]);

  const apply = async (restart: boolean) => {
    if (saved === null || busy) return;
    setBusy(true);
    setProblem("");
    setNotice("");
    try {
      if (restart) {
        await request({ type: "settings.restart" });
        setNotice("已要求重新啟動，連線會暫時中斷");
      } else {
        const answer = await request({ type: "settings.set", data: { section, previous: saved, text } });
        if (answer.type !== "settings.value") return;
        setSaved(answer.data.text);
        setText(answer.data.text);
        setNotice("已儲存，重新啟動伺服器後生效");
      }
    } catch (error) {
      setProblem(error instanceof Error ? error.message : "伺服器無法完成操作");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="settings-section">
      <h3 className="settings-heading">伺服器設定 · {host}</h3>
      <p className="setting-note">變更會影響所有連線裝置。請用 api_key_env 指定伺服器上的金鑰名稱。</p>
      <label className="field">
        <span className="field-label">設定區段</span>
        <select className="input" disabled={busy || dirty} value={section} onChange={(event) => {
          setSection(event.target.value);
          setNotice("");
        }}>
          {Object.entries(sections).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
        </select>
      </label>
      <label className="field">
        <span className="field-label">[{section}] 內容（TOML）</span>
        <textarea className="input data" rows={10} style={{ height: "auto" }} spellCheck={false}
          value={text} disabled={busy || saved === null} onChange={(event) => {
            setText(event.target.value);
            setNotice("");
          }} />
      </label>
      <div className="settings-actions">
        <button className="button" disabled={busy} onClick={() => {
          setRevision(revision + 1);
          setNotice("");
        }}>{dirty ? "放棄修改並重讀" : "重新讀取"}</button>
        <button className="button button-key" disabled={busy || !dirty} onClick={() => void apply(false)}>儲存到伺服器</button>
        <button className="button" disabled={busy || dirty || saved === null} onClick={() => {
          if (window.confirm("重新啟動會中斷所有裝置的連線，確定要繼續嗎？")) void apply(true);
        }}>重新啟動伺服器</button>
      </div>
      {problem && <p className="settings-error" role="alert">{problem}</p>}
      {notice && <p className="setting-note" role="status">{notice}</p>}
    </section>
  );
}
