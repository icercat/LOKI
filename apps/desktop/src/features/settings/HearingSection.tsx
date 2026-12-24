import { useState } from "react";
import { applyHearing, type HearingSettings, type Session } from "../../lib/platform";
import { CopyButton } from "../../ui/CopyButton";
import { Segments } from "../../ui/Segments";
import { ApplyRow } from "./ApplyRow";
import { CodexLogin } from "./CodexLogin";
import { useApply } from "./useApply";
import { useCodex } from "./useCodex";

const LOCAL_URL = "http://127.0.0.1:8092/v1";
const COMMAND =
  "crispasr --server -m cohere-transcribe-2-nano-q8_0.gguf --host 127.0.0.1 --port 8092";
const PROGRAM = "https://github.com/CrispStrobe/CrispASR/releases/latest";
const MODEL = "https://huggingface.co/cstr/cohere-transcribe-2.0-nano-GGUF";

const KINDS: readonly { value: HearingSettings["kind"]; label: string }[] = [
  { value: "off", label: "關閉" },
  { value: "codex", label: "ChatGPT" },
  { value: "openai_compatible", label: "本機服務" },
];

interface Props {
  saved: HearingSettings;
  onApplied(session: Session): void;
}

export function HearingSection({ saved, onApplied }: Props) {
  const [kind, setKind] = useState(saved.kind);
  const [url, setUrl] = useState(saved.base_url || LOCAL_URL);
  const codex = useCodex(kind === "codex");
  const { apply, isApplying, problem } = useApply(onApplied);

  return (
    <section className="settings-section" aria-labelledby="hearing-heading">
      <h3 className="settings-heading" id="hearing-heading">
        聽寫
      </h3>
      <p className="setting-note">按住麥克風說話，放開就送出</p>
      <Segments
        role="radio"
        label="聽寫"
        options={KINDS}
        value={kind}
        onChange={(next: HearingSettings["kind"]) => setKind(next)}
      />
      <form
        className="settings-form"
        onSubmit={(event) => {
          event.preventDefault();
          void apply(() => applyHearing({ kind, base_url: kind === "openai_compatible" ? url.trim() : "" }));
        }}
      >
        {kind === "codex" && (
          <>
            <p className="setting-note">錄音會傳給 OpenAI，用 Codex 的 ChatGPT 登入聽寫</p>
            <CodexLogin link={codex} />
          </>
        )}
        {kind === "openai_compatible" && (
          <>
            <div className="token">
              <p className="setting-name">
                下載{" "}
                <a href={PROGRAM} target="_blank" rel="noreferrer">
                  CrispASR
                </a>{" "}
                和{" "}
                <a href={MODEL} target="_blank" rel="noreferrer">
                  q8_0 模型
                </a>
                ，再執行這行指令
              </p>
              <code>{COMMAND}</code>
              <div>
                <CopyButton label="複製指令" text={COMMAND} />
              </div>
            </div>
            <label className="field">
              <span className="field-label">聽寫網址</span>
              <input
                className="input data"
                value={url}
                spellCheck={false}
                onChange={(event) => setUrl(event.target.value)}
              />
            </label>
          </>
        )}
        <ApplyRow
          isReady={
            kind === "off" ||
            (kind === "codex"
              ? codex.status?.state === "ready"
              : /^https?:\/\/.+/.test(url.trim()))
          }
          isApplying={isApplying}
          problem={problem}
        />
      </form>
    </section>
  );
}
