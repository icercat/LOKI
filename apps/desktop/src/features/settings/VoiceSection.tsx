import { setAutomatic, useSpeech } from "../../state/speech";
import { useLoki } from "../../state/store";
import { ReadingLanguage, VoiceSamples } from "./ReadingLanguage";
import { DeviceAudio } from "./DeviceAudio";
import { SwitchRow } from "./SwitchRow";

export function VoiceSection() {
  const automatic = useSpeech(state => state.automatic);
  const canSpeak = useSpeech(state => state.canSpeak);
  const online = useLoki(state => state.link === "online");
  const status = useLoki(state => state.status);
  return (
    <section className="settings-section" aria-labelledby="voice-heading">
      <h3 className="settings-heading" id="voice-heading">朗讀 · 主機 Qwen TTS</h3>
      <p className="setting-note" role="status">
        {!online ? "尚未連線到主機。" : !status ? "正在確認主機朗讀設定…" : canSpeak
          ? "主機已設定朗讀。可用試聽確認服務是否有回應。"
          : "主機未啟用朗讀，請在主機設定 Qwen TTS。"}
      </p>
      <p className="setting-note">朗讀與試聽的文字會送到主機合成語音，再由這台裝置播放。</p>
      <ReadingLanguage />
      <VoiceSamples disabled={!canSpeak} />
      <SwitchRow name="自動朗讀新回覆" note="只朗讀從這台裝置發問的新回覆。" isOn={automatic} isDisabled={!canSpeak && !automatic}
        onToggle={() => setAutomatic(!automatic)} />
      <DeviceAudio />
    </section>
  );
}
