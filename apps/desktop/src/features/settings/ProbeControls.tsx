import { useEffect, useRef, useState } from "react";
import { tags, type Lookup } from "./useModels";

interface Props {
  lookup: Lookup;
  model: string;
  names: readonly string[];
  embedding?: boolean;
}

export function ProbeControls({ lookup, model, names, embedding = false }: Props) {
  const [progress, setProgress] = useState("");
  const [error, setError] = useState("");
  const [stopping, setStopping] = useState(false);
  const run = useRef<AbortController | null>(null);
  const scope = lookup.state === "found" ? lookup.scope : undefined;
  useEffect(() => {
    setProgress("");
    setStopping(false);
    setError("");
    return () => {
      run.current?.abort();
      run.current = null;
    };
  }, [scope]);
  if (lookup.state !== "found" || !lookup.probe || !names.length) return null;
  const probe = lookup.probe;
  const selection = lookup.measured?.get(model);
  const ready = (name: string) => !!name && names.includes(name) && !lookup.info?.[name]?.error;
  const available = names.filter(ready);
  const start = async (models: readonly string[]) => {
    if (run.current || !models.length) return;
    const controller = new AbortController();
    run.current = controller;
    setError("");
    try {
      for (const [index, name] of models.entries()) {
        if (controller.signal.aborted) break;
        setProgress(`實測中 ${index + 1} / ${models.length} · ${name}`);
        const declared = lookup.info?.[name]?.capabilities ?? [];
        const vectors = embedding || (declared.includes("embedding") && !declared.includes("completion"));
        await probe(name, vectors);
      }
    } catch (problem) {
      if (run.current === controller) setError(String(problem));
    } finally {
      if (run.current === controller) {
        run.current = null;
        setProgress("");
        setStopping(false);
      }
    }
  };
  return (
    <div className="model-probe">
      <div className="settings-actions">
        <button className="button button-small" type="button"
          disabled={!ready(model) || !!progress || lookup.pending}
          onClick={() => void start([model])}>實測這個模型</button>
        {progress ? (
          <button className="button button-small" type="button" disabled={stopping}
            onClick={() => { run.current?.abort(); setStopping(true); }}>
            {stopping ? "等目前模型完成" : "測完這個就停止"}
          </button>
        ) : available.length > 1 && (
          <button className="button button-small" type="button" disabled={lookup.pending}
            onClick={() => void start(available)}>依序實測 {available.length} 個模型</button>
        )}
      </div>
      <p className="setting-note">「宣告」來自目前的服務。「實測」只列答對的項目，結果保留到關閉 Loki。{embedding
        ? "使用兩句測試文字檢查向量。"
        : "測試只用合成素材，工具呼叫不會執行。"}可能載入模型、占用顯存或產生 API 費用。</p>
      {lookup.info?.[model]?.error && <p className="settings-error">服務讀不到這個模型，請檢查模型檔案和權限。</p>}
      {progress && <p className="setting-note" role="status">{progress}</p>}
      {error && <p className="settings-error" role="alert">{error}</p>}
      {selection && <div className="setting-note">
        <div>本次通過　{selection.verified.map((c) => tags[c] ?? c).join("、") || "尚無"} · {(selection.elapsed_ms / 1000).toFixed(1)} 秒</div>
        {Object.entries(selection.issues).map(([cap, issue]) => (
          <div key={cap}>{tags[cap] ?? cap} 尚未確認 · {issue}</div>
        ))}
      </div>}
    </div>
  );
}
