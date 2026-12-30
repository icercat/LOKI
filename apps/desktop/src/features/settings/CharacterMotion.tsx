import { useState } from "react";
import { setCharacterMotion, useCharacterMotion } from "../../ui/motion";
import { SwitchRow } from "./SwitchRow";

export function CharacterMotion({ welcome = false }: { welcome?: boolean }) {
  const { reduced, always } = useCharacterMotion();
  const [problem, setProblem] = useState(false);
  if (welcome && !reduced) return null;
  const windows = /Win/i.test(navigator.platform || navigator.userAgent);
  const path = windows ? "Windows 11「設定 → 協助工具 → 視覺效果」" : "系統的輔助使用設定";
  const advice = `系統已減少動畫。想看角色走動和說話時的嘴型，建議在${path}開啟動畫效果，或使用下方的開關。`;
  return (
    <>
      {welcome && <p className="setting-note">{advice}</p>}
      <SwitchRow
        name={welcome ? "只開啟 Loki 角色動畫" : "系統減少動畫時仍播放角色動畫"}
        note={welcome ? "不改變系統設定，之後可在「主題」調整。"
          : "保留角色動作和說話時的嘴型。是否走動由「四處走動」控制。"}
        isOn={always}
        isDisabled={false}
        onToggle={() => {
          try {
            setCharacterMotion(!always);
            setProblem(false);
          } catch { setProblem(true); }
        }}
      />
      {problem && <p role="alert" className="settings-error">無法儲存本機動畫偏好。</p>}
    </>
  );
}
