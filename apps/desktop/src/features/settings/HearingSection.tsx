import { isDesktop } from "../../lib/platform";
import { useLoki } from "../../state/store";
import { DeviceAudio } from "./DeviceAudio";

export function HearingSection() {
  const online = useLoki(state => state.link === "online");
  const status = useLoki(state => state.status);
  return (
    <section className="settings-section" aria-labelledby="hearing-heading">
      <h3 className="settings-heading" id="hearing-heading">聽寫 · 主機 Qwen ASR</h3>
      <p className="setting-note" role="status">
        {!online ? "尚未連線到主機。" : !status ? "正在確認主機聽寫設定…" : status.can_hear
          ? "主機已設定聽寫。按住麥克風說話，放開就送出。"
          : "主機未啟用聽寫，請在主機設定 Qwen ASR。"}
      </p>
      <p className="setting-note">主視窗和快速對話的手動錄音、喚醒後新錄的下一句都會送到主機聽寫。喚醒待機音訊只在本機辨識，不會上傳。</p>
      {isDesktop && <DeviceAudio microphone />}
    </section>
  );
}
