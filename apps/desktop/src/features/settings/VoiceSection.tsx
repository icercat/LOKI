import { useState } from "react";
import { applyVoice, type Session, type VoiceSettings } from "../../lib/platform";
import { useTheme } from "../../lib/theme";
import { setAutomatic, useSpeech } from "../../state/speech";
import { CopyButton } from "../../ui/CopyButton";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { useApply } from "./useApply";

const LOCAL_URL = "http://127.0.0.1:8091/v1";
const COMMAND = "llama-server -hf ggml-org/VoxCPM2-GGUF:Q8_0 --port 8091";

const KINDS: readonly { value: VoiceSettings["kind"]; label: string }[] = [
  { value: "off", label: "關閉" },
  { value: "llama_cpp", label: "llama.cpp" },
];
const OTHER = { value: "openai_compatible", label: "其他服務" } as const;

interface Props {
  saved: VoiceSettings;
  onApplied(session: Session): void;
}

export function VoiceSection({ saved, onApplied }: Props) {
  const [kind, setKind] = useState(saved.kind);
  const [url, setUrl] = useState(saved.base_url || LOCAL_URL);
  const voice = useTheme((state) => state.theme.voice);
  const isAutomatic = useSpeech((state) => state.automatic);
  const { apply, isApplying, problem } = useApply(onApplied);
  const isOther = saved.kind === OTHER.value;

  return (
    <section className="settings-section" aria-labelledby="voice-heading">
      <h3 className="settings-heading" id="voice-heading">
        朗讀
      </h3>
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
          void apply(() => applyVoice({ kind, base_url: kind === "off" ? "" : url.trim() }));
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
            {voice && (
              <div className="field">
                <span className="field-label">主題的聲音</span>
                <span className="field-note">{voice}</span>
              </div>
            )}
          </>
        )}
        <ApplyRow
          isReady={kind === "off" || /^https?:\/\/.+/.test(url.trim())}
          isApplying={isApplying}
          problem={problem}
        />
      </form>
      {saved.kind !== "off" && (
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
    </section>
  );
}
