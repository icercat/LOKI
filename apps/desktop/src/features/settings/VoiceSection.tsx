import { audioOutput, useAudio } from "../../state/audioOptions";
import { DeviceAudio } from "./DeviceAudio";
import { useEffect, useRef, useState } from "react";
import { applyVoice, previewLocalVoice, type VoiceSettings } from "../../lib/platform";
import { useHelpers } from "../../state/helpers";
import { useTheme } from "../../lib/theme";
import { localVoiceChanged, setAutomatic, soundOf, stopReading, useSpeech } from "../../state/speech";
import { CopyButton } from "../../ui/CopyButton";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { HelperInstall } from "./HelperInstall";
import { useApply } from "./useApply";

const LOCAL_URL = "http://127.0.0.1:8091/v1";
const COMMAND = "llama-server -hf ggml-org/VoxCPM2-GGUF:Q8_0 --port 8091";

const KINDS: readonly { value: VoiceSettings["kind"]; label: string }[] = [
  { value: "off", label: "關閉" },
  { value: "built_in", label: "內建" },
  { value: "llama_cpp", label: "自己的服務" },
];
const OTHER = { value: "openai_compatible", label: "其他服務" } as const;

const DENOISE = [
  { value: "off", label: "原音" },
  { value: "balanced", label: "標準" },
  { value: "strong", label: "強力" },
] as const;

const PRESETS = [
  ["溫柔女聲", "成年女性，聲線柔和溫暖，台灣國語，語速稍慢，像朋友在身旁輕聲說話"],
  ["沉穩男聲", "成年男性，中低音，聲音溫厚，語速適中，咬字清楚，句尾自然收斂"],
  ["活潑卡通", "俏皮的動畫角色，音調偏高，活力充沛，台灣口音，節奏輕快有抑揚"],
  ["冷靜旁白", "中性聲線，音色清晰，語調平穩，停頓分明，像紀錄片旁白"],
] as const;

interface Props {
  saved: VoiceSettings;
  onSaved(): void;
}

export function VoiceSection({ saved, onSaved }: Props) {
  const [kind, setKind] = useState(saved.kind);
  const [url, setUrl] = useState(saved.base_url || LOCAL_URL);
  const voice = useTheme((state) => state.theme.voice);
  const system = useAudio((state) => state.system);
  const isAutomatic = useSpeech((state) => state.automatic);
  const active = useSpeech((state) => state.voice) ?? saved;
  const { apply, isApplying, problem } = useApply(() => undefined);
  const isInstalled = useHelpers((state) => state.voice?.installed === true);
  const hasUrl = kind === "llama_cpp" || kind === OTHER.value;
  useEffect(() => {
    setKind(active.kind);
    setUrl(active.base_url || LOCAL_URL);
  }, [active.kind, active.base_url]);
  const [words, setWords] = useState(active.voice ?? "");
  const [denoise, setDenoise] = useState<NonNullable<VoiceSettings["denoise"]>>(active.denoise ?? "balanced");
  const [previewing, setPreviewing] = useState(false);
  const [previewError, setPreviewError] = useState("");
  /** Ends the preview that is playing. */
  const stopPlaying = useRef(() => {});
  const attempt = useRef(0);
  const configurable = kind === "built_in" || kind === "llama_cpp";
  const custom = words.trim();
  const valid = Array.from(custom).length <= 200 && !/[\r\n]/.test(custom);
  const change: VoiceSettings = {
    kind,
    base_url: hasUrl ? url.trim() : "",
    ...(configurable && custom ? { voice: custom } : {}),
    ...(kind === "built_in" && denoise !== "balanced" ? { denoise } : {}),
  };
  const ready = (!configurable || valid) && (!hasUrl || /^https?:\/\/.+/.test(url.trim()));
  useEffect(() => setWords(active.voice ?? ""), [active.voice, active.kind]);
  useEffect(() => {
    setDenoise(active.denoise ?? "balanced");
  }, [active.kind, active.base_url, active.voice, active.denoise]);
  useEffect(() => {
    setPreviewError("");
    setPreviewing(false);
    return () => {
      attempt.current++;
      stopPlaying.current();
    };
  }, [kind, url, words, voice, denoise]);

  const preview = async () => {
    const id = ++attempt.current;
    if (previewing) {
      stopPlaying.current();
      setPreviewing(false);
      return;
    }
    stopReading();
    setPreviewError("");
    setPreviewing(true);
    const finish = (problem = "") => {
      if (id !== attempt.current) return;
      stopPlaying.current();
      setPreviewError(problem);
      setPreviewing(false);
    };
    try {
      const sound = await previewLocalVoice(change);
      if (id !== attempt.current) return;
      const address = URL.createObjectURL(soundOf(sound));
      const audio = new Audio(address);
      stopPlaying.current = () => {
        audio.pause();
        URL.revokeObjectURL(address);
        stopPlaying.current = () => {};
      };
      audio.onended = () => finish();
      audioOutput(audio)
        .then(() => id === attempt.current ? audio.play() : undefined)
        .catch(() => finish("無法播放試聽音訊"));
    } catch (error) {
      finish(String(error));
    }
  };
  const isOther = saved.kind === OTHER.value;

  return (
    <section className="settings-section" aria-labelledby="voice-heading">
      <h3 className="settings-heading" id="voice-heading">
        朗讀 · 這台電腦
      </h3>
      <p className="setting-note">朗讀由這台電腦負責。選擇自己的服務時，文字會送到下方指定的位址。</p>
      <Segments
        role="radio"
        label="語音服務"
        options={isOther ? [...KINDS, OTHER] : KINDS}
        value={kind}
        onChange={(next: VoiceSettings["kind"]) => setKind(next)}
      />
      <form
        className="settings-form"
        onSubmit={(event) => {
          event.preventDefault();
          void apply(async () => {
            if (!ready || previewing) return null;
            stopReading();
            await applyVoice(change);
            localVoiceChanged(change);
            onSaved();
            return null;
          });
        }}
      >
        {kind === "llama_cpp" && (
          <>
            <div className="token">
              <p className="setting-name">先安裝 llama.cpp，再執行這行指令</p>
              <code>{COMMAND}</code>
              <div>
                <CopyButton label="複製指令" text={COMMAND} />
              </div>
            </div>
            <label className="field">
              <span className="field-label">語音網址</span>
              <input
                className="input data"
                value={url}
                spellCheck={false}
                onChange={(event) => setUrl(event.target.value)}
              />
            </label>
          </>
        )}
        {kind === "built_in" && (
          <>
            <HelperInstall job="voice">VoxCPM2 在本機執行，優先使用本機 GPU，無法使用時改用 CPU。朗讀或試聽後，模型會留在記憶體中，閒置 5 分鐘後釋放。</HelperInstall>
            <fieldset className="field" disabled={isApplying}>
              <legend className="field-label">背景降噪</legend>
              <Segments<typeof denoise> role="radio" label="背景降噪" options={DENOISE}
                value={denoise} onChange={setDenoise} />
              <p className="field-note">預設為「標準」，可先試聽再套用。「強力」可能會淡化輕聲細節。降噪不會修改原始語音檔。</p>
            </fieldset>
          </>
        )}
        {configurable && (
          <div className="field">
            <label className="field-label" htmlFor="local-voice-style">主題的聲音</label>
            <div className="voice-presets">
              <button type="button" className="button button-small" aria-pressed={!custom}
                onClick={() => setWords("")}>跟隨主題</button>
              {PRESETS.map(([name, description]) => (
                <button key={name} type="button" className="button button-small"
                  aria-pressed={custom === description} onClick={() => setWords(description)}>{name}</button>
              ))}
            </div>
            <textarea id="local-voice-style" className="input" value={words} rows={3}
              disabled={isApplying} onChange={(event) => setWords(event.target.value)}
              placeholder={voice || "例如：低沉沙啞、放慢語速，帶一點台灣口音"} />
            <span className="field-note">{custom ? "自訂聲音會取代主題描述，清空即可恢復。" : "目前跟隨主題，可直接輸入新的聲音描述。"}
              {Array.from(custom).length} / 200</span>
            {!valid && <span className="settings-error" role="alert">請使用單行文字，最多 200 個字。</span>}
            <div className="settings-actions">
              <button type="button" className="button button-small" disabled={isApplying || !ready ||
                (kind === "built_in" && !isInstalled && active.kind !== kind)} onClick={() => void preview()}>
                {previewing ? "停止試聽" : "試聽聲音"}
              </button>
            </div>
            {previewError && <p role="alert" className="settings-error">{previewError}</p>}
          </div>
        )}
        {(kind !== "built_in" || isInstalled || active.kind === kind) && (
          <ApplyRow
            isReady={ready && !previewing}
            isApplying={isApplying}
            problem={problem}
          />
        )}
      </form>
      {(active.kind !== "off" || system) && (
        <div className="rows">
          <div className="setting-row">
            <p className="setting-name" id="automatic">
              自動朗讀新回覆
            </p>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={isAutomatic}
              aria-labelledby="automatic"
              onClick={() => setAutomatic(!isAutomatic)}
            />
          </div>
        </div>
      )}
      <DeviceAudio />
    </section>
  );
}
