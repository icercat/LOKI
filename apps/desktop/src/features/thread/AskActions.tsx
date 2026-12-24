import type { useAnswer } from "./useAnswer";

interface Props extends ReturnType<typeof useAnswer> {
  no?: string;
  once: string;
  /** What a yes for longer covers. */
  lasting?: string;
}

export function AskActions({ answer, isAnswered, mayLast, no = "不允許", once, lasting }: Props) {
  return (
    <div className="ask-actions">
      <button
        type="button"
        className="button"
        disabled={isAnswered}
        onClick={() => void answer(false)}
      >
        {no}
      </button>
      {lasting && mayLast && (
        <button
          type="button"
          className="button"
          disabled={isAnswered}
          onClick={() => void answer(true, true)}
        >
          {lasting}
        </button>
      )}
      <button
        type="button"
        className="button button-key"
        disabled={isAnswered}
        onClick={() => void answer(true)}
      >
        {once}
      </button>
    </div>
  );
}
