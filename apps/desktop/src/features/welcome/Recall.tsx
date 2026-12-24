import type { MemorySettings } from "../../lib/platform";
import { useHelpers } from "../../state/helpers";
import { connect } from "../../state/store";
import { MemoryFields } from "../settings/MemoryFields";
import { type Finder, finderOf, type MemoryChoice, useMemoryChoice } from "../settings/useMemoryChoice";
import { type Act, useAct } from "./acting";
import { Options } from "./Options";
import { Sheet } from "./Sheet";

const FINDERS: readonly { value: Finder; name: string; note: string }[] = [
  { value: "built_in", name: "內建", note: "換個說法也想得起來" },
  { value: "ollama", name: "Ollama", note: "用你已經有的模型" },
  { value: "lexical", name: "只比對字詞", note: "不用下載，要說得一樣才想得起來" },
];
/** Offered only to whoever set them up before. */
const OTHERS: readonly { value: Finder; name: string; note: string }[] = [
  { value: "other", name: "其他服務", note: "已經在設定裡接好" },
  { value: "off", name: "關閉", note: "只記得目前這段對話" },
];

export function Recall({ saved }: { saved: MemorySettings }) {
  const used = finderOf(saved);
  const choice = useMemoryChoice(saved, connect, used === "lexical" ? "built_in" : used);
  const { finder, isReady, isSaved, isApplying, problem } = choice;
  const act = useReaction(choice);
  useAct(act.action, act.says);

  // A download takes itself into use when it is done.
  const isOpen = !isSaved && (finder !== "built_in" || isReady);
  const use = {
    label: isApplying ? "接上中…" : "就用這個",
    run: () => void choice.apply(),
    isDisabled: !isReady || isApplying,
  };
  return (
    <Sheet
      title="我會記得你說過的事"
      lead="選一個讓我想起以前對話的方式，之後可以在設定裡改"
      next={isOpen ? use : undefined}
      canPass={isOpen}
    >
      <Options
        label="想起以前的事"
        options={[...FINDERS, ...OTHERS.filter(({ value }) => value === used)]}
        value={finder}
        onChange={choice.choose}
      >
        {finder !== "off" && finder !== "lexical" && <MemoryFields choice={choice} />}
      </Options>
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
    </Sheet>
  );
}

function useReaction({ finder, lookup, models, isSaved, isApplying, problem }: MemoryChoice): Act {
  const isFetching = useHelpers(({ memory }) => memory?.installing === true);
  if (problem) return { action: "sad", says: "沒有接上" };
  if (isApplying) return { action: "working", says: "接上中…" };
  if (isFetching) return { action: "working", says: "我會繼續下載，先往下走吧" };
  if (finder === "lexical") return { action: "idle", says: "好，我就照字面找" };
  if (isSaved) return { action: "happy", says: "你說過的，我都想得起來" };
  if (finder !== "ollama") return { action: "talking", says: "說過對蝦過敏，我就不會推薦蝦餃" };
  if (lookup.state === "failed") return { action: "asking", says: "沒有找到 Ollama" };
  if (lookup.state !== "found") return { action: "thinking", says: "找找 Ollama…" };
  return models.length > 0
    ? { action: "happy", says: "找到能用的了" }
    : { action: "asking", says: "裡面還沒有能用的模型" };
}
