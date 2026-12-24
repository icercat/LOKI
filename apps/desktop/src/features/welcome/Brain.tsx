import { useEffect } from "react";
import { MODEL_STATES } from "../../lib/explain";
import type { ModelSettings } from "../../lib/platform";
import { connect, useLoki } from "../../state/store";
import { ModelFields } from "../settings/ModelFields";
import { type ModelChoice, type Source, useModelChoice } from "../settings/useModelChoice";
import { type Act, useAct } from "./acting";
import { Options } from "./Options";
import { Sheet } from "./Sheet";

const SOURCES: readonly { value: Source; name: string; note: string }[] = [
  { value: "ollama", name: "Ollama", note: "在這台電腦上思考，對話不會傳出去" },
  { value: "codex", name: "ChatGPT", note: "用你的 ChatGPT 帳號登入" },
  { value: "other", name: "其他服務", note: "填入網址和金鑰" },
  { value: "scripted", name: "先逛逛", note: "只會簡單的固定回答，之後再接" },
];

/** Such a model turns text into numbers and cannot chat. */
const CANNOT_CHAT = /embed|bge|minilm/i;

export function Brain({ saved }: { saved: ModelSettings }) {
  const first = saved.kind === "scripted" ? "ollama" : undefined;
  const choice = useModelChoice(saved, connect, first);
  const { source, models, model, setModel } = choice;
  const isLooking = choice.lookup.state === "looking";
  const act = useReaction(choice);
  useAct(act.action, act.says);

  // The first that can chat is as good a guess as any.
  useEffect(() => {
    if (models.length === 0 || models.includes(model)) return;
    setModel(models.find((name) => !CANNOT_CHAT.test(name)) ?? "");
  }, [models, model, setModel]);

  const use = {
    label: choice.isApplying ? "接上中…" : "接上",
    run: () => void choice.apply(),
    isDisabled: !choice.isReady || choice.isApplying || isLooking,
  };
  return (
    <Sheet
      title="先幫我接上大腦"
      lead="選一個模型讓我思考，之後隨時能換"
      next={choice.isSaved ? undefined : use}
      canPass={!choice.isSaved}
    >
      <Options label="模型來源" options={SOURCES} value={source} onChange={choice.choose}>
        {source !== "scripted" && <Fields choice={choice} canApply={!use.isDisabled} />}
      </Options>
      {choice.problem && (
        <p className="settings-error" role="alert">
          {choice.problem}
        </p>
      )}
    </Sheet>
  );
}

function Fields({ choice, canApply }: { choice: ModelChoice; canApply: boolean }) {
  if (choice.source === "ollama" && choice.lookup.state === "failed") {
    return (
      <div className="welcome-again">
        <p className="setting-note">開啟 Ollama 後再找一次，或改用下面的方式</p>
        <button type="button" className="button button-small" onClick={choice.lookAgain}>
          再找一次
        </button>
      </div>
    );
  }
  return (
    <form
      className="welcome-fields"
      onSubmit={(event) => {
        event.preventDefault();
        if (canApply && !choice.isSaved) void choice.apply();
      }}
    >
      <ModelFields choice={choice} />
      <button type="submit" hidden />
    </form>
  );
}

/** How the character takes what was found, or what became of the choice. */
function useReaction(choice: ModelChoice): Act {
  const status = useLoki((state) => state.status);
  const { source, lookup, codex, isSaved, isApplying, problem } = choice;
  if (problem) return { action: "sad", says: "沒有接上" };
  if (isApplying) return { action: "working", says: "接上中…" };
  if (source === "scripted") return { action: "idle", says: "好，先四處看看" };
  if (isSaved) {
    if (!status) return { action: "working", says: "試試看能不能用…" };
    return status.model_state === "ready"
      ? { action: "happy", says: "接好了，我可以思考了" }
      : { action: "sad", says: MODEL_STATES[status.model_state] };
  }
  if (source === "codex") {
    if (codex.status?.state === "ready") return { action: "happy", says: "登入了，挑一個模型吧" };
    return codex.isWaiting
      ? { action: "thinking", says: "我在這裡等你" }
      : { action: "idle", says: "用 ChatGPT 也很好" };
  }
  if (lookup.state === "looking") {
    return { action: "thinking", says: source === "ollama" ? "找找 Ollama…" : "問問看有哪些模型…" };
  }
  if (lookup.state === "found") {
    if (lookup.models.length === 0) return { action: "asking", says: "連上了，但裡面還沒有模型" };
    return { action: "happy", says: source === "ollama" ? "找到 Ollama 了" : "連上了，挑一個模型吧" };
  }
  if (lookup.state === "failed") {
    return { action: "asking", says: source === "ollama" ? "沒有找到 Ollama" : "讀不到模型清單" };
  }
  return source === "ollama"
    ? { action: "thinking", says: "找找 Ollama…" }
    : { action: "asking", says: "告訴我它在哪裡" };
}
