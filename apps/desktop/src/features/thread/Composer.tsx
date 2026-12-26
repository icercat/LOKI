import { audioCommand } from "../../state/audioOptions";
import { stopReading as interruptSpeech } from "../../state/speech";
import { notify as localNotice } from "../../state/store";
import {
  type ClipboardEvent,
  type KeyboardEvent,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { withFiles } from "../../lib/files";
import { useTheme } from "../../lib/theme";
import {
  attach,
  type Attachment,
  attachmentsOf,
  pastedFiles,
  takeAttachments,
  useAttachments,
} from "../../state/attachments";
import { isFinished } from "../../state/reduce";
import { readDraft, saveDraft, sendMessage, stopTurn, useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { SendKeys } from "../../ui/SendKeys";
import { TalkButton } from "../../ui/TalkButton";
import { useHeard } from "../../ui/useHeard";
import { AttachButton } from "./AttachButton";
import { Attachments } from "./Attachments";

const IME_KEY = 229;

/** A message never leaves without a file the user sees beside it. */
function waitFor(files: readonly Attachment[]): string | null {
  if (files.some(({ problem }) => problem)) return "先移除沒有加入的檔案";
  return files.some(({ path }) => path === null) ? "檔案傳送中" : null;
}

interface Props {
  conversationId: string;
  /** Files are held over the conversation. */
  isCatching?: boolean;
}

/** Mounted per conversation, so each keeps its own draft. */
export function Composer({ conversationId, isCatching = false }: Props) {
  const [text, setText] = useState(() => readDraft(conversationId));
  const field = useRef<HTMLTextAreaElement>(null);
  const name = useTheme((state) => state.theme.name);
  const isOnline = useLoki((state) => state.link === "online");
  const running = useLoki((state) => state.turns.find((turn) => !isFinished(turn.status))?.id);
  const files = useAttachments(attachmentsOf(conversationId));

  useEffect(() => field.current?.focus(), []);
  // Runs on purpose when these change: the text decides the height
  useLayoutEffect(() => {
    const element = field.current;
    if (!element) return;
    element.style.height = "auto";
    element.style.height = `${element.scrollHeight}px`;
  }, [text]);
  useEffect(() => saveDraft(conversationId, text), [conversationId, text]);

  const waitsFor = waitFor(files);
  const hasContent = text.trim() !== "" || files.length > 0;

  const send = async (sent: string) => {
    const result = files.length === 0 ? audioCommand(sent) : null;
    if (result !== null) {
      interruptSpeech();
      localNotice(result);
      setText("");
      return;
    }
    if ((!sent.trim() && files.length === 0) || waitsFor || !isOnline) return;
    setText("");
    const { paths, giveBack } = takeAttachments(conversationId);
    // Give everything back if the host did not take it.
    if (await sendMessage(withFiles(sent, paths))) return;
    giveBack();
    if (!readDraft(conversationId)) saveDraft(conversationId, sent);
    setText((typed) => typed || sent);
  };

  const onText = useHeard({ text, setText, send, canSend: isOnline && !waitsFor });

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
  const onPaste = (event: ClipboardEvent) => {
    const pasted = pastedFiles(event.clipboardData);
    if (pasted.length === 0) return;
    event.preventDefault();
    void attach(conversationId, pasted);
  };
  const placeholder = running ? "補充或改方向" : `傳訊息給 ${name}`;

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
        <Attachments conversationId={conversationId} />
        <AttachButton conversationId={conversationId} />
        <textarea
          ref={field}
          rows={1}
          value={text}
          aria-label="訊息"
          placeholder={isOnline ? placeholder : "等待連線"}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={onKeyDown}
          onPaste={onPaste}
        />
        <div className="composer-keys">
          <TalkButton onText={onText} />
          <SendKeys
            canSend={hasContent && !waitsFor && isOnline}
            waitsFor={waitsFor}
            hasStopKey
            onStop={running ? () => void stopTurn(running) : undefined}
          />
        </div>
        {isCatching && (
          <p className="composer-catch" role="status">
            <Icon name="attach" />
            放開就加入檔案
          </p>
        )}
      </div>
    </form>
  );
}
