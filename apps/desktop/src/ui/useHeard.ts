import { useCallback, useRef } from "react";

interface Draft {
  text: string;
  setText(text: string): void;
  /** The same way typed words are sent. */
  send(text: string): Promise<void>;
  canSend: boolean;
}

/**
 * What to do with dictated words: send them, or add them to what is already
 * typed. They arrive a while after the microphone was pressed, so this reads
 * the draft as it is by then.
 */
export function useHeard(draft: Draft): (heard: string) => void {
  const latest = useRef(draft);
  latest.current = draft;
  return useCallback((heard: string) => {
    const { text, setText, send, canSend } = latest.current;
    const typed = text.trimEnd();
    if (typed || !canSend) setText(typed ? `${typed} ${heard}` : heard);
    else void send(heard);
  }, []);
}
