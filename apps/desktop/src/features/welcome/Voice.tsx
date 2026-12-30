import type { Settings } from "../../lib/platform";
import { useLoki } from "../../state/store";
import { VoiceSamples } from "../settings/ReadingLanguage";
import { useAct } from "./acting";
import { Sheet } from "./Sheet";

export function Voice({ values }: { values: Settings }) {
  const status = useLoki(state => state.link === "online" ? state.status : null);
  useAct("talking", "想用說的跟我聊嗎");
  return (
    <Sheet title="用說的也可以" lead={values.mode === "remote" ? "語音由配對主機處理" : "語音由內建主機處理"}>
      <section className="welcome-part" aria-labelledby="welcome-hearing">
        <h2 className="settings-heading" id="welcome-hearing">對我說</h2>
        <p className="setting-note">按住麥克風說話，放開後錄音會送到主機聽寫。喚醒待機音訊只在本機辨識。</p>
        {!status?.can_hear && <p className="setting-note">聽寫尚未就緒，請確認主機連線與 Qwen ASR 設定。</p>}
      </section>
      <section className="welcome-part" aria-labelledby="welcome-voice">
        <h2 className="settings-heading" id="welcome-voice">聽我說</h2>
        <p className="setting-note">朗讀文字會送到主機合成語音，在這台電腦播放。</p>
        {!status?.can_speak && <p className="setting-note">朗讀尚未就緒，請確認主機連線與 Qwen TTS 設定。</p>}
        <VoiceSamples disabled={!status?.can_speak} />
      </section>
    </Sheet>
  );
}
