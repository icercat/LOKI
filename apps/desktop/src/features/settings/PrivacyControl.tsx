import { useState } from "react";
import { setPrivacy, usePrivacy } from "../../state/privacy";

export function PrivacyControl() {
  const { epoch, paused, shortcut, saved } = usePrivacy();
  const [problem, setProblem] = useState("");
  if (epoch < 0) return null;
  return (
    <section className="settings-section" aria-label="隱私暫停">
      <h3 className="settings-heading">隱私暫停</h3>
      <div className="rows">
        <div className="setting-row">
          <div>
            <p className="setting-name">{shortcut ? "Scroll Lock" : "隱私暫停開關"}</p>
            <p className="setting-note">
              {shortcut ? "按一次暫停，再按一次恢復。" : "Scroll Lock 無法註冊，可用這裡或系統匣切換。"}
              暫停這台電腦的麥克風、截圖及主動搭話。OBS 角色繼續活動。
            </p>
          </div>
          <button type="button" className="switch" role="switch" aria-label="隱私暫停"
            aria-checked={paused} onClick={() => {
              setProblem("");
              void setPrivacy(!paused).catch(() => setProblem("切換失敗，請從系統匣重試。"));
            }} />
        </div>
      </div>
      {(!saved || problem) && <p role="alert" className="settings-error">
        {problem || "目前狀態無法儲存，重新啟動後請再次確認。"}
      </p>}
    </section>
  );
}
