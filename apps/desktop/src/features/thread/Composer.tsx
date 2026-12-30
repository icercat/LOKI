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
import { readDraft, saveDraft, sendMessage, stopTurn, useDirectOmni, useLoki } from "../../state/store";
import type { VoiceClip } from "../../state/hearing";
import { Icon } from "../../ui/Icon";
import { SendKeys } from "../../ui/SendKeys";
import { TalkButton } from "../../ui/TalkButton";
import { useHeard } from "../../ui/useHeard";
import { AttachButton } from "./AttachButton";
import { Attachments } from "./Attachments";
import { activeTurn } from "./useTurnActivity";

const IME_KEY = 229;

/** A message never leaves without a file the user sees beside it. */
function waitFor(files: readonly Attachment[], direct: boolean): string | null {
  if (files.some(({ problem }) => problem)) return "先移除沒有加入的檔案";
  if (files.some(file => file.imageFile && (file.image || file.path) && direct !== !!file.image)) return "模式已變更，請重新加入圖片";
  if (files.filter(file => file.image).length > 1) return "Omni 每次只能附一張圖";
  return files.some(({ path, image }) => !image && path === null) ? "檔案傳送中" : null;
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
  const running = useLoki((state) => activeTurn(state.turns)?.id);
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

  const direct = useDirectOmni();
  const waitsFor = waitFor(files, direct);
  const hasContent = text.trim() !== "" || files.length > 0;

  const send = async (sent: string, clip?: VoiceClip) => {
    const result = !clip && files.length === 0 ? audioCommand(sent) : null;
    if (result !== null) {
      interruptSpeech();
      localNotice(result);
      setText("");
      return;
    }
    if ((!clip && !sent.trim() && files.length === 0) || waitsFor || !isOnline) return;
    setText("");
    const { paths, image, giveBack } = takeAttachments(conversationId);
    const message = withFiles(sent, paths);
    // Give everything back if the host did not take it.
    const accepted = clip || image
      ? await sendMessage(message, { audio: clip?.audio, isCurrent: clip?.isCurrent, image })
      : await sendMessage(message);
    if (accepted) return;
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
