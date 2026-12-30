import { useEffect, useRef, useState } from "react";
import { useDirectOmni, useLoki } from "../../state/store";
import { audioOptions, audioOutput, type SpeechLanguage, useAudio } from "../../state/audioOptions";
import { fetchSpeech, speechProblem, stopReading } from "../../state/speech";
import { Segments } from "../../ui/Segments";

const languages = [{ value: "zh", label: "中文" }, { value: "ja", label: "日文" }] as const;

export function ReadingLanguage() {
  const direct = useDirectOmni();
  const language = useAudio(state => state.language);
  return (
    <div className="field">
      <span className="field-label">朗讀語言</span>
      <Segments<SpeechLanguage> label="朗讀語言" role="radio" options={languages} value={language}
        onChange={language => audioOptions({ language })} />
      <p className="field-note">{direct
        ? "選日文可沿用原本的 Qwen TTS 聲音（主機連接埠 18093）。聊天模型先翻譯完整回覆，再把譯文交給 TTS 朗讀。對話和氣泡保留中文原文。"
        : "中文會直接朗讀原文。日文會把完成的回覆與主動搭話文字交給目前的聊天模型翻譯，由主機合成語音後在這台裝置播放。聊天和氣泡保留原文。"}</p>
    </div>
  );
}

/** Samples are fixed, independent of the language selected for live replies.
 * Each new request invalidates all earlier callbacks, including a slow model load. */
export function VoiceSamples({ disabled }: { disabled?: boolean }) {
  const direct = useDirectOmni();
  const [playing, setPlaying] = useState<SpeechLanguage | null>(null);
  const [error, setError] = useState("");
  const attempt = useRef(0);
  const stop = useRef(() => {});
  const language = useAudio(state => state.language);
  const session = useLoki(state => state.session);
  useEffect(() => {
    setError("");
    setPlaying(null);
    return () => {
      attempt.current++;
      stop.current();
    };
  }, [session, language, disabled, direct]);

  async function preview(sample: SpeechLanguage) {
    const id = ++attempt.current;
    stop.current();
    setError("");
    if (playing === sample) {
      setPlaying(null);
      return;
    }
    stopReading();
    setPlaying(sample);
    const finish = (problem = "") => {
      if (id !== attempt.current) return;
      attempt.current++;
      stop.current();
      setError(problem);
      setPlaying(null);
    };
    try {
      const sound = await fetchSpeech(sample === "ja" ? "やっほー、ロキだよ。今日は何の話をしようか？" : "嗨，我是洛基。今天想跟我聊點什麼呢？", direct && sample === "ja");
      if (id !== attempt.current) return;
      const url = URL.createObjectURL(sound);
      const audio = new Audio(url);
      stop.current = () => {
        stop.current = () => {};
        audio.onended = audio.onerror = null;
        audio.pause();
        URL.revokeObjectURL(url);
      };
      audio.onended = () => finish();
      audio.onerror = () => finish("無法播放試聽音訊");
      await audioOutput(audio);
      if (id === attempt.current) await audio.play().catch(() => finish("無法播放試聽音訊"));
    } catch (e) {
      finish(speechProblem(e));
    }
  }

  return (
    <div className="field">
      <div className="settings-actions" role="group" aria-label="語音試聽">
        {languages.map(({ value, label }) => (
          <button key={value} type="button" className="button button-small"
            aria-pressed={playing === value} disabled={disabled} onClick={() => void preview(value)}>
            {playing === value ? "停止試聽" : "試聽" + label}
          </button>
        ))}
      </div>
      {error && <p role="alert" className="settings-error">{error}</p>}
    </div>
  );
}
