import { useCallback, useRef } from "react";
import type { Deliver, VoiceClip } from "../state/hearing";
import { notify } from "../state/store";

interface Draft {
  text: string;
  setText(text: string): void;
  /** The same way typed words are sent. */
  send(text: string, clip?: VoiceClip): Promise<void>;
  canSend: boolean;
}

/**
 * What to do with dictated words: send them, or add them to what is already
 * typed. They arrive a while after the microphone was pressed, so this reads
 * the draft as it is by then.
 */
export function useHeard(draft: Draft): Deliver {
  const latest = useRef(draft);
  latest.current = draft;
  return useCallback((heard: string, clip?: VoiceClip) => {
    const { text, setText, send, canSend } = latest.current;
    if (clip) {
      if (!canSend) return notify("語音訊息未送出，請確認主機連線與附件。");
      // Hands-free recording never submits a draft left in Quick.
      return send(clip.wake ? "" : text, clip);
    }
    const typed = text.trimEnd();
    if (typed || !canSend) setText(typed ? `${typed} ${heard}` : heard);
    else void send(heard);
  }, []);
}
