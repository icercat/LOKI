import { useEffect, useRef, useState } from "react";
import { previewLocalVoice, speakLocal, type VoiceSettings } from "../../lib/platform";
import { audioOptions, audioOutput, type SpeechLanguage, useAudio } from "../../state/audioOptions";
import { soundOf, stopReading, systemSample } from "../../state/speech";
import { Segments } from "../../ui/Segments";

const languages = [{ value: "zh", label: "中文" }, { value: "ja", label: "日文" }] as const;

export function ReadingLanguage() {
  const language = useAudio(state => state.language);
  return (
    <div className="field">
      <span className="field-label">朗讀語言</span>
      <Segments<SpeechLanguage> label="朗讀語言" role="radio" options={languages} value={language}
        onChange={language => audioOptions({ language })} />
      <p className="field-note">中文會直接朗讀原文。日文會把完成的回覆與主動搭話文字交給目前的聊天模型翻譯，再由這台電腦朗讀。聊天和氣泡保留原文。</p>
    </div>
  );
}

interface PreviewProps {
  /** Omitted for locally installed system voices. */
  change?: VoiceSettings;
  themeVoice?: string;
  disabled?: boolean;
  onPlaying?: (playing: boolean) => void;
}

/** Samples are fixed, independent of the language selected for live replies.
 * Each new request invalidates all earlier callbacks, including a slow model load. */
export function VoiceSamples({ change, themeVoice, disabled, onPlaying }: PreviewProps) {
  const [playing, setPlaying] = useState<SpeechLanguage | null>(null);
  const [error, setError] = useState("");
  const attempt = useRef(0);
  const stop = useRef(() => {});
  const { language, voice, japaneseVoice } = useAudio();
  const draft = JSON.stringify(change);
  useEffect(() => {
    setError("");
    setPlaying(null);
    onPlaying?.(false);
    return () => {
      attempt.current++;
      stop.current();
    };
  }, [draft, themeVoice, language, voice, japaneseVoice, onPlaying]);

  async function preview(sample: SpeechLanguage) {
    const id = ++attempt.current;
    stop.current();
    setError("");
    if (playing === sample) {
      setPlaying(null);
      onPlaying?.(false);
      return;
    }
    stopReading();
    setPlaying(sample);
    onPlaying?.(true);
    const finish = (problem = "") => {
      if (id !== attempt.current) return;
      attempt.current++;
      stop.current();
      setError(problem);
      setPlaying(null);
      onPlaying?.(false);
    };
    try {
      if (!change) {
        const line = systemSample(sample);
        line.onend = () => finish();
        line.onerror = () => finish("無法播放系統語音");
        stop.current = () => {
          stop.current = () => {};
          line.onend = line.onerror = null;
          window.speechSynthesis.cancel();
        };
        window.speechSynthesis.speak(line);
        return;
      }
      const sound = change.kind === "openai_compatible"
        ? await speakLocal(sample === "ja" ? "やっほー、ロキだよ。今日は何の話をしようか？" : "嗨，我是洛基。今天想跟我聊點什麼呢？")
        : await previewLocalVoice(change, sample);
      if (id !== attempt.current) return;
      const url = URL.createObjectURL(soundOf(sound));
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
      finish(e instanceof Error ? e.message : String(e));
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
      {!change && <span className="field-note">試聽使用這台電腦已安裝的系統語音。</span>}
      {error && <p role="alert" className="settings-error">{error}</p>}
    </div>
  );
}
