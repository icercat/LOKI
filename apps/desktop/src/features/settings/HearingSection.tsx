import { isDesktop } from "../../lib/platform";
import { audioOptions, OMNI_MODEL, useAudio } from "../../state/audioOptions";
import { useDirectOmni, useLoki } from "../../state/store";
import { DeviceAudio } from "./DeviceAudio";
import { SwitchRow } from "./SwitchRow";

export function HearingSection() {
  const online = useLoki(state => state.link === "online");
  const status = useLoki(state => state.status);
  const direct = useDirectOmni();
  const enabled = useAudio(state => state.omniDirect);
  const compatible = status?.model === OMNI_MODEL;
  return (
    <section className="settings-section" aria-labelledby="hearing-heading">
      <h3 className="settings-heading" id="hearing-heading">{direct ? "語音輸入 · Qwen Omni" : "聽寫 · 主機 Qwen ASR"}</h3>
      <SwitchRow name="直接傳給 Omni" isOn={enabled && compatible} isDisabled={!compatible || !online}
        note={compatible ? "開啟時，Omni 會直接聽錄音並回答。關閉後先由主機聽寫，有草稿時會把聽寫文字加在後面。"
          : `主機使用 ${OMNI_MODEL} 時才可開啟。`}
        onToggle={() => audioOptions({ omniDirect: !enabled })} />
      <p className="setting-note" role="status">
        {!online ? "尚未連線到主機。" : !status ? "正在確認主機聽寫設定…" : direct
          ? status.model_state === "ready" ? "主機已選用 Omni。錄音最長 60 秒，按 Esc 可取消。" : "Omni 尚未就緒，請確認主機的模型服務。錄音不會轉交其他服務。"
          : status.can_hear
          ? "主機已設定聽寫。按住麥克風說話，放開就送出。"
          : "主機未啟用聽寫，請在主機設定 Qwen ASR。"}
      </p>
      <p className="setting-note">{direct
        ? "主視窗和快速對話放開麥克風後，會送出錄音和輸入框文字。主視窗可附一張 JPEG 或 PNG（上限 2 MiB），只傳你選取或貼上的圖片，不會擷取桌面。喚醒後只送新錄的下一句，保留草稿。"
        : "主視窗和快速對話的手動錄音、喚醒後新錄的下一句都會送到主機聽寫。"}喚醒待機音訊只在本機辨識，不會上傳。</p>
      {isDesktop && <DeviceAudio microphone />}
    </section>
  );
}
