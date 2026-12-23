import { type KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTheme } from "../../lib/theme";
import { isFinished } from "../../state/reduce";
import { readDraft, saveDraft, sendMessage, stopTurn, useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { TalkButton } from "../../ui/TalkButton";
import { useHeard } from "../../ui/useHeard";

const IME_KEY = 229;

/** Mounted per conversation, so each keeps its own draft. */
export function Composer({ conversationId }: { conversationId: string }) {
  const [text, setText] = useState(() => readDraft(conversationId));
  const field = useRef<HTMLTextAreaElement>(null);
  const name = useTheme((state) => state.theme.name);
  const isOnline = useLoki((state) => state.link === "online");
  const running = useLoki((state) => state.turns.find((turn) => !isFinished(turn.status))?.id);

  useEffect(() => field.current?.focus(), []);
  // Runs on purpose when these change: the text decides the height
  useLayoutEffect(() => {
    const element = field.current;
    if (!element) return;
    element.style.height = "auto";
    element.style.height = `${element.scrollHeight}px`;
  }, [text]);
  useEffect(() => saveDraft(conversationId, text), [conversationId, text]);

  const hasText = text.trim() !== "";
  const canStop = running !== undefined && !hasText;

  const send = async (sent: string) => {
    if (!sent.trim() || !isOnline) return;
    setText("");
    // Give the text back if the host did not take it.
    if (await sendMessage(sent)) return;
    if (!readDraft(conversationId)) saveDraft(conversationId, sent);
    setText((typed) => typed || sent);
  };

  const onText = useHeard({ text, setText, send, canSend: isOnline });

  const onKeyDown = (event: KeyboardEvent) => {
    // Enter also confirms a word in Chinese input. WebKit reports that key
    // after composition has ended, recognisable only by its code.
    if (event.nativeEvent.isComposing || event.keyCode === IME_KEY) return;
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void send(text);
    }
    if (event.key === "Escape" && running) void stopTurn(running);
  };

  return (
    <form
      className="composer"
      onSubmit={(event) => {
        event.preventDefault();
        void send(text);
      }}
      onPointerDown={(event) => {
        if ((event.target as Element).closest("textarea, button")) return;
        event.preventDefault();
        field.current?.focus();
      }}
    >
      <div className="composer-card">
        <textarea
          ref={field}
          rows={1}
          value={text}
          aria-label="訊息"
          placeholder={isOnline ? `傳訊息給 ${name}` : "等待連線"}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={onKeyDown}
        />
        <div className="composer-keys">
          <TalkButton onText={onText} />
          {canStop ? (
            <button
              type="button"
              className="send"
              aria-label="停止"
              title="停止（Esc）"
              onClick={() => stopTurn(running)}
            >
              <svg width="12" height="12" aria-hidden="true">
                <rect width="12" height="12" rx="2.5" fill="currentColor" />
              </svg>
            </button>
          ) : (
            <button
              type="submit"
              className="send"
              aria-label="送出"
              title="送出（Enter）"
              disabled={!hasText || !isOnline}
            >
              <Icon name="up" />
            </button>
          )}
        </div>
      </div>
    </form>
  );
}
