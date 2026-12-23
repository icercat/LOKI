import { useMemo } from "react";
import Markdown from "react-markdown";
import { Components } from "../../genui/Components";
import { splitReply } from "../../genui/parse";
import { sendMessage } from "../../state/store";

interface Props {
  turnId: string;
  text: string;
  name: string;
  /** The newest finished reply is the only one that takes input. */
  isLive: boolean;
  /** Nothing more will come. */
  isDone: boolean;
}

/** What the model wrote: prose as Markdown, `ui` blocks as components. */
export function Reply({ turnId, text, name, isLive, isDone }: Props) {
  const parts = useMemo(() => splitReply(text), [text]);
  if (!parts.length) return null;
  return (
    <div className="reply">
      <span className="visually-hidden">{name}：</span>
      {parts.map((part, place) =>
        part.kind === "text" ? (
          <div className="prose" key={place}>
            <Markdown
              // Pictures would load from wherever the model points.
              disallowedElements={["img"]}
              components={{
                a: ({ href, children }) => (
                  <a href={href} target="_blank" rel="noreferrer">
                    {children}
                  </a>
                ),
              }}
            >
              {part.text}
            </Markdown>
          </div>
        ) : (
          <Components
            key={place}
            components={part.components}
            id={`${turnId}/${place}`}
            isOpen={part.isOpen && !isDone}
            isLive={isLive}
            onSend={sendMessage}
          />
        ),
      )}
    </div>
  );
}
