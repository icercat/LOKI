import { useEffect, useMemo, useRef } from "react";
import Markdown from "react-markdown";
import { Components } from "../../genui/Components";
import { PictureSource } from "../../genui/pictures";
import { fetchPicture } from "../../state/pictures";
import { sendMessage } from "../../state/store";
import { recordRender } from "../../state/diagnostics";
import { closeMarks } from "../../ui/flow";
import { softenNewest } from "./fresh";
import { useFlow } from "./useFlow";

interface Props {
  turnId: string;
  text: string;
  name: string;
  /** The newest finished reply is the only one that takes input. */
  isLive: boolean;
  /** Nothing more will come. */
  isDone: boolean;
}

const SOFTENED = [softenNewest];

/** What the model wrote: prose as Markdown, `ui` blocks as components. */
export function Reply({ turnId, text, name, isLive, isDone }: Props) {
  const { parts, isFlowing } = useFlow(text, isDone);
  const root = useRef<HTMLDivElement>(null);
  const reported = useRef<null | typeof parts>(null);
  useEffect(() => {
    if (isDone && isLive && reported.current !== parts) {
      reported.current = parts;
      recordRender(parts, root.current);
    }
  }, [isDone, isLive, parts]);
  const pictures = useMemo(() => fetchPicture.bind(null, turnId), [turnId]);
  if (!parts.length) return null;
  return (
    <div className="reply" ref={root}>
      <span className="visually-hidden">{name}：</span>
      {parts.map((part, place) =>
        part.kind === "text" ? (
          <div className="prose" key={place}>
            <Markdown
              rehypePlugins={isFlowing && place === parts.length - 1 ? SOFTENED : undefined}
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
              {isFlowing && place === parts.length - 1 ? closeMarks(part.text) : part.text}
            </Markdown>
          </div>
        ) : (
          <PictureSource key={place} value={pictures}>
            <Components
              components={part.components}
              id={`${turnId}/${place}`}
              isOpen={part.isOpen && !isDone}
              isLive={isLive}
              onSend={sendMessage}
            />
          </PictureSource>
        ),
      )}
    </div>
  );
}
