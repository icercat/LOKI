import { useState } from "react";
import { applyHearing, type HearingSettings, type Settings } from "../../lib/platform";
import { useHelpers } from "../../state/helpers";
import { connect } from "../../state/store";
import { CodexHearing } from "../settings/CodexHearing";
import { HelperInstall } from "../settings/HelperInstall";
import { useApply } from "../settings/useApply";
import { type CodexLink, useCodex } from "../settings/useCodex";
import { type Act, useAct } from "./acting";
import { Options } from "./Options";
import { Sheet } from "./Sheet";

type Kind = HearingSettings["kind"];

const LISTENERS: readonly { value: Kind; name: string; note: string }[] = [
  { value: "built_in", name: "內建", note: "在這台電腦上聽寫，錄音不會傳出去" },
  { value: "codex", name: "ChatGPT", note: "用你的帳號聽寫，不用下載模型" },
];
const OWN = { value: "openai_compatible", name: "自己的服務", note: "已經在設定裡接好" } as const;

/** Whoever chats through ChatGPT is signed in already. */
const firstOf = ({ hearing, model }: Settings): Kind => {
  if (hearing.kind !== "off") return hearing.kind;
  return model.kind === "codex" ? "codex" : "built_in";
};

export function Voice({ values }: { values: Settings }) {
  const used = values.hearing.kind;
  const [kind, setKind] = useState(() => firstOf(values));
  const codex = useCodex(kind === "codex");
  const isInstalled = useHelpers(({ hearing }) => hearing?.installed === true);
  const { apply, isApplying, problem, forget } = useApply(connect);
  const act = useReaction(kind, used, codex);
  useAct(act.action, act.says);

  const isReady = kind === "codex" ? codex.status?.state === "ready" : isInstalled;
  // A download takes itself into use when it is done.
  const isOpen = kind !== used && (kind === "codex" || isInstalled);
  const use = {
    label: isApplying ? "接上中…" : kind === "codex" ? "用 ChatGPT 聽寫" : "用內建聽寫",
    run: () => void apply(() => applyHearing({ kind, base_url: "" })),
    isDisabled: !isReady || isApplying,
  };
  return (
    <Sheet
      title="用說的也可以"
      lead="聽寫和聊天的模型分開選，都能晚點再裝"
      next={isOpen ? use : undefined}
      canPass={isOpen}
    >
      <section className="welcome-part" aria-labelledby="welcome-hearing">
        <h2 className="settings-heading" id="welcome-hearing">
          對我說
        </h2>
        <Options
          label="聽寫"
          options={used === OWN.value ? [...LISTENERS, OWN] : LISTENERS}
          value={kind}
          onChange={(next) => {
            setKind(next);
            forget();
          }}
        >
          {kind === "built_in" && <HelperInstall job="hearing">按住麥克風說話，不占顯示記憶體</HelperInstall>}
          {kind === "codex" && <CodexHearing link={codex} />}
        </Options>
        {problem && (
          <p className="settings-error" role="alert">
            {problem}
          </p>
        )}
      </section>
      <section className="welcome-part" aria-labelledby="welcome-voice">
        <h2 className="settings-heading" id="welcome-voice">
          聽我說
        </h2>
        <HelperInstall job="voice">把回覆念給你聽，聲音在這台電腦上產生</HelperInstall>
      </section>
    </Sheet>
  );
}

function useReaction(kind: Kind, used: Kind, codex: CodexLink): Act {
  const isFetching = useHelpers(({ voice, hearing }) => Boolean(voice?.installing || hearing?.installing));
  const canSpeak = useHelpers(({ voice }) => voice?.installed === true);
  if (kind === "codex" && used !== "codex") {
    if (codex.isWaiting) return { action: "thinking", says: "我在這裡等你" };
    if (codex.status?.state === "ready") return { action: "happy", says: "登入了，可以請 ChatGPT 幫我聽" };
    return { action: "asking", says: "只用 ChatGPT 聽寫也可以" };
  }
  if (isFetching) return { action: "working", says: "我會繼續下載，先往下走吧" };
  if (used !== "off") return { action: "happy", says: "按住麥克風，我就聽得到" };
  return { action: "talking", says: canSpeak ? "我能說話了" : "想用說的跟我聊嗎" };
}
