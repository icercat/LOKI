import type { ReactNode } from "react";
import type { useAnswer } from "./useAnswer";

interface Props extends ReturnType<typeof useAnswer> {
  no?: string;
  once: string;
  /** What a yes for longer covers. */
  lasting?: string;
  /** Goes with a yes. */
  picture?: string;
  /** `false` while there is nothing to agree to yet. */
  canAllow?: boolean;
  /** Between no and yes. */
  children?: ReactNode;
}

export function AskActions({
  answer,
  isAnswered,
  mayLast,
  no = "不允許",
  once,
  lasting,
  picture,
  canAllow = true,
  children,
}: Props) {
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
      {children}
      {lasting && mayLast && (
        <button
          type="button"
          className="button"
          disabled={isAnswered}
          onClick={() => void answer(true, { isLasting: true })}
        >
          {lasting}
        </button>
      )}
      <button
        type="button"
        className="button button-key"
        disabled={isAnswered || !canAllow}
        onClick={() => void answer(true, { picture })}
      >
        {once}
      </button>
    </div>
  );
}
