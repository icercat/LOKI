import { applyHearing, type Settings } from "../../lib/platform";
import { useHelpers } from "../../state/helpers";
import { connect } from "../../state/store";
import { HelperInstall } from "../settings/HelperInstall";
import { useApply } from "../settings/useApply";
import { useAct } from "./acting";
import { Sheet } from "./Sheet";

export function Voice({ values }: { values: Settings }) {
  const isFetching = useHelpers(({ voice, hearing }) => Boolean(voice?.installing || hearing?.installing));
  const canSpeak = useHelpers(({ voice }) => voice?.installed === true);
  const says = isFetching
    ? "我會繼續下載，先往下走吧"
    : canSpeak
      ? "我能說話了"
      : "想聽聽我的聲音嗎";
  useAct(isFetching ? "working" : "talking", says);
  return (
    <Sheet title="用說的也可以" lead="兩樣都能晚點再裝，打字聊天不受影響">
      <section className="welcome-part" aria-labelledby="welcome-voice">
        <h2 className="settings-heading" id="welcome-voice">
          聽我說
        </h2>
        <HelperInstall job="voice">把回覆念給你聽，聲音在這台電腦上產生</HelperInstall>
      </section>
      <section className="welcome-part" aria-labelledby="welcome-hearing">
        <h2 className="settings-heading" id="welcome-hearing">
          對我說
        </h2>
        <HelperInstall job="hearing">按住麥克風說話，錄音不會離開這台電腦</HelperInstall>
        {values.model.kind === "codex" && <ThroughChatGpt isUsed={values.hearing.kind === "codex"} />}
      </section>
    </Sheet>
  );
}

/** Whoever chats through ChatGPT can have it listen too, without a download. */
function ThroughChatGpt({ isUsed }: { isUsed: boolean }) {
  const { apply, isApplying, problem } = useApply(connect);
  return (
    <div className="welcome-again">
      <p className="setting-note">
        {isUsed ? "ChatGPT 正在幫忙聽寫，錄音會傳給 OpenAI" : "也可以交給 ChatGPT，不用下載，錄音會傳給 OpenAI"}
      </p>
      {!isUsed && (
        <button
          type="button"
          className="button button-small"
          disabled={isApplying}
          onClick={() => void apply(() => applyHearing({ kind: "codex", base_url: "" }))}
        >
          用 ChatGPT 聽寫
        </button>
      )}
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}
