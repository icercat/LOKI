import { useHostForms, useRemoteForms } from "./HostForms";
import { useState } from "react";
import { type Session, type VoiceSettings } from "../../lib/platform";
import { useHelpers } from "../../state/helpers";
import { useTheme } from "../../lib/theme";
import { setAutomatic, useSpeech } from "../../state/speech";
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

interface Props {
  saved: VoiceSettings;
  onApplied(session: Session): void;
}

export function VoiceSection({ saved, onApplied }: Props) {
  const { applyVoice } = useHostForms();
  const [kind, setKind] = useState(saved.kind);
  const [url, setUrl] = useState(saved.base_url || LOCAL_URL);
  const voice = useTheme((state) => state.theme.voice);
  const isAutomatic = useSpeech((state) => state.automatic);
  const { apply, isApplying, problem } = useApply(onApplied);
  const remote = useRemoteForms();
  const localInstalled = useHelpers((state) => state.voice?.installed === true);
  const isInstalled = remote?.saved.helpers.voice ?? localInstalled;
  const hasUrl = kind === "llama_cpp" || kind === OTHER.value;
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
          void apply(() => applyVoice({ kind, base_url: hasUrl ? url.trim() : "" }));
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
          <HelperInstall job="voice">聲音由 VoxCPM2 在主機上產生，不會傳到網路上</HelperInstall>
        )}
        {(kind === "built_in" || kind === "llama_cpp") && voice && (
          <div className="field">
            <span className="field-label">主題的聲音</span>
            <span className="field-note">{voice}</span>
          </div>
        )}
        {/* What was just installed is in use without another button. */}
        {(kind !== "built_in" || (isInstalled && saved.kind !== kind)) && (
          <ApplyRow
            isReady={!hasUrl || /^https?:\/\/.+/.test(url.trim())}
            isApplying={isApplying}
            problem={problem}
          />
        )}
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
