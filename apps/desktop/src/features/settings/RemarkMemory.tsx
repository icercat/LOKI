import { useEffect, useState } from "react";
import { useLoki } from "../../state/store";
import { serverCall } from "./HostForms";
import { SwitchRow } from "./SwitchRow";

type Preference = { enabled: boolean; available: boolean };

async function preference(previous?: boolean): Promise<Preference> {
  const change = previous === undefined ? null : { previous, enabled: !previous };
  const saved = await serverCall<Preference>("remark_memory", change);
  if (typeof saved?.enabled !== "boolean" || typeof saved.available !== "boolean") {
    throw new Error("請將 Server 更新至 0.3.12 或更新版本。");
  }
  return saved;
}

export function RemarkMemory({ canManage }: { canManage: boolean }) {
  const welcome = useLoki((state) => state.welcome);
  const [saved, setSaved] = useState<Preference | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    setSaved(null);
    setError("");
    if (!canManage || !welcome) return;
    let current = true;
    void preference().then(
      (value) => { if (current) setSaved(value); },
      (problem) => { if (current) setError(String(problem)); },
    );
    return () => { current = false; };
  }, [canManage, welcome, retry]);

  async function toggle() {
    if (!saved || saving) return;
    setSaving(true);
    try {
      const next = await preference(saved.enabled);
      if (useLoki.getState().welcome === welcome) setSaved(next);
    } catch (problem) {
      if (useLoki.getState().welcome === welcome) setError(String(problem));
    } finally {
      setSaving(false);
    }
  }

  const note = !canManage ? "只有主機或有管理權限的裝置可以修改。"
    : error ? "目前無法確認主機設定。"
    : !saved ? "正在讀取主機設定…"
    : !saved.available ? "請先在「記憶」開啟主機的記憶功能。"
    : "開啟後，這台主機的一般聊天可搜尋過去和之後的搭話與追問文字，不含截圖。關閉會停止收錄與引用，保留原對話和圖片。";

  return (
    <>
      <SwitchRow
        name="將主動搭話寫入長期記憶"
        note={note}
        isOn={!!saved?.enabled}
        isDisabled={!canManage || !saved || saving || !!error || (!saved.available && !saved.enabled)}
        onToggle={() => void toggle()}
      />
      {error && (
        <div className="setting-row">
          <p className="settings-error" role="alert">{error}</p>
          <button type="button" className="button button-small" onClick={() => setRetry(retry + 1)}>重新讀取</button>
        </div>
      )}
    </>
  );
}
