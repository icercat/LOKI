import type { Acting } from "./Actions";
import { CopyButton } from "../ui/CopyButton";
import { useEditor } from "./kept";
import { Part } from "./Part";
import type { ComponentOf } from "./types";

type Props = ComponentOf<"draft"> & Acting & { id: string };

/** Words the reader will send as their own: they can be changed, then copied. */
export function Draft({ id, to, subject, text, options, isLive, onSend }: Props) {
  const { value: body, edit, discard, send, sending, sent, dirty } = useEditor(`${id}/draft`, text);
  const ask = (option: string) => {
    // The reader's own changes go along; the reply only knows its own words.
    const message = body === text ? option : `${option}\n\n${body}`;
    return send(option, () => onSend(message));
  };
  return (
    <Part kind="draft">
      <div className="draft-sheet" data-update-dirty={dirty || sending}>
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
          onChange={(event) => edit(event.target.value)}
        />
      </div>
      <div className="draft-foot">
        <div className="draft-options">
          {options.map((option) => (
            <button
              key={option}
              type="button"
              className="button"
              aria-pressed={sent === option}
              disabled={!isLive || sending || sent !== null}
              onClick={() => void ask(option)}
            >
              {option}
            </button>
          ))}
          {dirty && (
            <button type="button" className="button" disabled={sending} onClick={discard}>
              放棄修改
            </button>
          )}
        </div>
        <CopyButton text={body} label="複製" className="button button-key" />
      </div>
    </Part>
  );
}
