import { useState } from "react";
import type { Acting } from "./Actions";
import { CopyButton } from "../ui/CopyButton";
import { useKept } from "./kept";
import { Part } from "./Part";
import type { ComponentOf } from "./types";

type Props = ComponentOf<"draft"> & Acting & { id: string };

/** Words the reader will send as their own: they can be changed, then copied. */
export function Draft({ id, to, subject, text, options, isLive, onSend }: Props) {
  const [body, setBody] = useKept(`${id}/draft`, text);
  const [asked, setAsked] = useState<string | null>(null);
  const ask = async (option: string) => {
    setAsked(option);
    // The reader's own changes go along; the reply only knows its own words.
    const message = body === text ? option : `${option}\n\n${body}`;
    if (!(await onSend(message))) setAsked(null);
  };
  return (
    <Part kind="draft">
      <div className="draft-sheet">
        {(to || subject) && (
          <dl className="draft-head">
            {to && (
              <div>
                <dt>收件人</dt>
                <dd>{to}</dd>
              </div>
            )}
            {subject && (
              <div>
                <dt>主旨</dt>
                <dd>{subject}</dd>
              </div>
            )}
          </dl>
        )}
        <textarea
          className="draft-text"
          aria-label="草稿"
          rows={Math.min(24, body.split("\n").length + 1)}
          value={body}
          onChange={(event) => setBody(event.target.value)}
        />
      </div>
      <div className="draft-foot">
        <div className="draft-options">
          {options.map((option) => (
            <button
              key={option}
              type="button"
              className="button"
              aria-pressed={asked === option}
              disabled={!isLive || asked !== null}
              onClick={() => void ask(option)}
            >
              {option}
            </button>
          ))}
        </div>
        <CopyButton text={body} label="複製" className="button button-key" />
      </div>
    </Part>
  );
}
