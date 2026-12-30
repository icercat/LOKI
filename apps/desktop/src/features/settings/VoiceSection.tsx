import { setAutomatic, useSpeech } from "../../state/speech";
import { useDirectOmni, useLoki } from "../../state/store";
import { ReadingLanguage, VoiceSamples } from "./ReadingLanguage";
import { DeviceAudio } from "./DeviceAudio";
import { SwitchRow } from "./SwitchRow";

export function VoiceSection() {
  const direct = useDirectOmni();
  const automatic = useSpeech(state => state.automatic);
  const canSpeak = useSpeech(state => state.canSpeak);
  const online = useLoki(state => state.link === "online");
  const status = useLoki(state => state.status);
  return (
    <section className="settings-section" aria-labelledby="voice-heading">
      <h3 className="settings-heading" id="voice-heading">{direct ? "朗讀 · Omni 與日文原聲" : "朗讀 · 主機 Qwen TTS"}</h3>
      <p className="setting-note" role="status">
        {!online ? "尚未連線到主機。" : !status ? "正在確認主機朗讀設定…" : direct
          ? "中文自動朗讀會讓 Omni 在回答時一併產生語音，先顯示文字，再播放聲音。關閉自動朗讀時只產生文字。"
          : canSpeak
          ? "主機已設定朗讀。可用試聽確認服務是否有回應。"
          : "主機未啟用朗讀，請在主機設定 Qwen TTS。"}
      </p>
      <p className="setting-note">{direct ? "中文試聽與直接回答都使用 Omni。日文會使用原版 Qwen TTS 的 Vivian 聲線，需啟動主機的日文語音服務。" : "朗讀與試聽的文字會送到主機合成語音，再由這台裝置播放。"}</p>
      <ReadingLanguage />
      <VoiceSamples disabled={!canSpeak} />
      <SwitchRow name="自動朗讀新回覆" note="只朗讀從這台裝置發問的新回覆。" isOn={automatic} isDisabled={!canSpeak && !automatic}
        onToggle={() => setAutomatic(!automatic)} />
      <DeviceAudio />
    </section>
  );
}
