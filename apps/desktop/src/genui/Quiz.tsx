import { Icon } from "../ui/Icon";
import { useFocusAfter } from "../ui/useFocusAfter";
import { useKept } from "./kept";
import { Panel } from "./Panel";
import type { ComponentOf } from "./types";

interface State {
  at: number;
  /** What was answered, question by question. */
  given: string[];
}

const START: State = { at: 0, given: [] };

/** One question at a time; the answer and its reason come right after. */
export function Quiz({ id, title, items }: ComponentOf<"quiz"> & { id: string }) {
  const [{ at, given }, setState] = useKept(`${id}/quiz`, START);
  const question = items[at];
  const key = useFocusAfter<HTMLButtonElement>(`${at}/${given.length}`);
  const right = items.filter(({ answer }, place) => given[place] === answer).length;

  if (!question) {
    return (
      <Panel kind="quiz" title={title}>
        <div className="quiz-end">
          <p>
            答對 <strong>{right}</strong> / {items.length} 題
          </p>
          <button ref={key} type="button" className="button" onClick={() => setState(START)}>
            再做一次
          </button>
        </div>
      </Panel>
    );
  }

  const picked = given[at];
  const isAnswered = picked !== undefined;
  return (
    <Panel
      kind="quiz"
      title={title}
      aside={<span className="panel-aside">{`${at + 1} / ${items.length}`}</span>}
    >
      <p className="quiz-prompt">{question.prompt}</p>
      <ul className="quiz-options" aria-label={question.prompt}>
        {question.options.map((option, place) => {
          const isRight = option === question.answer;
          const state = !isAnswered ? "" : isRight ? " is-right" : option === picked ? " is-wrong" : "";
          return (
            <li key={option}>
              <button
                ref={place === 0 && !isAnswered ? key : undefined}
                type="button"
                className={`quiz-option${state}`}
                disabled={isAnswered}
                onClick={() => setState({ at, given: [...given, option] })}
              >
                <span>{option}</span>
                {state && <Icon name={isRight ? "check" : "close"} size={17} />}
              </button>
            </li>
          );
        })}
      </ul>
      {isAnswered && (
        <div className="quiz-after" role="status">
          <p>
            <strong>{picked === question.answer ? "答對了" : `答案是「${question.answer}」`}</strong>
            {question.why && <span>{question.why}</span>}
          </p>
          <button
            ref={key}
            type="button"
            className="button button-key"
            onClick={() => setState({ at: at + 1, given })}
          >
            {at + 1 < items.length ? "下一題" : "看結果"}
          </button>
        </div>
      )}
    </Panel>
  );
}
